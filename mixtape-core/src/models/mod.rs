//! Pre-configured model definitions
//!
//! This module contains model structs for various LLM providers.
//! Each model implements the `Model` trait and provider-specific traits
//! like `BedrockModel` or `AnthropicModel`.
//!
//! Models are organized by vendor:
//! - `claude` - Anthropic Claude models
//! - `cohere` - Cohere models
//! - `deepseek` - DeepSeek models
//! - `glm` - Z.AI GLM models
//! - `google` - Google models
//! - `kimi` - Moonshot Kimi models
//! - `llama` - Meta Llama models
//! - `minimax` - MiniMax models
//! - `mistral` - Mistral AI models
//! - `nova` - Amazon Nova models
//! - `qwen` - Alibaba Qwen models

mod catalog;
pub use catalog::{
    bedrock_model_descriptor, BedrockConversationApi, BedrockEndpoint, BedrockModelDescriptor,
    BEDROCK_MODEL_CATALOG,
};

mod claude;
mod cohere;
mod deepseek;
mod glm;
mod google;
mod kimi;
mod llama;
mod minimax;
mod mistral;
mod nova;
mod qwen;

// Re-export all models at the module level
pub use claude::*;
pub use cohere::*;
pub use deepseek::*;
pub use glm::*;
pub use google::*;
pub use kimi::*;
pub use llama::*;
pub use minimax::*;
pub use mistral::*;
pub use nova::*;
pub use qwen::*;

/// Macro to generate model structs with trait implementations
///
/// This macro creates a model struct that implements:
/// - `Model` trait (always)
/// - `BedrockModel` trait (if `bedrock_id` is provided)
/// - `AnthropicModel` trait (if `anthropic_id` is provided)
///
/// Attributes before the name are applied to the struct. Mark a model
/// `#[deprecated]` once a provider that offered it has retired it, and keep the
/// struct so existing code still compiles.
///
/// Leave out `bedrock_id` for a model that no Bedrock provider here can call, so
/// that using it with one fails to compile.
///
/// Optional fields:
/// - `anthropic_id` - Anthropic API model ID (enables AnthropicModel trait)
/// - `default_inference_profile` - Default inference profile for Bedrock (e.g., Global)
macro_rules! define_model {
    // Anthropic API only
    (
        $(#[$meta:meta])*
        $name:ident {
            display_name: $display_name:expr,
            context_tokens: $context_tokens:expr,
            output_tokens: $output_tokens:expr,
            anthropic_id: $anthropic_id:expr
        }
    ) => {
        $crate::models::define_model!(@model [$(#[$meta])*] $name, $display_name, $context_tokens, $output_tokens);

        #[allow(deprecated)]
        impl $crate::model::AnthropicModel for $name {
            fn anthropic_id(&self) -> &'static str {
                $anthropic_id
            }
        }
    };

    (
        $(#[$meta:meta])*
        $name:ident {
            display_name: $display_name:expr,
            bedrock_id: $bedrock_id:expr,
            context_tokens: $context_tokens:expr,
            output_tokens: $output_tokens:expr
            $(, anthropic_id: $anthropic_id:expr)?
            $(, default_inference_profile: $profile:expr)?
        }
    ) => {
        $crate::models::define_model!(@model [$(#[$meta])*] $name, $display_name, $context_tokens, $output_tokens);

        #[allow(deprecated)]
        impl $crate::model::BedrockModel for $name {
            fn bedrock_id(&self) -> &'static str {
                $bedrock_id
            }

            $crate::models::define_model!(@inference_profile $($profile)?);
        }

        $(
            #[allow(deprecated)]
            impl $crate::model::AnthropicModel for $name {
                fn anthropic_id(&self) -> &'static str {
                    $anthropic_id
                }
            }
        )?
    };

    // Helper: the struct and its `Model` implementation
    (@model [$(#[$meta:meta])*] $name:ident, $display_name:expr, $context_tokens:expr, $output_tokens:expr) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, Default)]
        pub struct $name;

        #[allow(deprecated)]
        impl $crate::model::Model for $name {
            fn name(&self) -> &'static str {
                $display_name
            }

            fn max_context_tokens(&self) -> usize {
                $context_tokens
            }

            fn max_output_tokens(&self) -> usize {
                $output_tokens
            }

            fn estimate_token_count(&self, text: &str) -> usize {
                // Default heuristic: ~4 characters per token
                text.len().div_ceil(4)
            }
        }
    };

    // Helper: generate default_inference_profile method if profile is specified
    (@inference_profile $profile:expr) => {
        fn default_inference_profile(&self) -> $crate::model::InferenceProfile {
            $profile
        }
    };

    // Helper: no-op if no profile specified (uses trait default)
    (@inference_profile) => {};
}

// Make the macro available to submodules
pub(crate) use define_model;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AnthropicModel, BedrockModel, InferenceProfile, Model};

    #[test]
    fn test_claude_implements_both_traits() {
        let model = ClaudeSonnet5_6;

        // Model trait
        assert_eq!(model.name(), "Claude Sonnet 5.6");
        assert_eq!(model.max_context_tokens(), 1_000_000);
        assert_eq!(model.max_output_tokens(), 128_000);

        // BedrockModel trait
        assert!(model.bedrock_id().contains("claude-sonnet-5-6"));

        // AnthropicModel trait
        assert!(model.anthropic_id().contains("claude-sonnet-5-6"));
    }

    #[test]
    fn test_nova_only_implements_bedrock() {
        let model = NovaMicro;

        // Model trait
        assert_eq!(model.name(), "Nova Micro");

        // BedrockModel trait
        assert!(model.bedrock_id().contains("nova-micro"));

        // NovaMicro does NOT implement AnthropicModel - compile-time check
    }

    #[test]
    fn test_models_are_copy() {
        let model = ClaudeSonnet5_6;
        let copy = model;
        assert_eq!(model.name(), copy.name());
    }

    #[test]
    #[allow(deprecated)] // Retired models must keep working for existing callers.
    fn test_model_ids_are_valid() {
        // Verify model ID format (no spaces, valid characters)
        let models: Vec<&dyn BedrockModel> = vec![
            &ClaudeOpus5_6,
            &ClaudeSonnet5_6,
            &ClaudeHaiku5_5,
            &ClaudeFable5_2,
            &ClaudeFable5_1,
            &ClaudeFable5,
            &ClaudeMythos5_2,
            &ClaudeMythos5_1,
            &ClaudeOpus5_5,
            &ClaudeSonnet5_5,
            &ClaudeOpus5,
            &ClaudeSonnet5,
            &ClaudeOpus4_8,
            &ClaudeOpus4_7,
            &Claude3_7Sonnet,
            &ClaudeOpus4,
            &ClaudeSonnet4,
            &ClaudeSonnet4_5,
            &ClaudeSonnet4_6,
            &ClaudeHaiku4_5,
            &ClaudeOpus4_5,
            &ClaudeOpus4_1,
            &ClaudeOpus4_6,
            &NovaMicro,
            &NovaLite,
            &Nova2Lite,
            &NovaPro,
            &NovaPremier,
            &Nova2Sonic,
            &MistralLarge3,
            &MagistralSmall,
            &Ministral3B,
            &Ministral8B,
            &Ministral14B,
            &PixtralLarge,
            &VoxtralMini3B,
            &VoxtralSmall24B,
            &CohereCommandRPlus,
            &Qwen3_235B,
            &Qwen3Coder480B,
            &Qwen3_32B,
            &Qwen3Coder30B,
            &Qwen3Next80B,
            &Qwen3VL235B,
            &Qwen3CoderNext,
            &GLM4_7,
            &GLM4_7Flash,
            &Gemma3_27B,
            &Gemma3_12B,
            &Gemma3_4B,
            &DeepSeekR1,
            &DeepSeekV3_1,
            &DeepSeekV3_2,
            &KimiK2Thinking,
            &KimiK2_5,
            &MiniMaxM2_1,
            &Llama4Scout17B,
            &Llama4Maverick17B,
            &Llama3_3_70B,
            &Llama3_2_90B,
            &Llama3_2_11B,
            &Llama3_2_3B,
            &Llama3_2_1B,
            &Llama3_1_405B,
            &Llama3_1_70B,
            &Llama3_1_8B,
        ];

        for model in models {
            let id = model.bedrock_id();
            assert!(
                !id.contains(' '),
                "Model ID should not contain spaces: {}",
                id
            );
            assert!(
                id.contains('.'),
                "Model ID should contain provider prefix: {}",
                id
            );
        }
    }

    #[test]
    #[allow(deprecated)] // Retired models must keep working for existing callers.
    fn test_global_inference_profile_models() {
        // Models that require Global inference profile should return it
        let global_models: Vec<&dyn BedrockModel> = vec![
            &ClaudeOpus5_6,
            &ClaudeSonnet5_6,
            &ClaudeHaiku5_5,
            &ClaudeFable5_2,
            &ClaudeFable5_1,
            &ClaudeFable5,
            &ClaudeMythos5_2,
            &ClaudeMythos5_1,
            &ClaudeOpus5_5,
            &ClaudeSonnet5_5,
            &ClaudeOpus5,
            &ClaudeSonnet5,
            &ClaudeOpus4_8,
            &ClaudeOpus4_7,
            &ClaudeOpus4,
            &ClaudeOpus4_5,
            &ClaudeOpus4_6,
            &ClaudeSonnet4,
            &ClaudeSonnet4_5,
            &ClaudeSonnet4_6,
            &ClaudeHaiku4_5,
            &Nova2Lite,
            &Nova2Sonic,
        ];

        for model in global_models {
            assert_eq!(
                model.default_inference_profile(),
                InferenceProfile::Global,
                "{} should have Global inference profile",
                model.bedrock_id()
            );
        }
    }

    #[test]
    #[allow(deprecated)] // Retired models must keep working for existing callers.
    fn test_default_inference_profile_models() {
        // Models without an explicit profile should return None (the default)
        let default_models: Vec<&dyn BedrockModel> = vec![
            &Claude3_7Sonnet,
            &NovaMicro,
            &NovaLite,
            &NovaPro,
            &NovaPremier,
            &MistralLarge3,
            &Gemma3_27B,
            &DeepSeekR1,
            &KimiK2Thinking,
        ];

        for model in default_models {
            assert_eq!(
                model.default_inference_profile(),
                InferenceProfile::None,
                "{} should have None (default) inference profile",
                model.bedrock_id()
            );
        }
    }

    #[test]
    #[allow(deprecated)]
    fn opus_4_1_uses_the_only_profile_bedrock_offers() {
        assert_eq!(
            ClaudeOpus4_1.default_inference_profile(),
            InferenceProfile::US
        );
    }

    #[test]
    fn current_claude_ids_and_limits_match_the_provider_docs() {
        macro_rules! check {
            ($($model:ident => $id:literal),+ $(,)?) => {$(
                assert_eq!($model.anthropic_id(), $id);
                assert_eq!($model.bedrock_id(), concat!("anthropic.", $id));
                assert_eq!($model.max_context_tokens(), 1_000_000);
                assert_eq!($model.max_output_tokens(), 128_000);
                let entry = bedrock_model_descriptor($model.bedrock_id()).unwrap();
                assert_eq!(entry.context_window_label, "1M");
                assert_eq!(entry.max_output_label, Some("128K"));
            )+};
        }
        check!(
            ClaudeOpus5_6 => "claude-opus-5-6",
            ClaudeSonnet5_6 => "claude-sonnet-5-6",
            ClaudeHaiku5_5 => "claude-haiku-5-5",
            ClaudeFable5_2 => "claude-fable-5-2",
            ClaudeFable5_1 => "claude-fable-5-1",
            ClaudeFable5 => "claude-fable-5",
            ClaudeMythos5_2 => "claude-mythos-5-2",
            ClaudeMythos5_1 => "claude-mythos-5-1",
            ClaudeOpus5_5 => "claude-opus-5-5",
            ClaudeSonnet5_5 => "claude-sonnet-5-5",
            ClaudeOpus5 => "claude-opus-5",
            ClaudeSonnet5 => "claude-sonnet-5",
            ClaudeOpus4_8 => "claude-opus-4-8",
            ClaudeOpus4_7 => "claude-opus-4-7",
        );
        // Anthropic API only: Bedrock serves it through an API mixtape lacks.
        assert_eq!(ClaudeMythos5.anthropic_id(), "claude-mythos-5");
        assert_eq!(ClaudeMythos5.max_context_tokens(), 1_000_000);
        assert_eq!(ClaudeMythos5.max_output_tokens(), 128_000);
        assert_eq!(ClaudeOpus4_6.max_context_tokens(), 1_000_000);
        assert_eq!(ClaudeSonnet4_6.max_context_tokens(), 1_000_000);
    }
}
