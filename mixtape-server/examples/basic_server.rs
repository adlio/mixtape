//! Basic mixtape server example with AG-UI support.
//!
//! This example creates an HTTP server that exposes an agent via AG-UI protocol.
//!
//! Run with:
//! ```sh
//! cargo run -p mixtape-server --example basic_server --features agui
//! ```
//!
//! Test with curl:
//! ```sh
//! curl -X POST http://localhost:3000/api/copilotkit \
//!   -H "Content-Type: application/json" \
//!   -d '{"message": "Hello!"}' \
//!   -N
//! ```
//!
//! The endpoints have no authentication, so this example listens only on this machine.

use mixtape_core::{Agent, ClaudeHaiku4_5};
use mixtape_server::MixtapeRouter;

/// Creates the agent for each thread
async fn build_agent() -> mixtape_core::Result<Agent> {
    Agent::builder()
        .bedrock(ClaudeHaiku4_5)
        .with_system_prompt("You are a helpful assistant.")
        .interactive() // Enable permission prompts (for demonstration)
        .build()
        .await
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Build the router with AG-UI endpoint
    let app = MixtapeRouter::new(build_agent)
        .with_agui("/api/copilotkit") // SSE endpoint
        .build()?;

    // Start the server
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    println!("Server running at http://localhost:3000");
    println!("AG-UI endpoint: POST http://localhost:3000/api/copilotkit");
    println!("Interrupt endpoint: POST http://localhost:3000/api/copilotkit/interrupt");

    axum::serve(listener, app).await?;

    Ok(())
}
