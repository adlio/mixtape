//! Turn Anthropic stream events into Mixtape stream events
//!
//! Text and thinking are forwarded as display deltas. Each finished block is
//! also emitted whole, in order, because thinking must go back to the API with
//! its signature, even when its text is empty.

use super::conversion::{from_anthropic_content_block, from_anthropic_stop_reason};
use crate::events::TokenUsage;
use crate::provider::StreamEvent;
use crate::types::ContentBlock;
use mixtape_anthropic_sdk::{
    ContentBlock as AnthropicContentBlock, ContentBlockDelta, MessageStreamEvent,
};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct StreamAssembler {
    /// Blocks still being received, with any partial tool input JSON.
    open: HashMap<usize, (AnthropicContentBlock, String)>,
    input_tokens: usize,
    output_tokens: usize,
}

impl StreamAssembler {
    pub(super) fn push(&mut self, event: MessageStreamEvent) -> Vec<StreamEvent> {
        match event {
            MessageStreamEvent::MessageStart { message } => {
                self.input_tokens = message.usage.input_tokens as usize;
                Vec::new()
            }
            MessageStreamEvent::ContentBlockStart {
                index,
                content_block,
            } => {
                self.open.insert(index, (content_block, String::new()));
                Vec::new()
            }
            MessageStreamEvent::ContentBlockDelta { index, delta } => self.delta(index, delta),
            MessageStreamEvent::ContentBlockStop { index } => self.finish_block(index),
            MessageStreamEvent::MessageDelta { delta, usage } => {
                if let Some(usage) = usage {
                    self.output_tokens = usage.output_tokens as usize;
                }
                delta
                    .stop_reason
                    .map(|reason| StreamEvent::Stop {
                        stop_reason: from_anthropic_stop_reason(&reason),
                        usage: Some(TokenUsage {
                            input_tokens: self.input_tokens,
                            output_tokens: self.output_tokens,
                        }),
                    })
                    .into_iter()
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    fn delta(&mut self, index: usize, delta: ContentBlockDelta) -> Vec<StreamEvent> {
        let open = self.open.get_mut(&index);
        match delta {
            ContentBlockDelta::TextDelta { text: delta } => {
                if let Some((AnthropicContentBlock::Text { text }, _)) = open {
                    text.push_str(&delta);
                }
                vec![StreamEvent::TextDelta(delta)]
            }
            ContentBlockDelta::ThinkingDelta { thinking: delta } => {
                if let Some((AnthropicContentBlock::Thinking { thinking, .. }, _)) = open {
                    thinking.push_str(&delta);
                }
                // Empty deltas are keepalives, sent while the text is omitted.
                if delta.is_empty() {
                    Vec::new()
                } else {
                    vec![StreamEvent::ThinkingDelta(delta)]
                }
            }
            ContentBlockDelta::SignatureDelta { signature: delta } => {
                if let Some((AnthropicContentBlock::Thinking { signature, .. }, _)) = open {
                    signature.push_str(&delta);
                }
                Vec::new()
            }
            ContentBlockDelta::InputJsonDelta { partial_json } => {
                if let Some((_, json)) = open {
                    json.push_str(&partial_json);
                }
                Vec::new()
            }
        }
    }

    fn finish_block(&mut self, index: usize) -> Vec<StreamEvent> {
        let Some((mut block, json)) = self.open.remove(&index) else {
            return Vec::new();
        };
        if let AnthropicContentBlock::ToolUse { input, .. } = &mut block {
            // A tool without arguments streams no JSON and keeps its initial input.
            if !json.is_empty() {
                *input = serde_json::from_str(&json).unwrap_or_default();
            }
        }
        match from_anthropic_content_block(&block) {
            // The API rejects empty text blocks when they are sent back.
            Some(ContentBlock::Text(text)) if text.is_empty() => Vec::new(),
            Some(ContentBlock::ToolUse(tool)) => vec![
                StreamEvent::ToolUse(tool.clone()),
                StreamEvent::ContentBlock(ContentBlock::ToolUse(tool)),
            ],
            Some(block) => vec![StreamEvent::ContentBlock(block)],
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::StopReason;
    use serde_json::{json, Value};

    fn assemble(events: Vec<Value>) -> Vec<StreamEvent> {
        let mut assembler = StreamAssembler::default();
        events
            .into_iter()
            .flat_map(|event| assembler.push(serde_json::from_value(event).unwrap()))
            .collect()
    }

    #[test]
    fn omitted_thinking_keeps_its_signature_ahead_of_the_tool_call() {
        let events = assemble(vec![
            json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":""}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig-"}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"one"}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t1","name":"count","input":{}}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"n\":"}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"7}"}}),
            json!({"type":"content_block_stop","index":1}),
            json!({"type":"message_delta","delta":{"stop_reason":"tool_use","stop_sequence":null},"usage":{"output_tokens":9}}),
        ]);
        assert_eq!(events.len(), 4, "{events:?}");
        assert!(
            matches!(&events[0], StreamEvent::ContentBlock(ContentBlock::Thinking { thinking, signature })
            if thinking.is_empty() && signature == "sig-one")
        );
        assert!(matches!(&events[1], StreamEvent::ToolUse(tool) if tool.input["n"] == 7));
        assert!(
            matches!(&events[2], StreamEvent::ContentBlock(ContentBlock::ToolUse(tool)) if tool.id == "t1")
        );
        assert!(matches!(
            &events[3],
            StreamEvent::Stop { stop_reason: StopReason::ToolUse, usage: Some(usage) }
            if usage.output_tokens == 9
        ));
    }

    #[test]
    fn text_is_streamed_and_then_emitted_whole() {
        let events = assemble(vec![
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hel"}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"lo"}}),
            json!({"type":"content_block_stop","index":0}),
        ]);
        assert!(matches!(&events[0], StreamEvent::TextDelta(text) if text == "Hel"));
        assert!(matches!(&events[1], StreamEvent::TextDelta(text) if text == "lo"));
        assert!(
            matches!(&events[2], StreamEvent::ContentBlock(ContentBlock::Text(text)) if text == "Hello")
        );
        assert_eq!(events.len(), 3);
    }

    #[test]
    fn tool_without_arguments_keeps_an_object_input() {
        let events = assemble(vec![
            json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t1","name":"now","input":{}}}),
            json!({"type":"content_block_stop","index":0}),
        ]);
        assert!(matches!(&events[0], StreamEvent::ToolUse(tool) if tool.input == json!({})));
    }
}
