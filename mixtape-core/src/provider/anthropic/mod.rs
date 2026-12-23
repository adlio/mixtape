//! Anthropic direct API provider implementation

mod conversion;
mod streaming;

use super::retry::{retry_with_backoff, RetryCallback, RetryConfig, RetryInfo};
use super::{ModelProvider, ProviderError, StreamEvent};
use crate::events::TokenUsage;
use crate::model::{AnthropicModel, ModelResponse};
use crate::types::{Message, StopReason, ThinkingConfig, ToolDefinition};
use conversion::{
    from_anthropic_message, from_anthropic_stop_reason, to_anthropic_message, to_anthropic_tool,
};
use futures::stream::BoxStream;
use futures::StreamExt;
use mixtape_anthropic_sdk::{
    Anthropic, AnthropicError, BetaFeature, MessageCreateParams, MessageStreamEvent,
    Tool as AnthropicTool,
};
use std::sync::Arc;
use std::time::Duration;
use streaming::StreamAssembler;

// ===== Error Classification =====

fn classify_anthropic_error(err: &AnthropicError) -> ProviderError {
    match err {
        AnthropicError::Authentication(msg) => ProviderError::Authentication(msg.clone()),
        AnthropicError::RateLimited(msg) => ProviderError::RateLimited(msg.clone()),
        AnthropicError::ServiceUnavailable(msg) => ProviderError::ServiceUnavailable(msg.clone()),
        AnthropicError::InvalidRequest(msg) => ProviderError::Configuration(msg.clone()),
        AnthropicError::InvalidResponse(msg) => {
            ProviderError::Other(format!("Invalid response: {}", msg))
        }
        AnthropicError::Model(msg) => ProviderError::Model(msg.clone()),
        AnthropicError::Network(msg) => ProviderError::Network(msg.clone()),
        AnthropicError::Configuration(msg) => ProviderError::Configuration(msg.clone()),
        AnthropicError::Json(e) => ProviderError::Other(format!("JSON error: {}", e)),
        AnthropicError::Stream(msg) => ProviderError::Other(format!("Stream error: {}", msg)),
        AnthropicError::Other(msg) => ProviderError::Other(msg.clone()),
    }
}

// ===== AnthropicProvider =====

/// Anthropic direct API model provider
///
/// The provider handles all API interaction with Anthropic's Messages API.
/// Create one by passing a model that implements `AnthropicModel`:
///
/// ```ignore
/// use mixtape_core::{AnthropicProvider, ClaudeSonnet5_6};
///
/// let provider = AnthropicProvider::from_env(ClaudeSonnet5_6)?;
/// ```
pub struct AnthropicProvider {
    client: Anthropic,
    model_id: String,
    model_name: String,
    max_context_tokens: usize,
    max_output_tokens: usize,
    max_tokens: i32,
    temperature: Option<f32>,
    top_p: Option<f32>,
    top_k: Option<u32>,
    thinking_config: Option<ThinkingConfig>,
    effort: Option<String>,
    betas: Option<Vec<BetaFeature>>,
    retry_config: RetryConfig,
    on_retry: Option<RetryCallback>,
}

impl Clone for AnthropicProvider {
    fn clone(&self) -> Self {
        Self {
            client: self.client.clone(),
            model_id: self.model_id.clone(),
            model_name: self.model_name.clone(),
            max_context_tokens: self.max_context_tokens,
            max_output_tokens: self.max_output_tokens,
            max_tokens: self.max_tokens,
            temperature: self.temperature,
            top_p: self.top_p,
            top_k: self.top_k,
            thinking_config: self.thinking_config,
            effort: self.effort.clone(),
            betas: self.betas.clone(),
            retry_config: self.retry_config.clone(),
            on_retry: self.on_retry.clone(),
        }
    }
}

impl AnthropicProvider {
    /// Create a new Anthropic provider using API key from environment
    ///
    /// Uses `ANTHROPIC_API_KEY` environment variable.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use mixtape_core::{AnthropicProvider, ClaudeSonnet5_6};
    ///
    /// let provider = AnthropicProvider::from_env(ClaudeSonnet5_6)?;
    /// ```
    pub fn from_env(model: impl AnthropicModel) -> Result<Self, ProviderError> {
        let client = Anthropic::from_env().map_err(|e| classify_anthropic_error(&e))?;
        Ok(Self::with_client(client, model))
    }

    /// Create a new Anthropic provider with an explicit API key
    ///
    /// # Example
    ///
    /// ```ignore
    /// use mixtape_core::{AnthropicProvider, ClaudeSonnet5_6};
    ///
    /// let provider = AnthropicProvider::new("sk-ant-...", ClaudeSonnet5_6)?;
    /// ```
    pub fn new(
        api_key: impl Into<String>,
        model: impl AnthropicModel,
    ) -> Result<Self, ProviderError> {
        let client = Anthropic::new(api_key).map_err(|e| classify_anthropic_error(&e))?;
        Ok(Self::with_client(client, model))
    }

    /// Create a provider with an existing client
    fn with_client(client: Anthropic, model: impl AnthropicModel) -> Self {
        Self {
            client,
            model_id: model.anthropic_id().to_string(),
            model_name: model.name().to_owned(),
            max_context_tokens: model.max_context_tokens(),
            max_output_tokens: model.max_output_tokens(),
            max_tokens: super::default_max_tokens(model.max_output_tokens()),
            temperature: None,
            top_p: None,
            top_k: None,
            thinking_config: None,
            effort: None,
            betas: None,
            retry_config: RetryConfig::default(),
            on_retry: None,
        }
    }

    /// Set the maximum number of tokens to generate per request
    ///
    /// Thinking counts towards this limit. The default is 32,000, or the model's
    /// own output limit if that is lower.
    pub fn with_max_tokens(mut self, max_tokens: i32) -> Self {
        self.max_tokens = max_tokens;
        self
    }

    /// Set the temperature (0.0 to 1.0)
    pub fn with_temperature(mut self, temperature: f32) -> Self {
        self.temperature = Some(temperature);
        self
    }

    /// Set top_p (0.0 to 1.0)
    pub fn with_top_p(mut self, top_p: f32) -> Self {
        self.top_p = Some(top_p);
        self
    }

    /// Set top_k (only sample from the top K options)
    pub fn with_top_k(mut self, top_k: u32) -> Self {
        self.top_k = Some(top_k);
        self
    }

    /// Enable extended thinking with specified token budget
    ///
    /// Extended thinking allows the model to reason through complex problems
    /// before providing a response. The budget_tokens parameter controls
    /// how many tokens the model can use for thinking (must be >= 1024).
    ///
    /// Models from Claude 4.7 onwards reject a token budget; use
    /// `with_adaptive_thinking` and `with_thinking_effort` for those.
    ///
    /// # Example
    /// ```ignore
    /// let provider = AnthropicProvider::from_env(ClaudeHaiku4_5)?
    ///     .with_thinking(4096);
    /// ```
    pub fn with_thinking(mut self, budget_tokens: u32) -> Self {
        self.thinking_config = Some(ThinkingConfig::Enabled { budget_tokens });
        self
    }

    /// Let the model decide when and how much to think
    ///
    /// Supported from Claude 4.6 onwards. Claude 5 models already do this when no
    /// thinking setting is sent; Claude 4.6 to 4.8 think only when asked to.
    pub fn with_adaptive_thinking(mut self) -> Self {
        self.thinking_config = Some(ThinkingConfig::Adaptive);
        self
    }

    /// Explicitly disable thinking
    ///
    /// Models whose thinking is always on, such as Opus 5.6, Sonnet 5.6 and the
    /// Fable models, reject this. Use a lower effort for those.
    pub fn with_disabled_thinking(mut self) -> Self {
        self.thinking_config = Some(ThinkingConfig::Disabled);
        self
    }

    /// Set Claude's output effort: `low`, `medium`, `high`, `xhigh` or `max`
    ///
    /// Supported levels depend on the model, and the API rejects others. See
    /// <https://platform.claude.com/docs/en/build-with-claude/effort>.
    ///
    /// # Example
    /// ```ignore
    /// let provider = AnthropicProvider::from_env(ClaudeOpus5_6)?
    ///     .with_thinking_effort("high");
    /// ```
    pub fn with_thinking_effort(mut self, effort: impl Into<String>) -> Self {
        self.effort = Some(effort.into());
        self
    }

    /// Enable 1M token context window for Claude Sonnet 4/4.5 (beta)
    ///
    /// Claude 4.6 and later (except Haiku 4.5) already have a 1M window without this.
    ///
    /// Expands the context window from 200K to 1 million tokens.
    ///
    /// # Supported models
    ///
    /// - `ClaudeSonnet4` (`claude-sonnet-4-20250514`)
    /// - `ClaudeSonnet4_5` (`claude-sonnet-4-5-20250929`)
    ///
    /// # Pricing
    ///
    /// When prompts exceed 200K tokens:
    /// - Input tokens: ~2x standard pricing
    /// - Output tokens: ~1.5x standard pricing
    ///
    /// Prompts under 200K tokens are billed at standard rates.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let provider = AnthropicProvider::from_env(ClaudeSonnet4_5)?
    ///     .with_1m_context();
    /// ```
    pub fn with_1m_context(mut self) -> Self {
        let betas = self.betas.get_or_insert_with(Vec::new);
        if !betas.contains(&BetaFeature::Context1M) {
            betas.push(BetaFeature::Context1M);
        }
        self.max_context_tokens = 1_000_000;
        self
    }

    /// Configure retry behavior for transient errors (throttling, rate limits)
    ///
    /// Default: 8 attempts with exponential backoff starting at 500ms, capped at 30s
    pub fn with_retry_config(mut self, config: RetryConfig) -> Self {
        self.retry_config = config;
        self
    }

    /// Set the maximum number of retry attempts for transient errors
    ///
    /// Default: 8
    pub fn with_max_retries(mut self, attempts: usize) -> Self {
        self.retry_config.max_attempts = attempts;
        self
    }

    /// Set the maximum delay between retries
    ///
    /// Default: 30 seconds
    pub fn with_max_retry_delay(mut self, delay: Duration) -> Self {
        self.retry_config.max_delay_ms = delay.as_millis() as u64;
        self
    }

    /// Set the base delay for exponential backoff
    ///
    /// Default: 500ms
    pub fn with_base_retry_delay(mut self, delay: Duration) -> Self {
        self.retry_config.base_delay_ms = delay.as_millis() as u64;
        self
    }

    /// Set a callback to be notified when retries occur
    ///
    /// # Example
    /// ```ignore
    /// let provider = AnthropicProvider::from_env(ClaudeSonnet5_6)?
    ///     .with_retry_callback(|info| {
    ///         eprintln!("⚠ Retry {}/{} in {:?}: {}",
    ///             info.attempt, info.max_attempts, info.delay, info.error);
    ///     });
    /// ```
    pub fn with_retry_callback<F>(mut self, callback: F) -> Self
    where
        F: Fn(RetryInfo) + Send + Sync + 'static,
    {
        self.on_retry = Some(Arc::new(callback));
        self
    }

    fn build_params(
        &self,
        messages: Vec<mixtape_anthropic_sdk::MessageParam>,
        tools: Vec<AnthropicTool>,
        system_prompt: Option<String>,
    ) -> MessageCreateParams {
        let mut builder =
            MessageCreateParams::builder(&self.model_id, self.max_tokens as u32).messages(messages);

        if let Some(system) = system_prompt {
            builder = builder.system(system);
        }
        if let Some(temp) = self.temperature {
            builder = builder.temperature(temp);
        }
        if let Some(top_p) = self.top_p {
            builder = builder.top_p(top_p);
        }
        if let Some(top_k) = self.top_k {
            builder = builder.top_k(top_k);
        }
        if !tools.is_empty() {
            builder = builder.tools(tools);
        }
        if let Some(config) = self.thinking_config {
            let sdk_config = match config {
                ThinkingConfig::Enabled { budget_tokens } => {
                    mixtape_anthropic_sdk::ThinkingConfig::enabled(budget_tokens)
                }
                ThinkingConfig::Adaptive => mixtape_anthropic_sdk::ThinkingConfig::adaptive(),
                ThinkingConfig::Disabled => mixtape_anthropic_sdk::ThinkingConfig::disabled(),
            };
            builder = builder.thinking_config(sdk_config);
        }
        if let Some(effort) = &self.effort {
            builder = builder.effort(effort);
        }
        if let Some(betas) = &self.betas {
            builder = builder.betas(betas.clone());
        }

        builder.build()
    }
}

#[async_trait::async_trait]
impl ModelProvider for AnthropicProvider {
    fn name(&self) -> &str {
        &self.model_name
    }

    fn binds_thinking_to_history(&self) -> bool {
        super::claude_binds_thinking(&self.model_id)
    }

    fn max_context_tokens(&self) -> usize {
        self.max_context_tokens
    }

    fn max_output_tokens(&self) -> usize {
        self.max_output_tokens
    }

    async fn generate(
        &self,
        messages: Vec<Message>,
        tools: Vec<ToolDefinition>,
        system_prompt: Option<String>,
    ) -> Result<ModelResponse, ProviderError> {
        // Convert mixtape types to Anthropic types
        let anthropic_messages: Vec<mixtape_anthropic_sdk::MessageParam> = messages
            .iter()
            .map(to_anthropic_message)
            .collect::<Result<Vec<_>, _>>()?;

        let anthropic_tools: Vec<AnthropicTool> = tools
            .iter()
            .map(to_anthropic_tool)
            .collect::<Result<Vec<_>, _>>()?;

        let params = self.build_params(anthropic_messages, anthropic_tools, system_prompt);

        let response = retry_with_backoff(
            || async {
                self.client
                    .messages()
                    .create(params.clone())
                    .await
                    .map_err(|e| classify_anthropic_error(&e))
            },
            &self.retry_config,
            &self.on_retry,
        )
        .await?;

        // Convert Anthropic types back to mixtape types
        let message = from_anthropic_message(&response);
        let stop_reason = response
            .stop_reason
            .as_ref()
            .map(from_anthropic_stop_reason)
            .unwrap_or(StopReason::Unknown);

        // Extract token usage
        let usage = Some(TokenUsage {
            input_tokens: response.usage.input_tokens as usize,
            output_tokens: response.usage.output_tokens as usize,
        });

        Ok(ModelResponse {
            message,
            stop_reason,
            usage,
        })
    }

    async fn generate_stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<ToolDefinition>,
        system_prompt: Option<String>,
    ) -> Result<BoxStream<'static, Result<StreamEvent, ProviderError>>, ProviderError> {
        // Convert mixtape types to Anthropic types
        let anthropic_messages: Vec<mixtape_anthropic_sdk::MessageParam> = messages
            .iter()
            .map(to_anthropic_message)
            .collect::<Result<Vec<_>, _>>()?;

        let anthropic_tools: Vec<AnthropicTool> = tools
            .iter()
            .map(to_anthropic_tool)
            .collect::<Result<Vec<_>, _>>()?;

        let params = self.build_params(anthropic_messages, anthropic_tools, system_prompt);

        let stream = retry_with_backoff(
            || async {
                self.client
                    .messages()
                    .stream(params.clone())
                    .await
                    .map_err(|e| classify_anthropic_error(&e))
            },
            &self.retry_config,
            &self.on_retry,
        )
        .await?;

        // Convert the SDK stream into our StreamEvent stream
        let event_stream = async_stream::stream! {
            let mut stream = stream;
            let mut assembler = StreamAssembler::default();

            while let Some(event_result) = stream.next().await {
                match event_result {
                    // The stop reason was already sent via MessageDelta.
                    Ok(MessageStreamEvent::MessageStop) => break,
                    Ok(event) => {
                        for event in assembler.push(event) {
                            yield Ok(event);
                        }
                    }
                    Err(e) => {
                        yield Err(classify_anthropic_error(&e));
                        break;
                    }
                }
            }
        };

        Ok(Box::pin(event_stream))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Model;

    /// Test model for unit tests
    struct TestModel {
        name: &'static str,
        anthropic_id: &'static str,
    }

    impl Model for TestModel {
        fn name(&self) -> &'static str {
            self.name
        }
        fn max_context_tokens(&self) -> usize {
            200_000
        }
        fn max_output_tokens(&self) -> usize {
            64_000
        }
        fn estimate_token_count(&self, text: &str) -> usize {
            text.len().div_ceil(4)
        }
    }

    impl AnthropicModel for TestModel {
        fn anthropic_id(&self) -> &'static str {
            self.anthropic_id
        }
    }

    #[test]
    fn test_builder_max_tokens() {
        // Skip if no API key available
        if std::env::var("ANTHROPIC_API_KEY").is_err() {
            return;
        }

        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };
        let provider = AnthropicProvider::from_env(test_model)
            .unwrap()
            .with_max_tokens(2048);

        assert_eq!(provider.max_tokens, 2048);
    }

    #[test]
    fn test_builder_temperature() {
        if std::env::var("ANTHROPIC_API_KEY").is_err() {
            return;
        }

        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };
        let provider = AnthropicProvider::from_env(test_model)
            .unwrap()
            .with_temperature(0.7);

        assert_eq!(provider.temperature, Some(0.7));
    }

    #[test]
    fn test_builder_chaining() {
        if std::env::var("ANTHROPIC_API_KEY").is_err() {
            return;
        }

        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };
        let provider = AnthropicProvider::from_env(test_model)
            .unwrap()
            .with_max_tokens(1000)
            .with_temperature(0.5)
            .with_top_p(0.8)
            .with_top_k(50);

        assert_eq!(provider.model_id, "claude-test-model");
        assert_eq!(provider.model_name, "Test Model");
        assert_eq!(provider.max_tokens, 1000);
        assert_eq!(provider.temperature, Some(0.5));
        assert_eq!(provider.top_p, Some(0.8));
        assert_eq!(provider.top_k, Some(50));
    }

    #[test]
    fn test_provider_with_retry_config() {
        if std::env::var("ANTHROPIC_API_KEY").is_err() {
            return;
        }

        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };
        let config = RetryConfig {
            max_attempts: 5,
            base_delay_ms: 100,
            max_delay_ms: 5000,
        };

        let provider = AnthropicProvider::from_env(test_model)
            .unwrap()
            .with_retry_config(config);

        assert_eq!(provider.retry_config.max_attempts, 5);
        assert_eq!(provider.retry_config.base_delay_ms, 100);
        assert_eq!(provider.retry_config.max_delay_ms, 5000);
    }

    #[test]
    fn test_from_env_missing_key() {
        // Temporarily remove the API key
        let original = std::env::var("ANTHROPIC_API_KEY").ok();
        std::env::remove_var("ANTHROPIC_API_KEY");

        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };
        let result = AnthropicProvider::from_env(test_model);
        assert!(result.is_err());

        // Restore if it was set
        if let Some(key) = original {
            std::env::set_var("ANTHROPIC_API_KEY", key);
        }
    }

    // ===== Tests that don't require API keys =====

    #[test]
    fn test_new_with_explicit_key() {
        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };
        // Creating with an invalid key should succeed (connection fails later)
        let provider = AnthropicProvider::new("sk-ant-invalid-key", test_model).unwrap();
        assert_eq!(provider.model_id, "claude-test-model");
        assert_eq!(provider.model_name, "Test Model");
    }

    #[test]
    fn test_builder_with_thinking() {
        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };
        let provider = AnthropicProvider::new("sk-ant-test", test_model)
            .unwrap()
            .with_thinking(4096);

        assert!(provider.thinking_config.is_some());
        match provider.thinking_config {
            Some(ThinkingConfig::Enabled { budget_tokens }) => {
                assert_eq!(budget_tokens, 4096);
            }
            _ => panic!("Expected Enabled thinking config"),
        }
    }

    #[test]
    fn test_builder_max_retries() {
        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };
        let provider = AnthropicProvider::new("sk-ant-test", test_model)
            .unwrap()
            .with_max_retries(3);

        assert_eq!(provider.retry_config.max_attempts, 3);
    }

    #[test]
    fn test_builder_max_retry_delay() {
        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };
        let provider = AnthropicProvider::new("sk-ant-test", test_model)
            .unwrap()
            .with_max_retry_delay(Duration::from_secs(60));

        assert_eq!(provider.retry_config.max_delay_ms, 60000);
    }

    #[test]
    fn test_builder_base_retry_delay() {
        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };
        let provider = AnthropicProvider::new("sk-ant-test", test_model)
            .unwrap()
            .with_base_retry_delay(Duration::from_millis(250));

        assert_eq!(provider.retry_config.base_delay_ms, 250);
    }

    #[test]
    fn test_builder_retry_callback() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };

        let callback_set = Arc::new(AtomicBool::new(false));
        let callback_clone = callback_set.clone();

        let provider = AnthropicProvider::new("sk-ant-test", test_model)
            .unwrap()
            .with_retry_callback(move |_| {
                callback_clone.store(true, Ordering::SeqCst);
            });

        // Just verify the callback was set
        assert!(provider.on_retry.is_some());
    }

    #[test]
    fn test_provider_clone() {
        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };
        let provider = AnthropicProvider::new("sk-ant-test", test_model)
            .unwrap()
            .with_max_tokens(1024)
            .with_temperature(0.5)
            .with_top_p(0.9)
            .with_top_k(40)
            .with_thinking(2048);

        let cloned = provider.clone();

        assert_eq!(cloned.model_id, provider.model_id);
        assert_eq!(cloned.model_name, provider.model_name);
        assert_eq!(cloned.max_tokens, provider.max_tokens);
        assert_eq!(cloned.temperature, provider.temperature);
        assert_eq!(cloned.top_p, provider.top_p);
        assert_eq!(cloned.top_k, provider.top_k);
        assert_eq!(cloned.thinking_config, provider.thinking_config);
    }

    #[test]
    fn test_provider_default_values() {
        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };
        let provider = AnthropicProvider::new("sk-ant-test", test_model).unwrap();

        // Default max tokens
        assert_eq!(provider.max_tokens, 32_000);
        // No temperature by default
        assert!(provider.temperature.is_none());
        // No top_p by default
        assert!(provider.top_p.is_none());
        // No top_k by default
        assert!(provider.top_k.is_none());
        // No thinking by default
        assert!(provider.thinking_config.is_none());
    }

    #[test]
    fn test_model_provider_trait_methods() {
        let test_model = TestModel {
            name: "Test Model",
            anthropic_id: "claude-test-model",
        };
        let provider = AnthropicProvider::new("sk-ant-test", test_model).unwrap();

        // Test ModelProvider trait methods
        assert_eq!(provider.name(), "Test Model");
        assert_eq!(provider.max_context_tokens(), 200_000);
        assert_eq!(provider.max_output_tokens(), 64_000);
    }

    // ===== Error Classification Tests =====

    #[test]
    fn test_classify_anthropic_error_authentication() {
        let err = mixtape_anthropic_sdk::AnthropicError::Authentication("Invalid API key".into());
        let provider_err = classify_anthropic_error(&err);
        assert!(matches!(provider_err, ProviderError::Authentication(_)));
    }

    #[test]
    fn test_classify_anthropic_error_rate_limited() {
        let err = mixtape_anthropic_sdk::AnthropicError::RateLimited("Too many requests".into());
        let provider_err = classify_anthropic_error(&err);
        assert!(matches!(provider_err, ProviderError::RateLimited(_)));
    }

    #[test]
    fn test_classify_anthropic_error_service_unavailable() {
        let err = mixtape_anthropic_sdk::AnthropicError::ServiceUnavailable("Service down".into());
        let provider_err = classify_anthropic_error(&err);
        assert!(matches!(provider_err, ProviderError::ServiceUnavailable(_)));
    }

    #[test]
    fn test_classify_anthropic_error_invalid_request() {
        let err = mixtape_anthropic_sdk::AnthropicError::InvalidRequest("Bad input".into());
        let provider_err = classify_anthropic_error(&err);
        assert!(matches!(provider_err, ProviderError::Configuration(_)));
    }

    #[test]
    fn test_classify_anthropic_error_model() {
        let err = mixtape_anthropic_sdk::AnthropicError::Model("Model not found".into());
        let provider_err = classify_anthropic_error(&err);
        assert!(matches!(provider_err, ProviderError::Model(_)));
    }

    #[test]
    fn test_classify_anthropic_error_network() {
        let err = mixtape_anthropic_sdk::AnthropicError::Network("Connection refused".into());
        let provider_err = classify_anthropic_error(&err);
        assert!(matches!(provider_err, ProviderError::Network(_)));
    }

    #[test]
    fn test_classify_anthropic_error_configuration() {
        let err = mixtape_anthropic_sdk::AnthropicError::Configuration("Missing config".into());
        let provider_err = classify_anthropic_error(&err);
        assert!(matches!(provider_err, ProviderError::Configuration(_)));
    }

    #[test]
    fn test_classify_anthropic_error_json() {
        let json_err = serde_json::from_str::<serde_json::Value>("invalid").unwrap_err();
        let err = mixtape_anthropic_sdk::AnthropicError::Json(json_err);
        let provider_err = classify_anthropic_error(&err);
        assert!(matches!(provider_err, ProviderError::Other(_)));
        if let ProviderError::Other(msg) = provider_err {
            assert!(msg.contains("JSON"));
        }
    }

    #[test]
    fn test_classify_anthropic_error_stream() {
        let err = mixtape_anthropic_sdk::AnthropicError::Stream("Stream error".into());
        let provider_err = classify_anthropic_error(&err);
        assert!(matches!(provider_err, ProviderError::Other(_)));
    }

    #[test]
    fn test_classify_anthropic_error_other() {
        let err = mixtape_anthropic_sdk::AnthropicError::Other("Unknown error".into());
        let provider_err = classify_anthropic_error(&err);
        assert!(matches!(provider_err, ProviderError::Other(_)));
    }

    #[test]
    fn thinking_mode_and_effort_reach_the_request() {
        let provider = AnthropicProvider::new("fixture", crate::ClaudeOpus5_6).unwrap();
        assert!(provider.binds_thinking_to_history());
        let params = provider
            .clone()
            .with_adaptive_thinking()
            .with_thinking_effort("xhigh")
            .build_params(vec![], vec![], None);
        let json = serde_json::to_value(&params).unwrap();
        assert_eq!(json["model"], "claude-opus-5-6");
        assert_eq!(json["thinking"], serde_json::json!({"type": "adaptive"}));
        assert_eq!(json["output_config"]["effort"], "xhigh");

        let params = provider.build_params(vec![], vec![], None);
        let json = serde_json::to_value(&params).unwrap();
        assert!(json.get("thinking").is_none());
        assert!(json.get("output_config").is_none());

        let haiku = AnthropicProvider::new("fixture", crate::ClaudeHaiku4_5).unwrap();
        assert!(!haiku.binds_thinking_to_history());
    }
}
