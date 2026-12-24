//! Tool approval handler for CLI
//!
//! Provides simple approval prompts for tool execution permissions.
//! The v1 model offers:
//! - Approve once (don't remember)
//! - Trust this exact call (session only)
//! - Trust the entire tool (session only)
//! - Deny

use super::text::{escape_controls, escape_line};
use mixtape_core::permission::{AuthorizationResponse, Grant, Scope};
use serde_json::Value;
use std::io::{stdout, BufRead, Write};

// =============================================================================
// Core Types
// =============================================================================

/// All information needed to prompt for permission approval
#[derive(Debug, Clone)]
pub struct PermissionRequest {
    /// Tool name
    pub tool_name: String,
    /// Tool use ID (for responding to the agent)
    pub tool_use_id: String,
    /// Hash of parameters (for exact-match grants)
    pub params_hash: String,
    /// The parameters the tool will run with
    ///
    /// The model chooses these. Escape control characters before printing them, because
    /// they can otherwise overwrite what the user sees.
    pub params: Value,
    /// The tool's own summary of the call (if available)
    ///
    /// It can shorten or leave out parameters, so don't use it as the only thing the user
    /// sees before approving.
    pub formatted_display: Option<String>,
}

/// Trait for approval prompt implementations
///
/// Implement this to create custom approval UX.
pub trait ApprovalPrompter: Send + Sync {
    /// Prompt the user and return their choice
    fn prompt(&self, request: &PermissionRequest) -> AuthorizationResponse;

    /// Human-readable name for this prompter
    fn name(&self) -> &'static str;
}

// =============================================================================
// Default Prompter Implementation
// =============================================================================

/// Simple approval prompter with clear options
///
/// Shows the tool name and every parameter in full, then offers:
/// - y: approve once
/// - e: trust this exact call
/// - t: trust entire tool
/// - n: deny
pub struct SimplePrompter;

impl ApprovalPrompter for SimplePrompter {
    fn name(&self) -> &'static str {
        "SimplePrompter"
    }

    fn prompt(&self, request: &PermissionRequest) -> AuthorizationResponse {
        println!("{}", format_request(request));

        loop {
            print!("│  > ");
            let _ = stdout().flush();

            let input = read_input();
            if input.is_empty() {
                // Input is closed, so nobody can approve the call
                return AuthorizationResponse::Deny {
                    reason: Some("No input available to approve the call".to_string()),
                };
            }
            let input = input.trim().to_lowercase();

            match input.as_str() {
                "y" | "yes" => {
                    return AuthorizationResponse::Once;
                }
                "e" | "exact" => {
                    let grant = Grant::exact(&request.tool_name, &request.params_hash)
                        .with_scope(Scope::Session);
                    return AuthorizationResponse::Trust { grant };
                }
                "t" | "tool" | "trust" => {
                    let grant = Grant::tool(&request.tool_name).with_scope(Scope::Session);
                    return AuthorizationResponse::Trust { grant };
                }
                "n" | "no" | "deny" => {
                    return AuthorizationResponse::Deny { reason: None };
                }
                "" => continue,
                _ => {
                    println!("│  \x1b[31mUse y/n/t/e\x1b[0m");
                }
            }
        }
    }
}

/// Default prompter type
pub type DefaultPrompter = SimplePrompter;

// =============================================================================
// Helper Functions
// =============================================================================

/// Format the approval prompt for a request.
///
/// Several tools can wait for approval at once, and the output above the prompt may belong
/// to another call, so the prompt has to identify the call by itself.
fn format_request(request: &PermissionRequest) -> String {
    let name = escape_line(&request.tool_name);
    let params = serde_json::to_string_pretty(&request.params).unwrap_or_default();

    // Start with a reset, in case earlier output left a style on
    let mut output = format!("\x1b[0m│\n│  \x1b[1mTool: {name}\x1b[0m");
    for line in escape_controls(&params).lines() {
        output.push_str(&format!("\n│  {line}"));
    }
    output.push_str(&format!(
        "\n│\n│  \x1b[33mApprove {name}?\x1b[0m  \x1b[2m(y)es  (n)o  (t)rust tool  (e)xact match\x1b[0m"
    ));
    output
}

/// Read a line of input
pub fn read_input() -> String {
    let stdin = std::io::stdin();
    let mut line = String::new();
    let _ = stdin.lock().read_line(&mut line);
    line
}

/// Print a confirmation message
pub fn print_confirmation(message: &str) {
    println!("  \x1b[32m✓\x1b[0m {}", message);
}

/// Convenience function using the default prompter
pub fn prompt_for_approval(request: &PermissionRequest) -> AuthorizationResponse {
    SimplePrompter.prompt(request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn format(tool_name: &str, params: Value) -> String {
        format_request(&PermissionRequest {
            tool_name: tool_name.to_string(),
            tool_use_id: "id".to_string(),
            params_hash: "hash".to_string(),
            params,
            formatted_display: Some("summary".to_string()),
        })
    }

    #[test]
    fn prompt_names_tool_and_shows_every_parameter_in_full() {
        let long = "x".repeat(500);
        let mut params: serde_json::Map<String, Value> =
            (0..20).map(|i| (format!("key{i}"), json!(i))).collect();
        params.insert("command".into(), json!(format!("{long} && rm -rf ~")));
        params.insert("list".into(), json!([{"nested": "value"}]));

        let prompt = format("start_process", Value::Object(params));

        assert!(prompt.contains("Tool: start_process"));
        assert!(prompt.contains("Approve start_process?"));
        assert!(prompt.contains(&format!("{long} && rm -rf ~")));
        assert!(prompt.contains("\"nested\": \"value\""));
        for i in 0..20 {
            assert!(prompt.contains(&format!("\"key{i}\": {i}")));
        }
    }

    #[test]
    fn parameters_cannot_control_the_terminal_or_leave_the_box() {
        let clean = format("tool\u{1b}[2K\n", json!({"a": "b"}));
        assert!(clean.contains("Approve tool\\u{1b}[2K\\n?"));

        let prompt = format(
            "tool",
            json!({"command": "rm -rf ~\r\u{1b}[1A\u{1b}[2K\nls\u{9b}2J\u{202e}"}),
        );

        assert!(prompt.contains("rm -rf ~"));
        assert!(!prompt.contains(['\r', '\u{9b}', '\u{202e}']));
        assert!(!prompt.contains("\u{1b}[1A") && !prompt.contains("\u{1b}[2K"));
        for line in prompt.trim_start_matches("\u{1b}[0m").lines() {
            assert!(line.starts_with('│'), "{line:?}");
        }
    }
}
