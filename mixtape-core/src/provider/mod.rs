//! Model providers for LLM interactions
//!
//! This module contains the `ModelProvider` trait and implementations for
//! different LLM backends (Bedrock, Anthropic, etc.)

#[cfg(feature = "anthropic")]
pub mod anthropic;
#[cfg(feature = "bedrock")]
pub mod bedrock;
pub mod retry;

use crate::events::TokenUsage;
use crate::types::{Message, StopReason, ToolDefinition, ToolUseBlock};
use futures::stream::BoxStream;
use std::error::Error;

// Re-export provider types at provider level
#[cfg(feature = "anthropic")]
pub use anthropic::AnthropicProvider;
#[cfg(feature = "bedrock")]
pub use bedrock::{
    BedrockChatCompletionsProvider, BedrockProvider, BedrockResponsesProvider, InferenceProfile,
};
pub use retry::{RetryCallback, RetryConfig, RetryInfo};

// Re-export ModelResponse from model module
pub use crate::model::ModelResponse;

/// Events from streaming model responses
#[derive(Debug, Clone)]
pub enum StreamEvent {
    /// Incremental text delta
    TextDelta(String),
    /// Tool use detected
    ToolUse(ToolUseBlock),
    /// Incremental thinking delta (extended thinking)
    ThinkingDelta(String),
    /// A complete content block for conversation replay, in provider order.
    /// Providers emitting this event must emit every block, including text and
    /// tools. TextDelta/ToolUse remain available for existing streaming consumers.
    ContentBlock(crate::types::ContentBlock),
    /// Streaming stopped
    Stop {
        /// Why the model stopped
        stop_reason: StopReason,
        /// Token usage for this response (if available)
        usage: Option<TokenUsage>,
    },
}

/// Error types for model providers
#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    /// Authentication or authorization failed (expired tokens, invalid credentials, etc.)
    #[error("Authentication failed: {0}")]
    Authentication(String),

    /// Rate limiting or throttling
    #[error("Rate limited: {0}")]
    RateLimited(String),

    /// Network or connectivity issues
    #[error("Network error: {0}")]
    Network(String),

    /// Model-specific errors (content filtered, context too long, etc.)
    #[error("Model error: {0}")]
    Model(String),

    /// Service unavailable or temporary issues
    #[error("Service unavailable: {0}")]
    ServiceUnavailable(String),

    /// Invalid configuration (bad model ID, missing parameters, etc.)
    #[error("Invalid configuration: {0}")]
    Configuration(String),

    /// Other provider-specific errors that don't fit above categories
    #[error("{0}")]
    Other(String),

    /// Communication error (legacy, kept for compatibility)
    #[error("Communication error: {0}")]
    Communication(#[from] Box<dyn Error + Send + Sync>),
}

/// Trait for model providers
///
/// This trait abstracts over different LLM providers (Bedrock, Anthropic, etc.)
/// allowing the Agent to work with any provider implementation.
///
/// A provider combines model metadata (name, token limits) with API interaction
/// (generate, streaming). Use the builder to create agents:
///
/// ```ignore
/// let agent = Agent::builder()
///     .bedrock(ClaudeSonnet5_6)
///     .build()
///     .await?;
/// ```
#[async_trait::async_trait]
pub trait ModelProvider: Send + Sync {
    /// Get the model name for display (e.g., "Claude Sonnet 5.6")
    fn name(&self) -> &str;

    /// Maximum input context tokens for this model
    fn max_context_tokens(&self) -> usize;

    /// Maximum output tokens this model can generate
    fn max_output_tokens(&self) -> usize;

    /// Estimate token count for text
    ///
    /// Providers should implement this to match their model's tokenization.
    /// Default implementation uses ~4 characters per token heuristic.
    fn estimate_token_count(&self, text: &str) -> usize {
        text.len().div_ceil(4)
    }

    /// Estimate token count for a conversation
    fn estimate_message_tokens(&self, messages: &[Message]) -> usize {
        let mut total = 0;
        for message in messages {
            total += 4; // Role overhead
            for block in &message.content {
                total += self.estimate_token_count(&format!("{:?}", block));
            }
        }
        total
    }

    /// Whether the model rejects thinking blocks once earlier history changes
    ///
    /// Claude 5.5 and later, and Fable and Mythos 5.1 and later, sign each thinking block
    /// against everything before it. When a conversation manager drops older
    /// messages, the agent removes thinking from the ones it keeps for these
    /// models, because replaying it can fail the request.
    fn binds_thinking_to_history(&self) -> bool {
        false
    }

    /// Send a request to the model and get a response
    ///
    /// # Arguments
    /// * `messages` - The conversation history
    /// * `tools` - Available tools for the model to use
    /// * `system_prompt` - Optional system prompt
    async fn generate(
        &self,
        messages: Vec<Message>,
        tools: Vec<ToolDefinition>,
        system_prompt: Option<String>,
    ) -> Result<ModelResponse, ProviderError>;

    /// Send a request and stream the response token-by-token (optional)
    ///
    /// # Arguments
    /// * `messages` - The conversation history
    /// * `tools` - Available tools for the model to use
    /// * `system_prompt` - Optional system prompt
    async fn generate_stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<ToolDefinition>,
        system_prompt: Option<String>,
    ) -> Result<BoxStream<'static, Result<StreamEvent, ProviderError>>, ProviderError> {
        // Default implementation: call generate and return complete response
        let response = self.generate(messages, tools, system_prompt).await?;

        // Display deltas are separate from the complete, ordered replay content.
        let mut events = Vec::new();
        for block in response.message.content {
            match &block {
                crate::types::ContentBlock::Text(text) => {
                    events.push(Ok(StreamEvent::TextDelta(text.clone())));
                }
                crate::types::ContentBlock::ToolUse(tool_use) => {
                    events.push(Ok(StreamEvent::ToolUse(tool_use.clone())));
                }
                _ => {}
            }
            events.push(Ok(StreamEvent::ContentBlock(block)));
        }
        events.push(Ok(StreamEvent::Stop {
            stop_reason: response.stop_reason,
            usage: response.usage,
        }));

        Ok(Box::pin(futures::stream::iter(events)))
    }
}

/// Output limit used when the caller sets none.
///
/// Thinking counts towards this limit, so it leaves room for both reasoning and
/// an answer. It stops short of the largest model limits because Bedrock reserves
/// the whole value from the account's token quota when a request starts, and the
/// Anthropic client gives up on a request after ten minutes.
#[cfg(any(feature = "anthropic", feature = "bedrock"))]
const DEFAULT_MAX_TOKENS: usize = 32_000;

/// The default output limit for a model, never above the model's own limit.
#[cfg(any(feature = "anthropic", feature = "bedrock"))]
pub(crate) fn default_max_tokens(max_output_tokens: usize) -> i32 {
    max_output_tokens.min(DEFAULT_MAX_TOKENS) as i32
}

/// Claude models that check replayed thinking against the preceding history.
/// Accepts an Anthropic model ID or a Bedrock base model ID.
/// See <https://platform.claude.com/docs/en/build-with-claude/preserved-thinking/prefix-checks>.
#[cfg(any(feature = "anthropic", feature = "bedrock"))]
pub(crate) fn claude_binds_thinking(model_id: &str) -> bool {
    matches!(
        model_id.strip_prefix("anthropic.").unwrap_or(model_id),
        "claude-fable-5-2"
            | "claude-fable-5-1"
            | "claude-mythos-5-2"
            | "claude-mythos-5-1"
            | "claude-opus-5-6"
            | "claude-opus-5-5"
            | "claude-sonnet-5-6"
            | "claude-sonnet-5-5"
            | "claude-haiku-5-5"
    )
}

// Implement ModelProvider for Arc<dyn ModelProvider> to support dynamic dispatch
#[async_trait::async_trait]
impl ModelProvider for std::sync::Arc<dyn ModelProvider> {
    fn name(&self) -> &str {
        (**self).name()
    }

    fn max_context_tokens(&self) -> usize {
        (**self).max_context_tokens()
    }

    fn max_output_tokens(&self) -> usize {
        (**self).max_output_tokens()
    }

    fn binds_thinking_to_history(&self) -> bool {
        (**self).binds_thinking_to_history()
    }

    fn estimate_token_count(&self, text: &str) -> usize {
        (**self).estimate_token_count(text)
    }

    fn estimate_message_tokens(&self, messages: &[Message]) -> usize {
        (**self).estimate_message_tokens(messages)
    }

    async fn generate(
        &self,
        messages: Vec<Message>,
        tools: Vec<ToolDefinition>,
        system_prompt: Option<String>,
    ) -> Result<ModelResponse, ProviderError> {
        (**self).generate(messages, tools, system_prompt).await
    }

    async fn generate_stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<ToolDefinition>,
        system_prompt: Option<String>,
    ) -> Result<BoxStream<'static, Result<StreamEvent, ProviderError>>, ProviderError> {
        (**self)
            .generate_stream(messages, tools, system_prompt)
            .await
    }
}

#[cfg(all(test, any(feature = "anthropic", feature = "bedrock")))]
mod tests {
    use super::default_max_tokens;

    #[test]
    fn default_output_limit_never_exceeds_the_model_limit() {
        assert_eq!(default_max_tokens(128_000), 32_000);
        assert_eq!(default_max_tokens(32_000), 32_000);
        assert_eq!(default_max_tokens(8_192), 8_192);
        assert_eq!(default_max_tokens(1_024), 1_024);
    }
}
