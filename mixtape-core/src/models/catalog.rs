//! Bedrock model descriptors for configuration-driven applications.
//!
//! Reviewed against AWS model cards on 2026-12-23.
//! A catalog entry is not proof of account access or a tested multi-turn tool loop.
//! Card limit labels are retained verbatim, not converted into exact token counts.

use crate::model::RuntimeBedrockModel;
use crate::provider::ProviderError;
use serde::Serialize;

/// The API required for the intended multi-turn conversation behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BedrockConversationApi {
    Converse,
    /// Requires a separate Bedrock Chat Completions adapter. Do not silently
    /// select Converse and discard reasoning to work around its limitations.
    ChatCompletions,
}

/// The Bedrock endpoint that serves a model.
///
/// The endpoint is a property of the model, not a fallback: a model listed as
/// [`Mantle`](Self::Mantle) is not served by Bedrock Runtime at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BedrockEndpoint {
    /// `bedrock-runtime.{region}.amazonaws.com`
    Runtime,
    /// `bedrock-mantle.{region}.api.aws`, which authorizes requests with
    /// `bedrock-mantle:CreateInference` instead of `bedrock:InvokeModel`.
    Mantle,
}

/// Documented model identity and limits, separate from executable configuration.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct BedrockModelDescriptor {
    pub model_id: &'static str,
    pub display_name: &'static str,
    pub context_window_label: &'static str,
    pub max_output_label: Option<&'static str>,
    pub conversation_api: BedrockConversationApi,
    pub endpoint: BedrockEndpoint,
    pub requires_inference_profile: bool,
    pub model_card: &'static str,
}

impl BedrockModelDescriptor {
    /// Select explicit application token ceilings. They must be verified against
    /// the chosen endpoint before use; a missing card limit is not unlimited.
    /// Use `BedrockProvider::with_inference_profile` or an exact runtime target
    /// for models requiring a profile. No credentials or requests are used here.
    pub fn with_token_limits(
        &self,
        context_tokens: usize,
        output_tokens: usize,
    ) -> Result<RuntimeBedrockModel, ProviderError> {
        RuntimeBedrockModel::new(
            self.display_name,
            self.model_id,
            context_tokens,
            output_tokens,
        )
    }
}

macro_rules! descriptor {
    ($id:literal, $name:literal, $context:literal, $output:expr, $api:ident, $profile:literal, $card:literal) => {
        descriptor!($id, $name, $context, $output, $api, $profile, $card, Runtime)
    };
    ($id:literal, $name:literal, $context:literal, $output:expr, $api:ident, $profile:literal, $card:literal, $endpoint:ident) => {
        BedrockModelDescriptor {
            model_id: $id,
            display_name: $name,
            context_window_label: $context,
            max_output_label: $output,
            conversation_api: BedrockConversationApi::$api,
            endpoint: BedrockEndpoint::$endpoint,
            requires_inference_profile: $profile,
            model_card: concat!(
                "https://docs.aws.amazon.com/bedrock/latest/userguide/",
                $card,
                ".html"
            ),
        }
    };
}

/// Mapped model candidates. Historical typed models remain available;
/// routers and private aliases without a verified Bedrock identity are omitted.
/// Library metadata does not establish permission to send any particular data.
pub const BEDROCK_MODEL_CATALOG: &[BedrockModelDescriptor] = &[
    descriptor!(
        "anthropic.claude-opus-5-6",
        "Claude Opus 5.6",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-opus-5-6"
    ),
    descriptor!(
        "anthropic.claude-sonnet-5-6",
        "Claude Sonnet 5.6",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-sonnet-5-6"
    ),
    descriptor!(
        "anthropic.claude-opus-5-5",
        "Claude Opus 5.5",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-opus-5-5"
    ),
    descriptor!(
        "anthropic.claude-sonnet-5-5",
        "Claude Sonnet 5.5",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-sonnet-5-5"
    ),
    descriptor!(
        "anthropic.claude-haiku-5-5",
        "Claude Haiku 5.5",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-haiku-5-5"
    ),
    descriptor!(
        "anthropic.claude-opus-5",
        "Claude Opus 5.0",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-opus-5"
    ),
    descriptor!(
        "anthropic.claude-sonnet-5",
        "Claude Sonnet 5",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-sonnet-5"
    ),
    descriptor!(
        "anthropic.claude-opus-4-8",
        "Claude Opus 4.8",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-opus-4-8"
    ),
    descriptor!(
        "anthropic.claude-opus-4-7",
        "Claude Opus 4.7",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-opus-4-7"
    ),
    descriptor!(
        "anthropic.claude-opus-4-6-v1",
        "Claude Opus 4.6",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-opus-4-6"
    ),
    descriptor!(
        "anthropic.claude-sonnet-4-6",
        "Claude Sonnet 4.6",
        "1M",
        Some("64K"),
        Converse,
        true,
        "model-card-anthropic-claude-sonnet-4-6"
    ),
    descriptor!(
        "anthropic.claude-opus-4-5-20251101-v1:0",
        "Claude Opus 4.5",
        "200K",
        Some("64K"),
        Converse,
        true,
        "model-card-anthropic-claude-opus-4-5"
    ),
    descriptor!(
        "anthropic.claude-sonnet-4-5-20250929-v1:0",
        "Claude Sonnet 4.5",
        "200K",
        Some("64K"),
        Converse,
        true,
        "model-card-anthropic-claude-sonnet-4-5"
    ),
    descriptor!(
        "anthropic.claude-haiku-4-5-20251001-v1:0",
        "Claude Haiku 4.5",
        "200K",
        Some("64K"),
        Converse,
        true,
        "model-card-anthropic-claude-haiku-4-5"
    ),
    // Restricted access: callers must establish data/use-case eligibility.
    descriptor!(
        "anthropic.claude-fable-5",
        "Claude Fable 5",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-fable-5"
    ),
    descriptor!(
        "anthropic.claude-fable-5-1",
        "Claude Fable 5.1",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-fable-5-1"
    ),
    descriptor!(
        "anthropic.claude-fable-5-2",
        "Claude Fable 5.2",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-fable-5-2"
    ),
    // Organizations verified by Anthropic only. Claude Mythos 5 is missing
    // because Bedrock serves it only through the Messages API on Mantle.
    descriptor!(
        "anthropic.claude-mythos-5-1",
        "Claude Mythos 5.1",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-mythos-5-1"
    ),
    descriptor!(
        "anthropic.claude-mythos-5-2",
        "Claude Mythos 5.2",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-anthropic-claude-mythos-5-2"
    ),
    descriptor!(
        "openai.gpt-6.3-astra",
        "GPT-6.3 Astra",
        "1,050,000",
        Some("130,000"),
        Converse,
        true,
        "model-card-openai-gpt-6-3-astra"
    ),
    descriptor!(
        "openai.gpt-6.2-astra",
        "GPT-6.2 Astra",
        "1,050,000",
        Some("128,000"),
        Converse,
        true,
        "model-card-openai-gpt-6-2-astra"
    ),
    descriptor!(
        "openai.gpt-6.2-sol",
        "GPT-6.2 Sol",
        "1,050,000",
        Some("128,000"),
        Converse,
        true,
        "model-card-openai-gpt-6-2-sol"
    ),
    descriptor!(
        "openai.gpt-6.1-sol",
        "GPT-6.1 Sol",
        "1M",
        Some("131,072"),
        Converse,
        true,
        "model-card-openai-gpt-6-1-sol"
    ),
    descriptor!(
        "openai.gpt-6.1-terra",
        "GPT-6.1 Terra",
        "1,050,000",
        Some("128,000"),
        Converse,
        true,
        "model-card-openai-gpt-6-1-terra"
    ),
    descriptor!(
        "openai.gpt-6-sol",
        "GPT-6 Sol",
        "1,050,000",
        Some("128,000"),
        Converse,
        true,
        "model-card-openai-gpt-6-sol"
    ),
    descriptor!(
        "openai.gpt-6-luna",
        "GPT-6 Luna",
        "1,050,000",
        Some("128,000"),
        Converse,
        true,
        "model-card-openai-gpt-6-luna"
    ),
    descriptor!(
        "openai.gpt-6-astra",
        "GPT-6 Astra",
        "1,050,000",
        Some("128,000"),
        Converse,
        true,
        "model-card-openai-gpt-6-astra"
    ),
    descriptor!(
        "openai.gpt-5.6-sol",
        "GPT-5.6 Sol",
        "1M",
        None,
        Converse,
        true,
        "model-card-openai-gpt-56-sol"
    ),
    descriptor!(
        "openai.gpt-5.6-terra",
        "GPT-5.6 Terra",
        "1M",
        None,
        Converse,
        true,
        "model-card-openai-gpt-56-terra"
    ),
    descriptor!(
        "openai.gpt-5.6-luna",
        "GPT-5.6 Luna",
        "1M",
        None,
        Converse,
        true,
        "model-card-openai-gpt-56-luna"
    ),
    // OpenAI Daybreak: customers approved for these models only.
    descriptor!(
        "openai.gpt-6.2-cyber",
        "GPT-6.2 Cyber",
        "1,050,000",
        Some("128,000"),
        Converse,
        true,
        "model-card-openai-gpt-6-2-cyber"
    ),
    descriptor!(
        "openai.gpt-6-cyber",
        "GPT-6 Cyber",
        "1,050,000",
        Some("128,000"),
        Converse,
        true,
        "model-card-openai-gpt-6-cyber"
    ),
    descriptor!(
        "openai.gpt-5.6-cyber",
        "GPT-5.6 Cyber",
        "1,050,000",
        None,
        Converse,
        true,
        "model-card-openai-gpt-56-cyber"
    ),
    descriptor!(
        "openai.gpt-daybreak-blue-6-sol",
        "Daybreak Blue: GPT-6 Sol",
        "1,050,000",
        Some("128,000"),
        Converse,
        true,
        "model-card-openai-gpt-daybreak-blue-6-sol"
    ),
    descriptor!(
        "openai.gpt-daybreak-blue-6-luna",
        "Daybreak Blue: GPT-6 Luna",
        "1,050,000",
        Some("128,000"),
        Converse,
        true,
        "model-card-openai-gpt-daybreak-blue-6-luna"
    ),
    descriptor!(
        "openai.gpt-daybreak-blue-5.6-sol",
        "Daybreak Blue: GPT-5.6 Sol",
        "1,050,000",
        None,
        Converse,
        true,
        "model-card-openai-gpt-daybreak-blue-56-sol"
    ),
    descriptor!(
        "minimax.minimax-m2.5",
        "MiniMax M2.5",
        "196K",
        Some("8K"),
        Converse,
        false,
        "model-card-minimax-minimax-m2-5"
    ),
    descriptor!(
        "minimax.minimax-m2.1",
        "MiniMax M2.1",
        "196K",
        Some("8K"),
        Converse,
        false,
        "model-card-minimax-minimax-m2-1"
    ),
    // Limited to customers AWS has approved for these two models.
    descriptor!(
        "zai.glm-5.4",
        "GLM 5.4",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-zai-glm-5-4"
    ),
    descriptor!(
        "zai.glm-5.3",
        "GLM 5.3",
        "1M",
        Some("128K"),
        Converse,
        true,
        "model-card-zai-glm-5-3"
    ),
    descriptor!(
        "zai.glm-5",
        "GLM 5",
        "200K",
        Some("128K"),
        Converse,
        false,
        "model-card-zai-glm-5"
    ),
    descriptor!(
        "deepseek.v3.2",
        "DeepSeek V3.2",
        "164K",
        Some("8K"),
        Converse,
        false,
        "model-card-deepseek-deepseek-v3-2"
    ),
    descriptor!(
        "qwen.qwen3-coder-next",
        "Qwen3 Coder Next",
        "256K",
        Some("16K"),
        Converse,
        false,
        "model-card-qwen-qwen3-coder-next"
    ),
    descriptor!(
        "xai.grok-4.7",
        "Grok 4.7",
        "524,288",
        None,
        Converse,
        true,
        "model-card-xai-grok-4-7"
    ),
    descriptor!(
        "xai.grok-4.6",
        "Grok 4.6",
        "500K",
        None,
        Converse,
        true,
        "model-card-xai-grok-4-6"
    ),
    descriptor!(
        "moonshotai.kimi-k3.1",
        "Kimi K3.1 Pro - Highspeed",
        "1M",
        None,
        ChatCompletions,
        true,
        "model-card-moonshot-ai-kimi-k3-1-highspeed"
    ),
    descriptor!(
        "moonshotai.kimi-k3",
        "Kimi K3",
        "1M",
        None,
        ChatCompletions,
        true,
        "model-card-moonshot-ai-kimi-k3"
    ),
    descriptor!(
        "google.gemma-4-31b",
        "Gemma 4 31B",
        "256K",
        None,
        ChatCompletions,
        false,
        "model-card-google-gemma-4-31b",
        Mantle
    ),
    descriptor!(
        "google.gemma-4-26b-a4b",
        "Gemma 4 26B-A4B",
        "256K",
        None,
        ChatCompletions,
        false,
        "model-card-google-gemma-4-26b-a4b",
        Mantle
    ),
    descriptor!(
        "google.gemma-4-e2b",
        "Gemma 4 E2B",
        "128K",
        None,
        ChatCompletions,
        false,
        "model-card-google-gemma-4-e2b",
        Mantle
    ),
];

/// Find a descriptor by base model ID or geographic inference-profile ID.
/// Exact application-profile ARNs need an account-side mapping; never infer one.
pub fn bedrock_model_descriptor(model_id: &str) -> Option<&'static BedrockModelDescriptor> {
    let base = crate::model::strip_routing_prefix(model_id);
    BEDROCK_MODEL_CATALOG
        .iter()
        .find(|model| model.model_id == base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BedrockModel, InferenceProfile, Model};
    use std::collections::HashSet;

    #[test]
    fn catalog_ids_are_unique_and_constructible_without_implicit_routing() {
        assert_eq!(BEDROCK_MODEL_CATALOG.len(), 50);
        let mut seen = HashSet::new();
        for descriptor in BEDROCK_MODEL_CATALOG {
            assert!(seen.insert(descriptor.model_id));
            let configured = descriptor.with_token_limits(128_000, 4096).unwrap();
            assert_eq!(configured.bedrock_id(), descriptor.model_id);
            assert_eq!(configured.name(), descriptor.display_name);
            assert_eq!(
                configured.default_inference_profile(),
                InferenceProfile::None
            );
            assert!(descriptor
                .model_card
                .starts_with("https://docs.aws.amazon.com/bedrock/"));
        }
    }

    #[test]
    fn unknown_limits_and_unmapped_aliases_stay_unknown() {
        assert!(bedrock_model_descriptor("openai.gpt-5.6-sol")
            .unwrap()
            .max_output_label
            .is_none());
        for alias in [
            "auto",
            "agi-nova-beta-1m",
            "kirin-inference-glm",
            "unknown.model",
        ] {
            assert!(bedrock_model_descriptor(alias).is_none());
        }
    }

    #[test]
    fn profile_lookup_does_not_substitute_models_or_infer_arns() {
        assert_eq!(
            bedrock_model_descriptor("us.anthropic.claude-opus-5")
                .unwrap()
                .display_name,
            "Claude Opus 5.0"
        );
        assert!(bedrock_model_descriptor(
            "arn:aws:bedrock:us-east-1:123456789012:application-inference-profile/example"
        )
        .is_none());
        assert_eq!(
            bedrock_model_descriptor("moonshotai.kimi-k3")
                .unwrap()
                .conversation_api,
            BedrockConversationApi::ChatCompletions
        );
    }

    #[test]
    fn only_gemma_4_needs_the_mantle_endpoint() {
        for model in BEDROCK_MODEL_CATALOG {
            let mantle = model.endpoint == BedrockEndpoint::Mantle;
            assert_eq!(mantle, model.model_id.starts_with("google.gemma-4-"));
            if mantle {
                // Mantle has no Converse API and no cross-Region profiles.
                assert_eq!(
                    model.conversation_api,
                    BedrockConversationApi::ChatCompletions
                );
                assert!(!model.requires_inference_profile);
            }
        }
    }
}
