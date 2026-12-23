//! Converse contracts of the Claude models added in the 2026-12-23 review, from
//! their AWS model cards and Anthropic's thinking and effort guides. These tests
//! never dispatch network requests.

#![cfg(feature = "bedrock")]

use aws_sdk_bedrockruntime::{config::Region, Client};
use mixtape_core::{
    provider::bedrock::{BedrockJsonSchema, BedrockToolChoice},
    BedrockProvider, InferenceProfile, RuntimeBedrockModel,
};
use serde_json::json;

const OPUS_5_6: &str = "anthropic.claude-opus-5-6";
const SONNET_5_6: &str = "anthropic.claude-sonnet-5-6";
const SONNET_5_5: &str = "anthropic.claude-sonnet-5-5";
const HAIKU_5_5: &str = "anthropic.claude-haiku-5-5";
const FABLE_5_2: &str = "anthropic.claude-fable-5-2";
const MYTHOS_5_1: &str = "anthropic.claude-mythos-5-1";
const MYTHOS_5_2: &str = "anthropic.claude-mythos-5-2";

fn provider(model: &str) -> BedrockProvider {
    let config = aws_sdk_bedrockruntime::Config::builder()
        .behavior_version_latest()
        .region(Region::new("us-west-2"))
        .build();
    BedrockProvider::with_client(
        Client::from_conf(config),
        RuntimeBedrockModel::new("fixture", model, 1_000_000, 16_000).unwrap(),
    )
    .with_inference_profile(InferenceProfile::Global)
}

fn accepted(provider: BedrockProvider) -> bool {
    provider.validate_configuration().is_ok()
}

fn between_tools(model: &str) -> BedrockProvider {
    provider(model).with_additional_field("thinking", json!({"type": "between_tools"}))
}

#[test]
fn all_new_models_take_adaptive_thinking_every_effort_and_schemas() {
    for model in [
        OPUS_5_6, SONNET_5_6, SONNET_5_5, HAIKU_5_5, FABLE_5_2, MYTHOS_5_1, MYTHOS_5_2,
    ] {
        assert!(accepted(provider(model)), "{model}");
        for effort in ["low", "medium", "high", "xhigh", "max"] {
            let configured = provider(model)
                .with_adaptive_thinking()
                .with_thinking_effort(effort);
            assert!(accepted(configured), "{model} {effort}");
        }
        assert!(!accepted(provider(model).with_thinking(2048)), "{model}");
        assert!(!accepted(provider(model).with_temperature(0.2)), "{model}");
        assert!(!accepted(provider(model).with_top_k(5)), "{model}");
        let schema = BedrockJsonSchema {
            name: "summary".into(),
            schema: json!({"type": "object"}),
        };
        assert!(
            accepted(provider(model).with_output_schema(schema)),
            "{model}"
        );
    }
}

#[test]
fn always_on_models_reject_disabled_thinking_and_forced_tools() {
    for model in [
        OPUS_5_6, SONNET_5_6, SONNET_5_5, FABLE_5_2, MYTHOS_5_1, MYTHOS_5_2,
    ] {
        assert!(!accepted(provider(model).with_disabled_thinking()));
        assert!(!accepted(
            provider(model).with_tool_choice(BedrockToolChoice::Any)
        ));
        assert!(accepted(
            provider(model).with_tool_choice(BedrockToolChoice::Auto)
        ));
    }
}

#[test]
fn haiku_can_disable_thinking_up_to_high_effort() {
    let disabled = provider(HAIKU_5_5).with_disabled_thinking();
    assert!(accepted(disabled.clone()));
    assert!(accepted(disabled.clone().with_thinking_effort("high")));
    assert!(!accepted(disabled.clone().with_thinking_effort("xhigh")));
    assert!(!accepted(disabled.with_thinking_effort("max")));
}

#[test]
fn only_sonnet_5_5_accepts_between_tools_up_to_high_effort() {
    assert!(accepted(between_tools(SONNET_5_5)));
    assert!(accepted(
        between_tools(SONNET_5_5).with_thinking_effort("high")
    ));
    assert!(!accepted(
        between_tools(SONNET_5_5).with_thinking_effort("xhigh")
    ));
    for model in [OPUS_5_6, SONNET_5_6, HAIKU_5_5, FABLE_5_2] {
        assert!(!accepted(between_tools(model)), "{model}");
    }
}

#[test]
fn fable_and_mythos_take_one_default_sampling_value_at_a_time() {
    for model in [FABLE_5_2, MYTHOS_5_1, MYTHOS_5_2] {
        assert!(accepted(provider(model).with_temperature(1.0)));
        assert!(accepted(provider(model).with_top_p(0.99)));
        assert!(!accepted(
            provider(model).with_temperature(1.0).with_top_p(0.99)
        ));
    }
}

#[test]
fn canada_profile_routes_to_the_same_model() {
    let target = format!("ca.{HAIKU_5_5}");
    let configured = provider(HAIKU_5_5)
        .with_inference_target(target.clone())
        .unwrap();
    assert_eq!(configured.effective_model_id(), target);
    assert!(accepted(configured));
    assert_eq!(InferenceProfile::Global.apply_to(&target), target);
}
