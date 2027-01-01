//! AWS Bedrock AgentCore server example.
//!
//! This example shows how to run a mixtape agent as an AgentCore runtime.
//! AgentCore expects:
//! - Container listening on port 8080
//! - `GET /ping` for health checks
//! - `POST /invocations` for agent execution
//!
//! # Running locally
//!
//! ```bash
//! cargo run --example agentcore_server --features agentcore
//! ```
//!
//! # Testing
//!
//! ```bash
//! # Health check
//! curl http://localhost:8080/ping
//!
//! # Invoke the agent
//! curl -X POST http://localhost:8080/invocations \
//!   -H "Content-Type: application/json" \
//!   -d '{"prompt": "Hello, agent!"}'
//! ```

use mixtape_core::Agent;
use mixtape_server::MixtapeRouter;

async fn build_agent() -> mixtape_core::Result<Agent> {
    // Configure your agent with a provider.
    //
    // For AgentCore, agents typically run headlessly with all tools trusted
    // (no interactive permission prompts). Configure your agent accordingly:
    //
    //   Agent::builder()
    //       .bedrock(ClaudeSonnet4)
    //       .tool(my_tool)
    //       .build()
    //       .await
    //
    // For this example, we just show the structure:
    todo!("Configure your agent with a provider and tools")
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let app = MixtapeRouter::new(build_agent).with_agentcore().build()?;

    // AgentCore expects port 8080
    let port = std::env::var("PORT").unwrap_or_else(|_| "8080".to_string());
    let addr = format!("0.0.0.0:{}", port);
    println!("AgentCore server listening on {}", addr);

    let listener = tokio::net::TcpListener::bind(&addr).await?;
    axum::serve(listener, app).await?;

    Ok(())
}
