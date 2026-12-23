mod common;

use common::{Calculator, MockProvider};
use mixtape_core::{
    Agent, AgentEvent, AuthorizationResponse, FileGrantStore, Grant, GrantStore, Scope,
};
use std::path::Path;

/// Runs an agent that calls the calculator once, answering the approval request with the
/// grant that `make_grant` builds from the request's parameter hash.
///
/// Returns whether the tool ran and the grants the agent holds afterwards.
async fn run_with_grant(path: &Path, make_grant: impl FnOnce(&str) -> Grant) -> (bool, Vec<Grant>) {
    let provider = MockProvider::new()
        .with_tool_use("calculate", serde_json::json!({"expression": "2+2"}))
        .with_text("done");
    let agent = Agent::builder()
        .provider(provider)
        .add_tool(Calculator)
        .interactive()
        .with_grant_store(FileGrantStore::new(path))
        .build()
        .await
        .unwrap();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    agent.add_hook(move |event: &AgentEvent| {
        if let AgentEvent::PermissionRequired {
            proposal_id,
            params_hash,
            ..
        } = event
        {
            tx.send((proposal_id.clone(), params_hash.clone())).unwrap();
        }
    });

    let respond = async {
        let (proposal_id, params_hash) = rx.recv().await.unwrap();
        let grant = make_grant(&params_hash);
        agent
            .respond_to_authorization(&proposal_id, AuthorizationResponse::Trust { grant })
            .await
            .unwrap();
    };
    let (response, ()) = tokio::join!(agent.run("What is 2+2?"), respond);

    let grants = agent.authorizer().read().await.grants().await.unwrap();
    (response.unwrap().tool_calls[0].success, grants)
}

#[tokio::test]
async fn test_trust_response_keeps_scope() {
    for (scope, saved) in [(Scope::Session, 0), (Scope::Persistent, 1)] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grants.json");

        let (ran, grants) = run_with_grant(&path, |hash| {
            Grant::exact("calculate", hash).with_scope(scope)
        })
        .await;

        assert!(ran);
        assert_eq!(grants.len(), 1);
        assert_eq!(grants[0].scope, scope);
        let reopened = FileGrantStore::new(&path);
        assert_eq!(reopened.load_all().await.unwrap().len(), saved, "{scope}");
    }
}

#[tokio::test]
async fn test_trust_response_for_another_call_is_denied() {
    for grant in [
        Grant::tool("other_tool"),
        Grant::exact("calculate", "other_hash"),
    ] {
        let dir = tempfile::tempdir().unwrap();

        let (ran, grants) = run_with_grant(&dir.path().join("grants.json"), |_| grant).await;

        assert!(!ran);
        assert!(grants.is_empty());
    }
}
