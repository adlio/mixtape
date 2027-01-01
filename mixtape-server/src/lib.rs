//! HTTP server and AG-UI protocol support for mixtape agents.
//!
//! This crate provides HTTP endpoints for running mixtape agents via web services,
//! with optional support for the AG-UI protocol used by CopilotKit.
//!
//! # Features
//!
//! - `agui` - Enable AG-UI protocol support for CopilotKit integration
//!
//! # Security
//!
//! The endpoints have no authentication. Anyone who can reach them can run the agent and,
//! with a thread's ID, continue that thread and approve its tool calls. The example listens
//! only on this machine. Before you listen on other addresses, add your own authentication
//! and check that the caller owns the `thread_id` in the request.
//!
//! # Example
//!
//! ```rust,no_run
//! use mixtape_server::MixtapeRouter;
//! use mixtape_core::Agent;
//!
//! # async fn example() -> Result<(), Box<dyn std::error::Error>> {
//! // Creates the agent for each thread (requires provider feature in mixtape-core)
//! # async fn build_agent() -> mixtape_core::Result<Agent> { todo!() }
//!
//! // Build the router with AG-UI support
//! let app = MixtapeRouter::new(build_agent)
//!     .with_agui("/api/copilotkit")
//!     .build()?;
//!
//! // Serve with axum
//! let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
//! axum::serve(listener, app).await?;
//! # Ok(())
//! # }
//! ```

pub mod error;
pub mod router;
#[cfg_attr(not(feature = "agui"), allow(dead_code))]
pub(crate) mod state;

#[cfg(feature = "agui")]
pub(crate) mod agui;

#[cfg(feature = "agentcore")]
pub(crate) mod agentcore;

// Re-exports
pub use error::{BuildError, ServerError, ServerResult};
pub use router::MixtapeRouter;

// AG-UI protocol types (for consumers who need to reference the event types)
#[cfg(feature = "agui")]
pub use agui::events::{
    AguiEvent, GrantScope, InterruptData, InterruptResponse, InterruptType, MessageRole,
};

#[cfg(feature = "agentcore")]
pub use agentcore::events::{AgentCoreEvent, InvocationRequest, PingResponse};
