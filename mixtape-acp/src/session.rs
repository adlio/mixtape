use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use mixtape_core::Agent;
use parking_lot::RwLock;
use tokio::task::{AbortHandle, JoinHandle};

/// Manages the mapping from ACP session IDs to mixtape Agent instances.
///
/// Each ACP session gets its own Agent instance since agents maintain
/// internal conversation state (conversation manager, session store).
#[derive(Default)]
pub(crate) struct SessionManager {
    sessions: RwLock<HashMap<String, Session>>,
}

struct Session {
    agent: Arc<Agent>,
    /// Held by the active run, so that runs don't mix in one conversation.
    turn: Arc<tokio::sync::Mutex<()>>,
    /// The active run and any that wait for it.
    runs: Vec<AbortHandle>,
}

impl SessionManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert a new agent for the given session ID.
    pub fn insert(&self, session_id: String, agent: Arc<Agent>) {
        let session = Session {
            agent,
            turn: Arc::default(),
            runs: Vec::new(),
        };
        self.sessions.write().insert(session_id, session);
    }

    /// Get the agent for a session, if it exists.
    #[cfg(test)]
    pub fn get(&self, session_id: &str) -> Option<Arc<Agent>> {
        let sessions = self.sessions.read();
        sessions
            .get(session_id)
            .map(|session| Arc::clone(&session.agent))
    }

    /// Start a run on the multi-threaded runtime, after earlier runs of the session end.
    ///
    /// Returns `None` if the session doesn't exist.
    pub fn spawn_run<F, Fut>(&self, session_id: &str, run: F) -> Option<JoinHandle<Fut::Output>>
    where
        F: FnOnce(Arc<Agent>) -> Fut + Send + 'static,
        Fut: Future + Send + 'static,
        Fut::Output: Send + 'static,
    {
        let mut sessions = self.sessions.write();
        let session = sessions.get_mut(session_id)?;
        let agent = Arc::clone(&session.agent);
        let turn = Arc::clone(&session.turn);

        let handle = tokio::spawn(async move {
            let _turn = turn.lock_owned().await;
            run(agent).await
        });
        session.runs.retain(|run| !run.is_finished());
        session.runs.push(handle.abort_handle());
        Some(handle)
    }

    /// Stop all runs of a session. The session stays usable.
    ///
    /// Returns `false` if the session doesn't exist.
    pub fn cancel(&self, session_id: &str) -> bool {
        match self.sessions.write().get_mut(session_id) {
            Some(session) => {
                session.runs.drain(..).for_each(|run| run.abort());
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
