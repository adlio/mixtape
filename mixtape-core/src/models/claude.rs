//! Anthropic Claude models
//!
//! Limits and retirement dates were reviewed on 2026-12-23 against:
//! - <https://platform.claude.com/docs/en/about-claude/models/overview>
//! - <https://platform.claude.com/docs/en/about-claude/model-deprecations>
//! - <https://docs.aws.amazon.com/bedrock/latest/userguide/model-lifecycle-legacy.html>
//!
//! Claude Mythos is limited to organizations that Anthropic has verified.

use super::define_model;
use crate::model::InferenceProfile;

define_model!(
    /// Claude Opus 5.6 - Default choice for demanding work
    ///
    /// Thinking is always on; choose its depth with `with_thinking_effort`. Both
    /// providers require 30-day data retention for this model, which on Bedrock
    /// means enabling the `aws_review` retention mode.
    ClaudeOpus5_6 {
        display_name: "Claude Opus 5.6",
        bedrock_id: "anthropic.claude-opus-5-6",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-opus-5-6",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Sonnet 5.6 - Balanced speed, cost and capability
    ///
    /// Thinking is always on; choose its depth with `with_thinking_effort`.
    ClaudeSonnet5_6 {
        display_name: "Claude Sonnet 5.6",
        bedrock_id: "anthropic.claude-sonnet-5-6",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-sonnet-5-6",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Haiku 5.5 - Fast, low-cost model for high-volume tasks
    ///
    /// Thinks by default, unlike Haiku 4.5, so leave room for it in `max_tokens`.
    ClaudeHaiku5_5 {
        display_name: "Claude Haiku 5.5",
        bedrock_id: "anthropic.claude-haiku-5-5",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-haiku-5-5",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Fable 5.2 - Most capable model, for the hardest reasoning
    ///
    /// Thinking is always on. Both providers require 30-day data retention for
    /// this model, which on Bedrock means enabling the `aws_review` retention mode.
    ClaudeFable5_2 {
        display_name: "Claude Fable 5.2",
        bedrock_id: "anthropic.claude-fable-5-2",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-fable-5-2",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Fable 5.1 - Previous Fable release
    ///
    /// Thinking is always on.
    ClaudeFable5_1 {
        display_name: "Claude Fable 5.1",
        bedrock_id: "anthropic.claude-fable-5-1",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-fable-5-1",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Fable 5 - First Fable release
    ///
    /// Thinking is always on.
    ClaudeFable5 {
        display_name: "Claude Fable 5",
        bedrock_id: "anthropic.claude-fable-5",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-fable-5",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Mythos 5.2 - Fable 5.2 for verified organizations
    ///
    /// Only for organizations verified through Anthropic's programs, such as the
    /// Cyber Verification Program. Thinking is always on. Both providers require
    /// data retention, which on Bedrock means the `aws_review` or
    /// `provider_data_share` mode.
    ClaudeMythos5_2 {
        display_name: "Claude Mythos 5.2",
        bedrock_id: "anthropic.claude-mythos-5-2",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-mythos-5-2",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Mythos 5.1 - Fable 5.1 for verified organizations
    ///
    /// Only for organizations verified through Anthropic's programs, such as the
    /// Cyber Verification Program. Thinking is always on. Bedrock needs the
    /// `aws_review` or `provider_data_share` data retention mode.
    ClaudeMythos5_1 {
        display_name: "Claude Mythos 5.1",
        bedrock_id: "anthropic.claude-mythos-5-1",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-mythos-5-1",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Mythos 5 - Fable 5 for verified organizations
    ///
    /// Only for organizations verified through Anthropic's programs, such as the
    /// Cyber Verification Program. Thinking is always on.
    ///
    /// Anthropic API only. Bedrock offers this version just through the Messages
    /// API on its Mantle endpoint, which `BedrockProvider` does not use.
    ClaudeMythos5 {
        display_name: "Claude Mythos 5",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-mythos-5"
    }
);

define_model!(
    /// Claude Opus 5.5 - Previous Opus release
    ///
    /// Thinking is always on; choose its depth with `with_thinking_effort`.
    ClaudeOpus5_5 {
        display_name: "Claude Opus 5.5",
        bedrock_id: "anthropic.claude-opus-5-5",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-opus-5-5",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Sonnet 5.5 - Previous Sonnet release
    ///
    /// Thinks by default, and rejects disabled thinking.
    ClaudeSonnet5_5 {
        display_name: "Claude Sonnet 5.5",
        bedrock_id: "anthropic.claude-sonnet-5-5",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-sonnet-5-5",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Opus 5 - First Opus 5 release
    ///
    /// Thinks by default.
    ClaudeOpus5 {
        display_name: "Claude Opus 5",
        bedrock_id: "anthropic.claude-opus-5",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-opus-5",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Sonnet 5 - First Sonnet 5 release
    ///
    /// Thinks by default.
    ClaudeSonnet5 {
        display_name: "Claude Sonnet 5",
        bedrock_id: "anthropic.claude-sonnet-5",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-sonnet-5",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Opus 4.8 - Opt-in adaptive thinking
    ///
    /// Thinks only with `with_adaptive_thinking`.
    ClaudeOpus4_8 {
        display_name: "Claude Opus 4.8",
        bedrock_id: "anthropic.claude-opus-4-8",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-opus-4-8",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Opus 4.7 - Opt-in adaptive thinking
    ///
    /// Thinks only with `with_adaptive_thinking`.
    ClaudeOpus4_7 {
        display_name: "Claude Opus 4.7",
        bedrock_id: "anthropic.claude-opus-4-7",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-opus-4-7",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude 3.7 Sonnet - Retired from both providers
    #[deprecated(
        since = "0.7.0",
        note = "retired from the Anthropic API and Amazon Bedrock; use ClaudeSonnet5_6"
    )]
    Claude3_7Sonnet {
        display_name: "Claude 3.7 Sonnet",
        bedrock_id: "anthropic.claude-3-7-sonnet-20250219-v1:0",
        context_tokens: 200_000,
        output_tokens: 64_000,
        anthropic_id: "claude-3-7-sonnet-20250219"
    }
);

define_model!(
    /// Claude Opus 4 - High capability reasoning model
    #[deprecated(
        since = "0.7.0",
        note = "retired from the Anthropic API and Amazon Bedrock; use ClaudeOpus5_6"
    )]
    ClaudeOpus4 {
        display_name: "Claude Opus 4",
        bedrock_id: "anthropic.claude-opus-4-20250514-v1:0",
        context_tokens: 200_000,
        output_tokens: 32_000,
        anthropic_id: "claude-opus-4-20250514",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Opus 4.1 - Advanced reasoning model
    ///
    /// Bedrock offers this only through the US inference profile.
    #[deprecated(
        since = "0.7.0",
        note = "retired from the Anthropic API on 2026-08-05, and Amazon Bedrock ends it on 2027-01-08; use ClaudeOpus5_6"
    )]
    ClaudeOpus4_1 {
        display_name: "Claude Opus 4.1",
        bedrock_id: "anthropic.claude-opus-4-1-20250805-v1:0",
        context_tokens: 200_000,
        output_tokens: 32_000,
        anthropic_id: "claude-opus-4-1-20250805",
        default_inference_profile: InferenceProfile::US
    }
);

define_model!(
    /// Claude Opus 4.5 - High-capability reasoning and creative writing model
    ///
    /// Anthropic retires this model from its API on 2027-01-22, and Bedrock
    /// ends it on 2027-05-23.
    ClaudeOpus4_5 {
        display_name: "Claude Opus 4.5",
        bedrock_id: "anthropic.claude-opus-4-5-20251101-v1:0",
        context_tokens: 200_000,
        output_tokens: 64_000,
        anthropic_id: "claude-opus-4-5-20251101",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Opus 4.6 - Adaptive thinking, 1M context and 128K output
    ClaudeOpus4_6 {
        display_name: "Claude Opus 4.6",
        bedrock_id: "anthropic.claude-opus-4-6-v1",
        context_tokens: 1_000_000,
        output_tokens: 128_000,
        anthropic_id: "claude-opus-4-6",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Sonnet 4 - Balanced performance and cost
    #[deprecated(
        since = "0.7.0",
        note = "retired from the Anthropic API and Amazon Bedrock; use ClaudeSonnet5_6"
    )]
    ClaudeSonnet4 {
        display_name: "Claude Sonnet 4",
        bedrock_id: "anthropic.claude-sonnet-4-20250514-v1:0",
        context_tokens: 200_000,
        output_tokens: 64_000,
        anthropic_id: "claude-sonnet-4-20250514",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Sonnet 4.6 - Balanced model with a 1M context window
    ///
    /// Bedrock limits output to 64K tokens, so that is the ceiling here. The
    /// Anthropic API allows 128K.
    ClaudeSonnet4_6 {
        display_name: "Claude Sonnet 4.6",
        bedrock_id: "anthropic.claude-sonnet-4-6",
        context_tokens: 1_000_000,
        output_tokens: 64_000,
        anthropic_id: "claude-sonnet-4-6",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Sonnet 4.5 - Now available only on Bedrock
    #[deprecated(
        since = "0.7.0",
        note = "retired from the Anthropic API on 2026-11-30, and Amazon Bedrock ends it on 2027-04-08; use ClaudeSonnet5_6"
    )]
    ClaudeSonnet4_5 {
        display_name: "Claude Sonnet 4.5",
        bedrock_id: "anthropic.claude-sonnet-4-5-20250929-v1:0",
        context_tokens: 200_000,
        output_tokens: 64_000,
        anthropic_id: "claude-sonnet-4-5-20250929",
        default_inference_profile: InferenceProfile::Global
    }
);

define_model!(
    /// Claude Haiku 4.5 - Fast, efficient model for high-throughput tasks
    ClaudeHaiku4_5 {
        display_name: "Claude Haiku 4.5",
        bedrock_id: "anthropic.claude-haiku-4-5-20251001-v1:0",
        context_tokens: 200_000,
        output_tokens: 64_000,
        anthropic_id: "claude-haiku-4-5-20251001",
        default_inference_profile: InferenceProfile::Global
    }
);
