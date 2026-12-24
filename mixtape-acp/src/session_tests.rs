use std::sync::Arc;

use mixtape_core::{
    provider::{ModelProvider, ProviderError},
    types::{ContentBlock, Message, Role, StopReason, ToolDefinition},
    ModelResponse,
};

use super::SessionManager;

// A minimal mock provider so we can build real Agent instances without
// making any network calls.  This mirrors the pattern used in
// mixtape-core's own builder tests.
#[derive(Clone)]
struct MockProvider;

#[async_trait::async_trait]
impl ModelProvider for MockProvider {
    fn name(&self) -> &str {
        "MockProvider"
    }

    fn max_context_tokens(&self) -> usize {
        200_000
    }

    fn max_output_tokens(&self) -> usize {
        8_192
    }

    async fn generate(
        &self,
        _messages: Vec<Message>,
        _tools: Vec<ToolDefinition>,
        _system_prompt: Option<String>,
    ) -> Result<ModelResponse, ProviderError> {
        Ok(ModelResponse {
            message: Message {
                role: Role::Assistant,
                content: vec![ContentBlock::Text("ok".to_string())],
            },
            stop_reason: StopReason::EndTurn,
            usage: None,
        })
    }
}

async fn make_agent() -> Arc<mixtape_core::Agent> {
    Arc::new(
        mixtape_core::Agent::builder()
            .provider(MockProvider)
            .build()
            .await
            .expect("MockProvider build should never fail"),
    )
}

// ---------------------------------------------------------------------------
// SessionManager::new / Default
// ---------------------------------------------------------------------------

#[test]
fn new_session_manager_starts_empty() {
    let mgr = SessionManager::new();
    assert!(mgr.get("any-session").is_none());
}

#[test]
fn default_session_manager_starts_empty() {
    let mgr = SessionManager::default();
    assert!(mgr.get("any-session").is_none());
}

// ---------------------------------------------------------------------------
// SessionManager::insert / get
// ---------------------------------------------------------------------------

#[tokio::test]
async fn insert_then_get_returns_agent() {
    let mgr = SessionManager::new();
    let agent = make_agent().await;

    mgr.insert("sess-1".to_string(), Arc::clone(&agent));

    let retrieved = mgr.get("sess-1");
    assert!(
        retrieved.is_some(),
        "should find the agent we just inserted"
    );
    assert!(
        Arc::ptr_eq(&agent, &retrieved.unwrap()),
        "retrieved agent should be the same Arc as the inserted one"
    );
}

#[test]
fn get_missing_key_returns_none() {
    let mgr = SessionManager::new();
    assert!(mgr.get("does-not-exist").is_none());
}

#[tokio::test]
async fn get_after_overwrite_returns_latest_agent() {
    let mgr = SessionManager::new();
    let first = make_agent().await;
    let second = make_agent().await;

    mgr.insert("sess".to_string(), Arc::clone(&first));
    mgr.insert("sess".to_string(), Arc::clone(&second));

    let retrieved = mgr.get("sess").expect("session must exist");
    assert!(
        Arc::ptr_eq(&second, &retrieved),
        "overwritten session should return the second agent"
    );
}

// ---------------------------------------------------------------------------
// SessionManager::spawn_run and cancel
// ---------------------------------------------------------------------------

#[tokio::test]
async fn missing_session_has_no_runs() {
    let mgr = SessionManager::new();
    assert!(mgr.spawn_run("never-existed", |_| async {}).is_none());
    assert!(!mgr.cancel("never-existed"));
}

#[tokio::test]
async fn runs_of_one_session_wait_for_each_other() {
    let mgr = SessionManager::new();
    mgr.insert("sess".to_string(), make_agent().await);
    let (release, released) = tokio::sync::oneshot::channel::<()>();

    let first = mgr.spawn_run("sess", |_| released).unwrap();
    let second = mgr.spawn_run("sess", |_| async {}).unwrap();
    tokio::task::yield_now().await;
    assert!(!second.is_finished());

    release.send(()).unwrap();
    first.await.unwrap().unwrap();
    second.await.unwrap();
}

#[tokio::test]
async fn cancel_stops_active_and_waiting_runs_of_that_session_only() {
    let mgr = SessionManager::new();
    mgr.insert("sess".to_string(), make_agent().await);
    mgr.insert("other".to_string(), make_agent().await);

    let active = mgr.spawn_run("sess", |_| std::future::pending::<()>());
    let waiting = mgr.spawn_run("sess", |_| async {});
    let other = mgr.spawn_run("other", |_| async {});
    assert!(mgr.cancel("sess"));

    assert!(active.unwrap().await.unwrap_err().is_cancelled());
    assert!(waiting.unwrap().await.unwrap_err().is_cancelled());
    other.unwrap().await.unwrap();

    // The session can run again
    mgr.spawn_run("sess", |_| async {}).unwrap().await.unwrap();
}

// ---------------------------------------------------------------------------
// Multiple sessions coexist independently
// ---------------------------------------------------------------------------

#[tokio::test]
async fn multiple_sessions_coexist() {
    let mgr = SessionManager::new();
    let a = make_agent().await;
    let b = make_agent().await;

    mgr.insert("alpha".to_string(), Arc::clone(&a));
    mgr.insert("beta".to_string(), Arc::clone(&b));

    assert!(Arc::ptr_eq(&a, &mgr.get("alpha").unwrap()));
    assert!(Arc::ptr_eq(&b, &mgr.get("beta").unwrap()));
}
