//! Application state for the mixtape server.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mixtape_core::Agent;
use parking_lot::Mutex;
use tokio::sync::{OnceCell, OwnedMutexGuard};

use crate::error::ServerError;

/// Creates the agent for a new thread.
pub(crate) type AgentFactory = Arc<
    dyn Fn() -> Pin<Box<dyn Future<Output = mixtape_core::Result<Agent>> + Send>> + Send + Sync,
>;

const MAX_THREAD_ID_LEN: usize = 256;

/// Shared application state: one agent for each thread.
///
/// This state is cloned for each request handler.
#[derive(Clone)]
pub(crate) struct AppState {
    factory: AgentFactory,
    max_threads: usize,
    threads: Arc<Mutex<HashMap<String, Arc<Thread>>>>,
}

/// A conversation with its own agent.
pub(crate) struct Thread {
    agent: OnceCell<Arc<Agent>>,
    /// Held while the agent runs, so that a thread has one run at a time.
    run: Arc<tokio::sync::Mutex<()>>,
    last_used: Mutex<Instant>,
    /// Tool calls that wait for approval, by interrupt ID.
    pub(crate) pending: Mutex<HashMap<String, PendingCall>>,
}

/// The tool call that an interrupt is about.
pub(crate) struct PendingCall {
    pub(crate) tool_name: String,
    pub(crate) params_hash: String,
}

impl Thread {
    fn new() -> Self {
        Self {
            agent: OnceCell::new(),
            run: Arc::default(),
            last_used: Mutex::new(Instant::now()),
            pending: Mutex::default(),
        }
    }

    /// The thread's agent, or `None` if it has not started a run yet.
    pub(crate) fn agent(&self) -> Option<&Arc<Agent>> {
        self.agent.get()
    }
}

impl AppState {
    pub(crate) fn new(factory: AgentFactory, max_threads: usize) -> Self {
        Self {
            factory,
            max_threads,
            threads: Arc::default(),
        }
    }

    /// Find a thread that has been used before.
    pub(crate) fn thread(&self, id: &str) -> Option<Arc<Thread>> {
        self.threads.lock().get(id).cloned()
    }

    /// Reserve a thread for a run, creating it and its agent if needed.
    ///
    /// The run ends when the returned guard is dropped.
    pub(crate) async fn start_run(
        &self,
        id: &str,
    ) -> Result<(Arc<Thread>, Arc<Agent>, OwnedMutexGuard<()>), ServerError> {
        // A client can send its next message as soon as it sees the last event of a run,
        // which is just before the run is over. Wait a moment before reporting a conflict.
        let mut attempts = 0;
        let (thread, guard) = loop {
            match self.reserve(id) {
                Err(ServerError::Conflict(_)) if attempts < 10 => {
                    attempts += 1;
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                result => break result?,
            }
        };
        let agent = thread
            .agent
            .get_or_try_init(|| async { (self.factory)().await.map(Arc::new) })
            .await
            .cloned();
        match agent {
            Ok(agent) => Ok((thread, agent, guard)),
            Err(e) => {
                eprintln!("Warning: Failed to create an agent: {}", e);
                self.threads.lock().remove(id);
                Err(ServerError::Internal("Failed to create an agent".into()))
            }
        }
    }

    fn reserve(&self, id: &str) -> Result<(Arc<Thread>, OwnedMutexGuard<()>), ServerError> {
        if id.is_empty() || id.len() > MAX_THREAD_ID_LEN {
            return Err(ServerError::InvalidRequest(format!(
                "thread_id must have 1 to {MAX_THREAD_ID_LEN} bytes"
            )));
        }

        // Runs are reserved only while this lock is held, so a thread can't start a run
        // while it is being removed.
        let mut threads = self.threads.lock();
        if !threads.contains_key(id) {
            if threads.len() >= self.max_threads {
                Self::remove_least_recently_used(&mut threads)?;
            }
            threads.insert(id.to_string(), Arc::new(Thread::new()));
        }

        let thread = Arc::clone(&threads[id]);
        let guard = Arc::clone(&thread.run).try_lock_owned().map_err(|_| {
            ServerError::Conflict("The thread is still working on another message".into())
        })?;
        *thread.last_used.lock() = Instant::now();
        Ok((thread, guard))
    }

    fn remove_least_recently_used(
        threads: &mut HashMap<String, Arc<Thread>>,
    ) -> Result<(), ServerError> {
        let id = threads
            .iter()
            .filter(|(_, thread)| thread.run.try_lock().is_ok())
            .min_by_key(|(_, thread)| *thread.last_used.lock())
            .map(|(id, _)| id.clone())
            .ok_or_else(|| ServerError::Unavailable("Too many active threads".into()))?;

        if let Some(agent) = threads.remove(&id).and_then(|t| t.agent().cloned()) {
            tokio::spawn(async move { agent.shutdown().await });
        }
        Ok(())
    }
}
