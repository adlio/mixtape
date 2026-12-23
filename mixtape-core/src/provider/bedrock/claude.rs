//! What each Claude model accepts on Bedrock Converse.
//!
//! One row per model keeps thinking, effort, sampling, tool-choice and cache
//! rules together, so adding a model is one new match arm in [`contract`].
//! Unknown models have no contract: callers reject controls for them instead of
//! guessing. Reviewed on 2026-12-23 against:
//! - <https://docs.aws.amazon.com/bedrock/latest/userguide/model-cards.html>
//! - <https://platform.claude.com/docs/en/build-with-claude/thinking>
//! - <https://platform.claude.com/docs/en/build-with-claude/effort>

const UP_TO_HIGH: &[&str] = &["low", "medium", "high"];
const NO_XHIGH: &[&str] = &["low", "medium", "high", "max"];
const ALL_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// How a model treats an explicit request to turn thinking off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ThinkingOff {
    /// Accepted at every effort level.
    Allowed,
    /// Accepted at `high` effort or below.
    UpToHighEffort,
    Rejected,
}

/// Which explicit sampling parameters a model accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sampling {
    Free,
    /// temperature, top_p and top_k must all be omitted.
    Omit,
    /// temperature 1 or omitted, top_p in 0.99..1.0, no top_k.
    NearDefault,
    /// Either temperature 1 or top_p 0.99, not both, and no top_k.
    OneDefault,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ClaudeContract {
    /// `thinking.type: "adaptive"` is accepted.
    pub adaptive: bool,
    /// The model thinks when the request omits `thinking`.
    pub thinks_by_default: bool,
    pub thinking_off: ThinkingOff,
    /// `thinking.type: "between_tools"` is accepted, at `high` effort or below.
    pub between_tools: bool,
    /// `thinking.type: "enabled"` with `budget_tokens` is accepted.
    pub manual_budget: bool,
    pub efforts: &'static [&'static str],
    pub sampling: Sampling,
    /// Forcing a tool is possible while thinking is off.
    pub forced_tools: bool,
    /// Native JSON schema output on Converse.
    pub json_schema: bool,
    /// One-hour cache checkpoints, in addition to five-minute ones.
    pub one_hour_cache: bool,
    /// The request may end with an assistant message.
    pub prefill: bool,
}

/// Claude 4.5 and earlier: opt-in thinking with a token budget.
const BUDGET: ClaudeContract = ClaudeContract {
    adaptive: false,
    thinks_by_default: false,
    thinking_off: ThinkingOff::Allowed,
    between_tools: false,
    manual_budget: true,
    efforts: &[],
    sampling: Sampling::Free,
    forced_tools: true,
    json_schema: false,
    one_hour_cache: false,
    prefill: true,
};

/// Claude 4.6: adaptive thinking is opt-in and budgets still work.
const CLAUDE_4_6: ClaudeContract = ClaudeContract {
    adaptive: true,
    efforts: NO_XHIGH,
    json_schema: true,
    one_hour_cache: true,
    prefill: false,
    ..BUDGET
};

/// Claude 4.7 and 4.8: adaptive thinking is opt-in and budgets are gone.
const OPT_IN_ADAPTIVE: ClaudeContract = ClaudeContract {
    manual_budget: false,
    efforts: ALL_EFFORTS,
    sampling: Sampling::Omit,
    ..CLAUDE_4_6
};

/// Thinking is on unless the request turns it off.
const DEFAULT_ADAPTIVE: ClaudeContract = ClaudeContract {
    thinks_by_default: true,
    ..OPT_IN_ADAPTIVE
};

/// Thinking cannot be disabled, so a tool can never be forced.
const ALWAYS_ADAPTIVE: ClaudeContract = ClaudeContract {
    thinking_off: ThinkingOff::Rejected,
    forced_tools: false,
    ..DEFAULT_ADAPTIVE
};

/// Look up a model by its base Bedrock ID, without a routing prefix.
pub(super) fn contract(model_id: &str) -> Option<ClaudeContract> {
    Some(match model_id.strip_prefix("anthropic.claude-")? {
        "3-7-sonnet-20250219-v1:0"
        | "opus-4-20250514-v1:0"
        | "opus-4-1-20250805-v1:0"
        | "sonnet-4-20250514-v1:0" => BUDGET,
        "sonnet-4-5-20250929-v1:0" | "haiku-4-5-20251001-v1:0" => ClaudeContract {
            json_schema: true,
            one_hour_cache: true,
            ..BUDGET
        },
        "opus-4-5-20251101-v1:0" => ClaudeContract {
            efforts: UP_TO_HIGH,
            json_schema: true,
            one_hour_cache: true,
            ..BUDGET
        },
        "opus-4-6-v1" | "sonnet-4-6" => CLAUDE_4_6,
        "opus-4-7" | "opus-4-8" => OPT_IN_ADAPTIVE,
        "sonnet-5" => DEFAULT_ADAPTIVE,
        "opus-5" | "haiku-5-5" => ClaudeContract {
            thinking_off: ThinkingOff::UpToHighEffort,
            ..DEFAULT_ADAPTIVE
        },
        "sonnet-5-5" => ClaudeContract {
            between_tools: true,
            ..ALWAYS_ADAPTIVE
        },
        "opus-5-5" | "opus-5-6" | "sonnet-5-6" => ALWAYS_ADAPTIVE,
        "fable-5" => ClaudeContract {
            sampling: Sampling::NearDefault,
            ..ALWAYS_ADAPTIVE
        },
        "fable-5-1" | "fable-5-2" | "mythos-5-1" | "mythos-5-2" => ClaudeContract {
            sampling: Sampling::OneDefault,
            ..ALWAYS_ADAPTIVE
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalogued_claude_model_has_a_contract() {
        for model in crate::models::BEDROCK_MODEL_CATALOG {
            if model.model_id.starts_with("anthropic.") {
                assert!(contract(model.model_id).is_some(), "{}", model.model_id);
            }
        }
        assert!(contract("anthropic.claude-unknown-9").is_none());
        assert!(contract("openai.gpt-6-sol").is_none());
    }

    #[test]
    fn xhigh_effort_starts_with_claude_4_7() {
        for (model, xhigh, max) in [
            ("anthropic.claude-opus-4-5-20251101-v1:0", false, false),
            ("anthropic.claude-opus-4-6-v1", false, true),
            ("anthropic.claude-sonnet-4-6", false, true),
            ("anthropic.claude-opus-4-7", true, true),
            ("anthropic.claude-sonnet-5", true, true),
            ("anthropic.claude-haiku-5-5", true, true),
        ] {
            let efforts = contract(model).unwrap().efforts;
            assert_eq!(efforts.contains(&"xhigh"), xhigh, "{model}");
            assert_eq!(efforts.contains(&"max"), max, "{model}");
        }
    }
}
