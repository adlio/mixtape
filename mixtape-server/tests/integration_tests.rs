//! Integration tests for mixtape-server.
//!
//! These tests verify the full request→hook→agent→events→SSE flow.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use mixtape_core::test_utils::MockProvider;
use mixtape_core::Agent;
use mixtape_server::MixtapeRouter;
use tower::ServiceExt;

/// Helper to build a router whose agents share a mock provider.
fn mock_router(provider: MockProvider) -> axum::Router {
    MixtapeRouter::new(move || Agent::builder().provider(provider.clone()).build())
        .with_agui("/api/copilotkit")
        .build()
        .unwrap()
}

/// Helper to create SSE request body.
fn sse_request(message: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/api/copilotkit")
        .header("Content-Type", "application/json")
        .body(Body::from(format!(r#"{{"message": "{}"}}"#, message)))
        .unwrap()
}

/// Collect SSE events from response body.
async fn collect_sse_events(body: Body) -> Vec<String> {
    let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes);
    text.lines()
        .filter(|line| line.starts_with("data: "))
        .map(|line| line.strip_prefix("data: ").unwrap().to_string())
        .collect()
}

/// Extract event type names from SSE event JSON strings.
fn extract_event_types(events: &[String]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| {
            serde_json::from_str::<serde_json::Value>(e)
                .ok()
                .and_then(|v| v.get("type").and_then(|t| t.as_str().map(String::from)))
        })
        .collect()
}

// ============================================================================
// Hook Lifecycle Tests
// ============================================================================

#[tokio::test]
async fn test_hooks_receive_events_during_request() {
    let provider = MockProvider::new().with_text("Hello!");
    let app = mock_router(provider);

    let response = app.oneshot(sse_request("Hi")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let events = collect_sse_events(response.into_body()).await;
    let event_types = extract_event_types(&events);

    assert!(event_types.contains(&"RUN_STARTED".to_string()));
    assert!(event_types.contains(&"RUN_FINISHED".to_string()));
}

#[tokio::test]
async fn test_multiple_requests_produce_consistent_events() {
    let mut event_counts = Vec::new();

    for i in 0..3 {
        let provider = MockProvider::new().with_text(format!("Response {}", i));
        let app = mock_router(provider);

        let response = app.oneshot(sse_request("Hi")).await.unwrap();
        let events = collect_sse_events(response.into_body()).await;
        event_counts.push(events.len());
    }

    // All requests should produce the same number of events
    assert!(
        event_counts.iter().all(|&c| c == event_counts[0]),
        "Event counts should be consistent: {:?}",
        event_counts
    );
}

// ============================================================================
// SSE Stream Tests
// ============================================================================

#[tokio::test]
async fn test_sse_stream_format() {
    let provider = MockProvider::new().with_text("Hello, world!");
    let app = mock_router(provider);

    let response = app.oneshot(sse_request("Hi")).await.unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "text/event-stream"
    );

    let events = collect_sse_events(response.into_body()).await;
    for event in &events {
        assert!(
            serde_json::from_str::<serde_json::Value>(event).is_ok(),
            "Event should be valid JSON: {}",
            event
        );
    }
}

#[tokio::test]
async fn test_sse_event_sequence() {
    let provider = MockProvider::new().with_text("Test response");
    let app = mock_router(provider);

    let response = app.oneshot(sse_request("Hello")).await.unwrap();
    let events = collect_sse_events(response.into_body()).await;
    let event_types = extract_event_types(&events);

    assert_eq!(event_types.first(), Some(&"RUN_STARTED".to_string()));
    assert_eq!(event_types.last(), Some(&"RUN_FINISHED".to_string()));
    assert!(event_types.contains(&"TEXT_MESSAGE_START".to_string()));
    assert!(event_types.contains(&"TEXT_MESSAGE_END".to_string()));
}

#[tokio::test]
async fn test_sse_tool_call_events() {
    let provider = MockProvider::new()
        .with_tool_use("calculator", serde_json::json!({"expression": "2+2"}))
        .with_text("The answer is 4");

    let app = mock_router(provider);

    let response = app.oneshot(sse_request("What is 2+2?")).await.unwrap();
    let events = collect_sse_events(response.into_body()).await;
    let event_types = extract_event_types(&events);

    assert!(event_types.contains(&"TOOL_CALL_START".to_string()));
    assert!(event_types.contains(&"TOOL_CALL_ARGS".to_string()));
    assert!(event_types.contains(&"TOOL_CALL_END".to_string()));
}

#[tokio::test]
async fn test_sse_uses_provided_thread_and_run_ids() {
    let provider = MockProvider::new().with_text("Hello!");
    let app = mock_router(provider);

    let request = Request::builder()
        .method("POST")
        .uri("/api/copilotkit")
        .header("Content-Type", "application/json")
        .body(Body::from(
            r#"{"message": "Hi", "thread_id": "thread-123", "run_id": "run-456"}"#,
        ))
        .unwrap();

    let response = app.oneshot(request).await.unwrap();
    let events = collect_sse_events(response.into_body()).await;

    let run_started = events
        .iter()
        .find(|e| e.contains("RUN_STARTED"))
        .expect("Should have RUN_STARTED");

    let parsed: serde_json::Value = serde_json::from_str(run_started).unwrap();
    assert_eq!(parsed["thread_id"], "thread-123");
    assert_eq!(parsed["run_id"], "run-456");
}

#[tokio::test]
async fn test_sse_generates_ids_when_not_provided() {
    let provider = MockProvider::new().with_text("Hello!");
    let app = mock_router(provider);

    let response = app.oneshot(sse_request("Hi")).await.unwrap();
    let events = collect_sse_events(response.into_body()).await;

    let run_started = events
        .iter()
        .find(|e| e.contains("RUN_STARTED"))
        .expect("Should have RUN_STARTED");

    let parsed: serde_json::Value = serde_json::from_str(run_started).unwrap();
    let thread_id = parsed["thread_id"].as_str().unwrap();
    let run_id = parsed["run_id"].as_str().unwrap();

    assert!(
        uuid::Uuid::parse_str(thread_id).is_ok(),
        "thread_id should be valid UUID"
    );
    assert!(
        uuid::Uuid::parse_str(run_id).is_ok(),
        "run_id should be valid UUID"
    );
}

// ============================================================================
// Error Handling Tests
// ============================================================================

#[tokio::test]
async fn test_sse_error_event_on_provider_failure() {
    let provider = MockProvider::new(); // No responses = will error
    let app = mock_router(provider);

    let response = app.oneshot(sse_request("Hi")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK); // SSE streams errors as events

    let events = collect_sse_events(response.into_body()).await;
    assert!(
        events.iter().any(|e| e.contains("RUN_ERROR")),
        "Should have RUN_ERROR event: {:?}",
        events
    );
}

#[tokio::test]
async fn test_invalid_request_body_returns_error() {
    let provider = MockProvider::new().with_text("Hello!");
    let app = mock_router(provider);

    let request = Request::builder()
        .method("POST")
        .uri("/api/copilotkit")
        .header("Content-Type", "application/json")
        .body(Body::from("not valid json"))
        .unwrap();

    let response = app.oneshot(request).await.unwrap();
    assert!(response.status().is_client_error());
}

// ============================================================================
// Thread Isolation Tests
// ============================================================================

mod threads {
    use super::*;
    use axum::Router;
    use futures::StreamExt;
    use mixtape_core::{Tool, ToolError, ToolResult};
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    struct NamedTool(&'static str);

    impl Tool for NamedTool {
        type Input = Value;

        fn name(&self) -> &str {
            self.0
        }

        fn description(&self) -> &str {
            "Test tool"
        }

        async fn execute(&self, _input: Value) -> Result<ToolResult, ToolError> {
            Ok(format!("{} ran", self.0).into())
        }
    }

    /// Router whose agents ask for approval and each get their own copy of the responses
    /// that `provider` builds. Also returns the number of agents created so far.
    fn router(
        max_threads: usize,
        provider: impl Fn() -> MockProvider + Send + Sync + 'static,
    ) -> (Router, Arc<AtomicUsize>) {
        let created = Arc::new(AtomicUsize::new(0));
        let counter = created.clone();
        let app = MixtapeRouter::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
            Agent::builder()
                .provider(provider())
                .add_tool(NamedTool("safe"))
                .add_tool(NamedTool("danger"))
                .interactive()
                .build()
        })
        .max_threads(max_threads)
        .with_agui("/api/copilotkit")
        .build()
        .unwrap();
        (app, created)
    }

    async fn post(app: &Router, path: &str, body: Value) -> axum::response::Response {
        let request = Request::builder()
            .method("POST")
            .uri(path)
            .header("Content-Type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        app.clone().oneshot(request).await.unwrap()
    }

    async fn send(app: &Router, thread_id: &str) -> axum::response::Response {
        let body = json!({"message": "Hi", "thread_id": thread_id});
        post(app, "/api/copilotkit", body).await
    }

    async fn answer(app: &Router, body: Value) -> StatusCode {
        post(app, "/api/copilotkit/interrupt", body).await.status()
    }

    /// Reads events until the run waits for approval, and returns the interrupt with the
    /// rest of the body.
    async fn next_interrupt(body: Body) -> (Value, Body) {
        let mut stream = body.into_data_stream();
        let read = async {
            while let Some(chunk) = stream.next().await {
                let text = String::from_utf8(chunk.unwrap().to_vec()).unwrap();
                for data in text.lines().filter_map(|line| line.strip_prefix("data: ")) {
                    let event: Value = serde_json::from_str(data).unwrap();
                    if event["type"] == "INTERRUPT" {
                        return event;
                    }
                }
            }
            panic!("The run ended without an interrupt");
        };
        let event = tokio::time::timeout(Duration::from_secs(5), read)
            .await
            .expect("Timed out waiting for an interrupt");
        (event, Body::from_stream(stream))
    }

    #[tokio::test]
    async fn test_threads_do_not_share_events_or_interrupts() {
        let (app, _) = router(10, || {
            MockProvider::new()
                .with_tool_use("safe", json!({"secret": "alice-data"}))
                .with_text("done")
        });
        let (alice, alice_body) = next_interrupt(send(&app, "alice").await.into_body()).await;
        let (bob, bob_body) = next_interrupt(send(&app, "bob").await.into_body()).await;
        assert_ne!(alice["interrupt_id"], bob["interrupt_id"]);

        // Bob can't answer Alice's interrupt
        let approve = json!({"action": "approve_once"});
        let status = answer(
            &app,
            json!({"thread_id": "bob", "interrupt_id": alice["interrupt_id"], "response": approve}),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        for (thread_id, interrupt, body) in [("alice", alice, alice_body), ("bob", bob, bob_body)] {
            let status = answer(
                &app,
                json!({
                    "thread_id": thread_id,
                    "interrupt_id": interrupt["interrupt_id"],
                    "response": approve,
                }),
            )
            .await;
            assert_eq!(status, StatusCode::OK);

            // Each stream has only its own run
            let events = collect_sse_events(body).await;
            let types = extract_event_types(&events);
            let count = |name: &str| types.iter().filter(|t| *t == name).count();
            assert_eq!(count("TOOL_CALL_RESULT"), 1, "{types:?}");
            assert_eq!(count("RUN_FINISHED"), 1, "{types:?}");
        }
    }

    #[tokio::test]
    async fn test_trust_covers_only_the_tool_in_the_interrupt() {
        let (app, created) = router(10, || {
            MockProvider::new()
                .with_tool_use("safe", json!({}))
                .with_tool_use("safe", json!({"other": true}))
                .with_tool_use("danger", json!({}))
                .with_text("done")
        });
        let (interrupt, body) = next_interrupt(send(&app, "t").await.into_body()).await;

        let status = answer(
            &app,
            json!({
                "thread_id": "t",
                "interrupt_id": interrupt["interrupt_id"],
                "tool_name": "danger",
                "response": {"action": "trust_tool", "scope": "session"},
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // The second `safe` call runs without asking, but `danger` still has to ask
        let (interrupt, _body) = next_interrupt(body).await;
        assert_eq!(interrupt["data"]["tool_name"], "danger");
        assert_eq!(created.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn test_thread_keeps_its_agent_and_runs_one_message_at_a_time() {
        let (app, created) = router(10, || {
            MockProvider::new()
                .with_text("first")
                .with_tool_use("safe", json!({}))
        });
        collect_sse_events(send(&app, "t").await.into_body()).await;
        let (_, _body) = next_interrupt(send(&app, "t").await.into_body()).await;
        assert_eq!(created.load(Ordering::SeqCst), 1);

        assert_eq!(send(&app, "t").await.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn test_max_threads_replaces_only_idle_threads() {
        let (app, created) = router(1, || {
            MockProvider::new()
                .with_text("first")
                .with_tool_use("safe", json!({}))
        });
        for thread_id in ["a", "b"] {
            let response = send(&app, thread_id).await;
            assert_eq!(response.status(), StatusCode::OK);
            collect_sse_events(response.into_body()).await;
        }
        assert_eq!(created.load(Ordering::SeqCst), 2);

        // `b` waits for approval, so there is no room for another thread
        let (_, _body) = next_interrupt(send(&app, "b").await.into_body()).await;
        let status = send(&app, "c").await.status();
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn test_factory_error_is_not_shown_to_the_client() {
        let app = MixtapeRouter::new(|| async {
            Err(mixtape_core::Error::Config("secret detail".to_string()))
        })
        .with_agui("/api/copilotkit")
        .build()
        .unwrap();

        let response = send(&app, "t").await;

        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await;
        assert!(!String::from_utf8_lossy(&body.unwrap()).contains("secret"));
    }

    #[tokio::test]
    async fn test_run_stops_when_the_client_disconnects() {
        let (app, _) = router(10, || {
            MockProvider::new()
                .with_tool_use("safe", json!({}))
                .with_text("second run")
        });
        let (interrupt, body) = next_interrupt(send(&app, "t").await.into_body()).await;

        drop(body);
        tokio::time::sleep(Duration::from_millis(100)).await;

        // The interrupt is gone, and the thread can run again
        let approve = json!({
            "thread_id": "t",
            "interrupt_id": interrupt["interrupt_id"],
            "response": {"action": "approve_once"},
        });
        assert_eq!(answer(&app, approve).await, StatusCode::FORBIDDEN);
        let response = send(&app, "t").await;
        assert_eq!(response.status(), StatusCode::OK);
        let events = collect_sse_events(response.into_body()).await;
        assert!(
            events.iter().any(|e| e.contains("second run")),
            "{events:?}"
        );
    }

    #[tokio::test]
    async fn test_slow_client_gets_every_event() {
        const CALLS: usize = 100;
        let app = MixtapeRouter::new(|| {
            let provider = (0..CALLS).fold(MockProvider::new(), |provider, _| {
                provider.with_tool_use("safe", json!({}))
            });
            Agent::builder()
                .provider(provider.with_text("done"))
                .add_trusted_tool(NamedTool("safe"))
                .build()
        })
        .with_agui("/api/copilotkit")
        .build()
        .unwrap();

        let response = send(&app, "t").await;
        // Let the run finish before reading anything
        tokio::time::sleep(Duration::from_millis(500)).await;

        let types = extract_event_types(&collect_sse_events(response.into_body()).await);
        let results = types.iter().filter(|t| *t == "TOOL_CALL_RESULT").count();
        assert_eq!(results, CALLS);
        assert_eq!(types.last().unwrap(), "RUN_FINISHED");
    }
}
