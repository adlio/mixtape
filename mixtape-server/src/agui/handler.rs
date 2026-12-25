//! HTTP handlers for AG-UI protocol endpoints.

use std::convert::Infallible;
use std::sync::Arc;

use axum::{
    extract::State,
    response::sse::{Event, KeepAlive, Sse},
    Json,
};
use futures::stream::Stream;
use mixtape_core::events::AgentEvent;
use mixtape_core::permission::{AuthorizationResponse, Grant, Scope};
use serde::Deserialize;
use tokio::sync::mpsc;
use tokio_stream::wrappers::UnboundedReceiverStream;
use tokio_stream::StreamExt;

use super::convert::{convert_event, ConversionContext};
use super::events::{AguiEvent, GrantScope, InterruptResponse};
use crate::error::ServerError;
use crate::state::{AppState, PendingCall};

/// Request body for running an agent.
#[derive(Debug, Deserialize)]
pub struct AgentRequest {
    /// User message to send to the agent.
    pub message: String,
    /// Thread ID for conversation continuity.
    ///
    /// Anyone who knows a thread's ID can continue it and answer its interrupts.
    #[serde(default)]
    pub thread_id: Option<String>,
    /// Run ID for this specific run.
    #[serde(default)]
    pub run_id: Option<String>,
    /// Optional run options (included for AG-UI protocol compatibility).
    #[serde(default)]
    #[allow(dead_code)]
    pub options: RunOptions,
}

/// Options for agent run.
#[derive(Debug, Deserialize)]
pub struct RunOptions {
    /// Whether to stream responses (always true for AG-UI, included for compatibility).
    #[serde(default = "default_true")]
    #[allow(dead_code)]
    pub stream: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self { stream: true }
    }
}

fn default_true() -> bool {
    true
}

/// Request body for responding to an interrupt (permission request).
#[derive(Debug, Deserialize)]
pub struct InterruptRequest {
    /// The thread that raised the interrupt (from the `RUN_STARTED` event).
    pub thread_id: String,
    /// The interrupt ID to respond to.
    pub interrupt_id: String,
    /// The response action.
    pub response: InterruptResponse,
}

/// Handle AG-UI protocol requests.
///
/// Accepts POST with AgentRequest body, returns SSE stream of AG-UI events. The run stops
/// when the client closes the stream.
pub async fn agui_handler(
    State(state): State<AppState>,
    Json(request): Json<AgentRequest>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ServerError> {
    let thread_id = request
        .thread_id
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let run_id = request
        .run_id
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let message = request.message;
    let (thread, agent, run_guard) = state.start_run(&thread_id).await?;

    // Create channel for AG-UI events
    let (tx, rx) = mpsc::unbounded_channel::<AguiEvent>();

    // Spawn agent run task
    let thread_id_clone = thread_id.clone();
    let run_id_clone = run_id.clone();

    tokio::spawn(async move {
        // Reserve the thread until this run is over
        let _run_guard = run_guard;

        // Create conversion context with shared state
        let ctx = Arc::new(parking_lot::Mutex::new(ConversionContext::new(
            thread_id_clone,
            run_id_clone,
        )));

        // Add hook to forward events (capture hook ID for cleanup)
        let ctx_for_hook = ctx.clone();
        let tx_for_hook = tx.clone();
        let thread_for_hook = thread.clone();
        let hook_id = agent.add_hook(move |event: &AgentEvent| {
            if let AgentEvent::PermissionRequired {
                proposal_id,
                tool_name,
                params_hash,
                ..
            } = event
            {
                thread_for_hook.pending.lock().insert(
                    proposal_id.clone(),
                    PendingCall {
                        tool_name: tool_name.clone(),
                        params_hash: params_hash.clone(),
                    },
                );
            }

            let mut ctx_guard = ctx_for_hook.lock();
            let agui_events = convert_event(event, &mut ctx_guard);
            for agui_event in agui_events {
                let _ = tx_for_hook.send(agui_event);
            }
        });

        // Run the agent, and stop when the client disconnects. The client could no longer see
        // what the agent does or answer its interrupts.
        tokio::select! {
            result = agent.run(&message) => {
                // RunCompleted event is already emitted via hook
                if let Err(e) = result {
                    let _ = tx.send(AguiEvent::RunError {
                        message: e.to_string(),
                        code: None,
                    });
                }
            }
            () = tx.closed() => {}
        }

        // Clean up: remove the hook after the run completes
        agent.remove_hook(hook_id);
        thread.pending.lock().clear();
    });

    // Convert channel to SSE stream
    let stream = UnboundedReceiverStream::new(rx).map(|event| {
        let json = serde_json::to_string(&event).unwrap_or_else(|e| {
            serde_json::json!({
                "type": "RUN_ERROR",
                "message": format!("Failed to serialize event: {}", e)
            })
            .to_string()
        });
        Ok::<_, Infallible>(Event::default().data(json))
    });

    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

/// Handle interrupt responses (permission decisions).
///
/// This endpoint receives permission decisions from the frontend and
/// forwards them to the thread's agent. A grant always covers the tool call that the
/// interrupt was about.
pub async fn interrupt_handler(
    State(state): State<AppState>,
    Json(request): Json<InterruptRequest>,
) -> Result<Json<serde_json::Value>, ServerError> {
    let not_found = || ServerError::Permission("No such pending interrupt".to_string());
    let thread = state.thread(&request.thread_id).ok_or_else(not_found)?;
    let agent = thread.agent().ok_or_else(not_found)?;
    let call = thread
        .pending
        .lock()
        .remove(&request.interrupt_id)
        .ok_or_else(not_found)?;

    // Convert InterruptResponse to AuthorizationResponse
    let auth_response = match request.response {
        InterruptResponse::ApproveOnce => AuthorizationResponse::Once,
        InterruptResponse::TrustTool { scope } => {
            let core_scope = convert_scope(scope);
            AuthorizationResponse::Trust {
                grant: Grant::tool(call.tool_name).with_scope(core_scope),
            }
        }
        InterruptResponse::TrustExact { scope } => {
            let core_scope = convert_scope(scope);
            AuthorizationResponse::Trust {
                grant: Grant::exact(call.tool_name, call.params_hash).with_scope(core_scope),
            }
        }
        InterruptResponse::Deny { reason } => AuthorizationResponse::Deny { reason },
    };

    agent
        .respond_to_authorization(&request.interrupt_id, auth_response)
        .await
        .map_err(|e| ServerError::Permission(e.to_string()))?;

    Ok(Json(serde_json::json!({ "status": "ok" })))
}

/// Convert AG-UI GrantScope to mixtape-core Scope.
fn convert_scope(scope: GrantScope) -> Scope {
    match scope {
        GrantScope::Session => Scope::Session,
        GrantScope::Persistent => Scope::Persistent,
    }
}

#[cfg(test)]
#[path = "handler_tests.rs"]
mod tests;
