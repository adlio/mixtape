mod common;

use common::MockProvider;
use mixtape_core::provider::{ModelProvider, ProviderError};

use mixtape_core::types::{ContentBlock, Message, Role, ToolDefinition};
use mixtape_core::{Agent, AgentError, ModelResponse, Tool, ToolError, ToolResult};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Records the messages of the last model call.
struct RecordingProvider {
    inner: MockProvider,
    last_messages: Arc<Mutex<Vec<Message>>>,
}

#[async_trait::async_trait]
impl ModelProvider for RecordingProvider {
    fn name(&self) -> &str {
        "RecordingProvider"
    }

    fn max_context_tokens(&self) -> usize {
        self.inner.max_context_tokens()
    }

    fn max_output_tokens(&self) -> usize {
        self.inner.max_output_tokens()
    }

    async fn generate(
        &self,
        messages: Vec<Message>,
        tools: Vec<ToolDefinition>,
        system_prompt: Option<String>,
    ) -> Result<ModelResponse, ProviderError> {
        *self.last_messages.lock().unwrap() = messages.clone();
        self.inner.generate(messages, tools, system_prompt).await
    }
}

struct EndlessTool;

impl Tool for EndlessTool {
    type Input = serde_json::Value;

    fn name(&self) -> &str {
        "endless"
    }

    fn description(&self) -> &str {
        "Never returns"
    }

    async fn execute(&self, _input: serde_json::Value) -> Result<ToolResult, ToolError> {
        std::future::pending().await
    }
}

async fn agent(inner: MockProvider) -> (Agent, Arc<Mutex<Vec<Message>>>) {
    let last_messages = Arc::default();
    let agent = Agent::builder()
        .provider(RecordingProvider {
            inner,
            last_messages: Arc::clone(&last_messages),
        })
        .add_trusted_tool(EndlessTool)
        .build()
        .await
        .unwrap();
    (agent, last_messages)
}

fn roles(messages: &[Message]) -> Vec<Role> {
    messages.iter().map(|message| message.role).collect()
}

#[tokio::test]
async fn test_run_after_cancelled_tool_call_completes_the_history() {
    let provider = MockProvider::new()
        .with_tool_use("endless", serde_json::json!({}))
        .with_text("second");
    let (agent, last_messages) = agent(provider).await;

    let run = tokio::time::timeout(Duration::from_millis(50), agent.run("first")).await;
    assert!(run.is_err(), "the run should be cancelled");
    assert_eq!(agent.run("next").await.unwrap(), "second");

    let messages = last_messages.lock().unwrap();
    assert_eq!(
        roles(&messages),
        [
            Role::User,
            Role::Assistant,
            Role::User,
            Role::Assistant,
            Role::User
        ]
    );
    let call = messages[1].tool_uses()[0].id.clone();
    assert!(matches!(
        &messages[2].content[..],
        [ContentBlock::ToolResult(result)] if result.tool_use_id == call
    ));
    assert_eq!(messages[4].text(), "next");
}

#[tokio::test]
async fn test_run_after_failed_model_call_keeps_roles_alternating() {
    let (agent, last_messages) = agent(MockProvider::new()).await;

    assert!(agent.run("first").await.is_err());
    assert!(agent.run("next").await.is_err());

    assert_eq!(
        roles(&last_messages.lock().unwrap()),
        [Role::User, Role::Assistant, Role::User]
    );
}

struct QuickTool;

impl Tool for QuickTool {
    type Input = serde_json::Value;

    fn name(&self) -> &str {
        "quick"
    }

    fn description(&self) -> &str {
        "Returns at once"
    }

    async fn execute(&self, _input: serde_json::Value) -> Result<ToolResult, ToolError> {
        Ok("ok".into())
    }
}

#[tokio::test]
async fn test_run_stops_at_the_limit_of_model_calls() {
    let provider = MockProvider::new()
        .with_tool_use("quick", serde_json::json!({}))
        .with_tool_use("quick", serde_json::json!({}))
        .with_text("Done");
    let last_messages: Arc<Mutex<Vec<Message>>> = Arc::default();
    let agent = Agent::builder()
        .provider(RecordingProvider {
            inner: provider,
            last_messages: Arc::clone(&last_messages),
        })
        .add_trusted_tool(QuickTool)
        .with_max_model_calls(2)
        .build()
        .await
        .unwrap();

    let error = agent.run("Work").await.unwrap_err();
    assert!(matches!(error, AgentError::MaxModelCallsExceeded(2)));

    // The next run has its own limit and continues the conversation
    let response = agent.run("Continue").await.unwrap();
    assert_eq!(response.text(), "Done");
    assert_eq!(response.model_calls, 1);
    let messages = last_messages.lock().unwrap();
    assert_eq!(
        roles(&messages),
        [
            Role::User,
            Role::Assistant,
            Role::User,
            Role::Assistant,
            Role::User,
            Role::Assistant,
            Role::User
        ]
    );
}
