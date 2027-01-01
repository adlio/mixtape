//! HTTP handlers for the AgentCore runtime protocol.
//!
//! Implements the [AgentCore HTTP protocol contract][contract]:
//!
//! - `GET /ping` — Health check endpoint
//! - `POST /invocations` — Agent invocation endpoint (returns SSE stream)
//!
//! [contract]: https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/runtime-http-protocol-contract.html

use std::convert::Infallible;
use std::sync::Arc;

use axum::{
    extract::State,
    http::HeaderMap,
    response::sse::{Event, KeepAlive, Sse},
    Json,
};
use futures::stream::Stream;
use mixtape_core::events::AgentEvent;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tokio_stream::StreamExt;

use super::convert::{convert_event, ConversionContext};
use super::events::{AgentCoreEvent, InvocationRequest, PingResponse};
use crate::state::AppState;

/// AgentCore session ID header injected by the platform.
pub const SESSION_ID_HEADER: &str = "x-amzn-bedrock-agentcore-runtime-session-id";

/// AgentCore user ID header injected by the platform.
#[allow(dead_code)]
pub const USER_ID_HEADER: &str = "x-amzn-bedrock-agentcore-runtime-user-id";

const DEFAULT_THREAD_ID: &str = "agentcore-default";

/// Handle health check requests.
///
/// Returns `{"status": "Healthy", "time_of_last_update": <unix_timestamp>}`.
pub async fn ping_handler() -> Json<PingResponse> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    Json(PingResponse {
        status: "Healthy".to_string(),
        time_of_last_update: now,
    })
}

/// Handle agent invocation requests.
///
/// Accepts a JSON body with a `prompt` field and returns an SSE stream
/// of [`AgentCoreEvent`]s. The AgentCore platform injects session and user
/// ID headers which are used as the thread identifier.
pub async fn invocations_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<InvocationRequest>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let prompt = request.prompt;

    let session_id = headers
        .get(SESSION_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    // Use the AgentCore session ID as the thread ID so that multiple
    // invocations within the same AgentCore session share conversation state.
    let thread_id = session_id
        .as_deref()
        .unwrap_or(DEFAULT_THREAD_ID)
        .to_string();

    let (tx, rx) = mpsc::channel::<AgentCoreEvent>(100);

    tokio::spawn(async move {
        let (thread, agent, _guard) = match state.start_run(&thread_id).await {
            Ok(result) => result,
            Err(e) => {
                let _ = tx
                    .send(AgentCoreEvent::RunError {
                        message: e.to_string(),
                    })
                    .await;
                return;
            }
        };

        // Drop the thread reference — we only need the agent now.
        drop(thread);

        let ctx = Arc::new(parking_lot::Mutex::new(ConversionContext::new()));

        let ctx_for_hook = ctx.clone();
        let tx_for_hook = tx.clone();
        let hook_id = agent.add_hook(move |event: &AgentEvent| {
            let mut ctx_guard = ctx_for_hook.lock();
            let agentcore_events = convert_event(event, &mut ctx_guard);
            for agentcore_event in agentcore_events {
                let _ = tx_for_hook.try_send(agentcore_event);
            }
        });

        match agent.run(&prompt).await {
            Ok(_) => {}
            Err(e) => {
                let _ = tx
                    .send(AgentCoreEvent::RunError {
                        message: e.to_string(),
                    })
                    .await;
            }
        }

        agent.remove_hook(hook_id);
    });

    let stream = ReceiverStream::new(rx).map(|event| {
        let json = serde_json::to_string(&event).unwrap_or_else(|e| {
            serde_json::json!({
                "type": "run_error",
                "message": format!("Failed to serialize event: {}", e)
            })
            .to_string()
        });
        Ok::<_, Infallible>(Event::default().data(json))
    });

    Sse::new(stream).keep_alive(KeepAlive::default())
}

#[cfg(test)]
#[path = "handler_tests.rs"]
mod tests;
