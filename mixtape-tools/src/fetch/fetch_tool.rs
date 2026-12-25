use super::nesting::is_too_deep;
use super::public_address::{check_url, redirect_policy, PublicResolver};
use crate::prelude::*;
use dom_smoothie::Readability;
use html2md::parse_html;
use reqwest::{Client, Response};
use robotstxt::DefaultMatcher;
use std::sync::Arc;
use std::time::Duration;
use url::Url;

/// Input for fetching web content
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FetchInput {
    /// URL to fetch
    pub url: String,

    /// Maximum content length in characters (default: 5000)
    #[serde(default = "default_max_length")]
    pub max_length: Option<usize>,

    /// Starting character index for pagination (default: 0)
    #[serde(default)]
    pub start_index: Option<usize>,

    /// Return raw HTML instead of Markdown (default: false)
    #[serde(default)]
    pub raw: bool,

    /// Force fetch even if robots.txt disallows (default: false, use with caution)
    #[serde(default)]
    pub force: bool,

    /// Custom user agent (default: "mixtape-bot/1.0")
    #[serde(default = "default_user_agent")]
    pub user_agent: String,

    /// Request timeout in seconds (default: 30)
    #[serde(default = "default_timeout")]
    pub timeout_seconds: u64,
}

fn default_max_length() -> Option<usize> {
    Some(5000)
}

fn default_user_agent() -> String {
    "mixtape-bot/1.0 (+https://github.com/your-repo/mixtape)".to_string()
}

fn default_timeout() -> u64 {
    30
}

/// Largest page to download. The limit applies after decompression.
const MAX_PAGE_BYTES: usize = 10 * 1024 * 1024;

/// How much of a `robots.txt` file to read. RFC 9309 requires at least 500 KiB.
const MAX_ROBOTS_BYTES: usize = 500 * 1024;

/// Read the start of a response body and decode it like [`Response::text`].
///
/// Returns whether the body had more than `limit` bytes.
async fn read_text(mut response: Response, limit: usize) -> reqwest::Result<(String, bool)> {
    let headers = std::mem::take(response.headers_mut());
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        body.extend_from_slice(&chunk);
        if body.len() > limit {
            break;
        }
    }
    let too_large = body.len() > limit;
    body.truncate(limit);

    let mut complete = http::Response::new(body);
    *complete.headers_mut() = headers;
    Ok((Response::from(complete).text().await?, too_large))
}

/// Extract title and main content from HTML using Mozilla's Readability algorithm
fn extract_content(html: &str) -> (Option<String>, String) {
    if let Ok(article) = Readability::new(html, None, None).and_then(|mut r| r.parse()) {
        let title = Some(article.title).filter(|title| !title.is_empty());
        return (title, article.content.to_string());
    }

    // Fallback: return the entire HTML if readability extraction fails
    (None, html.to_string())
}

/// Tool for fetching and processing web content
///
/// Pages over 10 MiB, or with elements nested more than 512 deep, are not returned.
///
/// The model chooses the URL, and a page can redirect to another one. By default the tool
/// reaches only public internet addresses, so that a request can't read services on this
/// machine, in the local network or in a cloud provider's metadata service. Use
/// [`FetchTool::unrestricted`] to lift that limit.
pub struct FetchTool {
    client: Client,
    public_only: bool,
}

impl FetchTool {
    /// Create a tool that reaches only public internet addresses.
    ///
    /// The tool connects directly and ignores proxy settings such as `HTTPS_PROXY`,
    /// because it can't check the address that a proxy connects to.
    pub fn new() -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(60))
            .no_proxy()
            .dns_resolver(Arc::new(PublicResolver))
            .redirect(redirect_policy())
            .build()
            .expect("Failed to create HTTP client");

        Self {
            client,
            public_only: true,
        }
    }

    /// Create a tool that reaches every address this machine can reach, and that uses the
    /// system's proxy settings.
    ///
    /// Use this to fetch from a local server, or where all traffic goes through a proxy. A
    /// model that reads untrusted text can then be led to read internal services.
    pub fn unrestricted() -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .expect("Failed to create HTTP client");

        Self {
            client,
            public_only: false,
        }
    }

    /// Check robots.txt compliance
    async fn check_robots_txt(
        &self,
        url: &Url,
        user_agent: &str,
    ) -> std::result::Result<bool, ToolError> {
        if !url.has_host() {
            return Err("Invalid host".into());
        }
        let mut robots_url = url.clone();
        robots_url.set_path("/robots.txt");
        robots_url.set_query(None);
        robots_url.set_fragment(None);

        // Fetch robots.txt with a short timeout
        let robots_response =
            match tokio::time::timeout(Duration::from_secs(5), self.client.get(robots_url).send())
                .await
            {
                Ok(Ok(response)) => response,
                Ok(Err(_)) => return Ok(true), // No robots.txt, allow
                Err(_) => return Ok(true),     // Timeout, allow
            };

        if !robots_response.status().is_success() {
            return Ok(true); // No robots.txt or error, allow
        }

        let robots_content = match read_text(robots_response, MAX_ROBOTS_BYTES).await {
            Ok((content, _)) => content,
            Err(e) => return Err(format!("Failed to read robots.txt: {}", e).into()),
        };

        // Parse robots.txt using Google's matcher
        let mut matcher = DefaultMatcher::default();
        let url_str = url.as_str();

        Ok(matcher.one_agent_allowed_by_robots(&robots_content, user_agent, url_str))
    }

    /// Paginate content by characters
    fn paginate_content(
        &self,
        content: String,
        start_index: Option<usize>,
        max_length: Option<usize>,
    ) -> (String, bool, usize) {
        let total_length = content.chars().count();
        let start = start_index.unwrap_or(0);

        if start >= total_length {
            return (String::new(), false, total_length);
        }

        if let Some(max_len) = max_length {
            let end = start.saturating_add(max_len).min(total_length);
            let truncated_content = content.chars().skip(start).take(max_len).collect();
            let is_truncated = end < total_length;
            (truncated_content, is_truncated, total_length)
        } else {
            let truncated_content = content.chars().skip(start).collect();
            (truncated_content, false, total_length)
        }
    }
}

impl Default for FetchTool {
    fn default() -> Self {
        Self::new()
    }
}

impl Tool for FetchTool {
    type Input = FetchInput;

    fn name(&self) -> &str {
        "fetch"
    }

    fn description(&self) -> &str {
        "Fetch content from a URL with robots.txt compliance, content extraction, and Markdown conversion. \
         Supports pagination for large documents."
    }

    fn format_output_plain(&self, result: &ToolResult) -> String {
        let output = result.as_text();
        let (metadata, content) = parse_fetch_header(&output);

        if metadata.is_empty() {
            return output.to_string();
        }

        let mut out = String::new();
        out.push_str(&"─".repeat(60));
        out.push('\n');

        for (key, value) in &metadata {
            let icon = match *key {
                "URL" => "[>]",
                "Title" => "[#]",
                "Content Length" => "[=]",
                "Showing" => "[~]",
                _ => "   ",
            };
            out.push_str(&format!("{} {:15} {}\n", icon, key, value));
        }

        out.push_str(&"─".repeat(60));
        out.push_str("\n\n");
        out.push_str(content);
        out
    }

    fn format_output_ansi(&self, result: &ToolResult) -> String {
        let output = result.as_text();
        let (metadata, content) = parse_fetch_header(&output);

        if metadata.is_empty() {
            return output.to_string();
        }

        let mut out = String::new();
        out.push_str(&format!("\x1b[2m{}\x1b[0m\n", "─".repeat(60)));

        for (key, value) in &metadata {
            let (icon, color) = match *key {
                "URL" => ("\x1b[34m󰖟\x1b[0m", "\x1b[34m"),
                "Title" => ("\x1b[33m󰉹\x1b[0m", "\x1b[1m"),
                "Content Length" => ("\x1b[32m󰋊\x1b[0m", "\x1b[32m"),
                "Showing" => ("\x1b[36m󰦨\x1b[0m", "\x1b[36m"),
                _ => ("  ", "\x1b[0m"),
            };
            out.push_str(&format!(
                "{} \x1b[2m{:15}\x1b[0m {}{}\x1b[0m\n",
                icon, key, color, value
            ));
        }

        out.push_str(&format!("\x1b[2m{}\x1b[0m\n\n", "─".repeat(60)));
        out.push_str(content);
        out
    }

    fn format_output_markdown(&self, result: &ToolResult) -> String {
        let output = result.as_text();
        let (metadata, content) = parse_fetch_header(&output);

        if metadata.is_empty() {
            return output.to_string();
        }

        let mut out = String::new();
        let title = metadata
            .iter()
            .find(|(k, _)| *k == "Title")
            .map(|(_, v)| *v);

        if let Some(t) = title {
            out.push_str(&format!("## {}\n\n", t));
        }

        for (key, value) in &metadata {
            if *key != "Title" {
                out.push_str(&format!("- **{}**: {}\n", key, value));
            }
        }

        out.push_str("\n---\n\n");
        out.push_str(content);
        out
    }

    async fn execute(&self, input: Self::Input) -> std::result::Result<ToolResult, ToolError> {
        // Parse URL
        let url =
            Url::parse(&input.url).map_err(|e| ToolError::from(format!("Invalid URL: {}", e)))?;

        if self.public_only {
            check_url(&url).map_err(|e| ToolError::from(e.to_string()))?;
        }

        // Check robots.txt compliance unless force is set
        if !input.force {
            let allowed = self
                .check_robots_txt(&url, &input.user_agent)
                .await
                .map_err(|e| ToolError::from(format!("Robots.txt check failed: {}", e)))?;

            if !allowed {
                return Err(format!(
                    "Access to {} is disallowed by robots.txt for user-agent '{}'",
                    input.url, input.user_agent
                )
                .into());
            }
        }

        // Fetch the URL
        let response = tokio::time::timeout(
            Duration::from_secs(input.timeout_seconds),
            self.client
                .get(input.url.clone())
                .header("User-Agent", &input.user_agent)
                .send(),
        )
        .await
        .map_err(|_| format!("Request timed out after {} seconds", input.timeout_seconds))?
        .map_err(|e| ToolError::from(format!("Failed to fetch URL: {}", with_causes(&e))))?;

        // Check response status
        if !response.status().is_success() {
            return Err(format!(
                "HTTP error: {} {}",
                response.status().as_u16(),
                response.status().canonical_reason().unwrap_or("Unknown")
            )
            .into());
        }

        // Get the HTML content
        let (html, too_large) = read_text(response, MAX_PAGE_BYTES)
            .await
            .map_err(|e| ToolError::from(format!("Failed to read response body: {}", e)))?;
        if too_large {
            return Err(format!(
                "The page is larger than the limit of {} MiB",
                MAX_PAGE_BYTES / (1024 * 1024)
            )
            .into());
        }

        // A large page can take seconds to process, so don't block other tasks
        let raw = input.raw;
        let (title, processed_content) = tokio::task::spawn_blocking(move || {
            if is_too_deep(&html) {
                return Err(ToolError::from("The page has too many nested elements"));
            }

            // Extract main content and title using Readability
            let (title, content_html) = extract_content(&html);

            // Convert to markdown unless raw is requested
            let content = if raw {
                content_html
            } else {
                parse_html(&content_html)
            };
            Ok((title, content))
        })
        .await
        .map_err(|e| ToolError::from(format!("Failed to process the page: {}", e)))??;

        // Apply pagination
        let (final_content, is_truncated, total_length) =
            self.paginate_content(processed_content, input.start_index, input.max_length);

        // Format result
        let mut result = String::new();
        result.push_str(&format!("URL: {}\n", input.url));

        if let Some(page_title) = title {
            result.push_str(&format!("Title: {}\n", page_title.trim()));
        }

        result.push_str(&format!("Content Length: {} characters\n", total_length));

        if is_truncated {
            let start = input.start_index.unwrap_or(0);
            let end = start + final_content.chars().count();
            result.push_str(&format!(
                "Showing: characters {}-{} (truncated)\n",
                start, end
            ));
        }

        result.push_str("\n---\n\n");
        result.push_str(&final_content);

        Ok(result.into())
    }
}

/// Format an error with its causes, which say why a request failed
fn with_causes(error: &dyn std::error::Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(&format!(": {}", cause));
        source = cause.source();
    }
    message
}

/// Parse fetch output header into metadata fields
fn parse_fetch_header(output: &str) -> (Vec<(&str, &str)>, &str) {
    let mut metadata = Vec::new();
    let mut content_start = 0;

    for (i, line) in output.lines().enumerate() {
        if line == "---" {
            // Find content after the separator
            let lines: Vec<&str> = output.lines().collect();
            if i + 1 < lines.len() {
                // Calculate byte offset to content
                let header_len: usize = lines[..=i].iter().map(|l| l.len() + 1).sum();
                content_start = header_len;
            }
            break;
        }

        if let Some(colon_idx) = line.find(": ") {
            let key = &line[..colon_idx];
            let value = &line[colon_idx + 2..];
            metadata.push((key, value));
        }
    }

    let content = if content_start < output.len() {
        output[content_start..].trim_start_matches('\n')
    } else {
        ""
    };

    (metadata, content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{
        matchers::{method, path},
        Mock, MockServer, ResponseTemplate,
    };

    /// Helper to create a FetchInput with sensible defaults for testing
    fn test_input(url: impl Into<String>) -> FetchInput {
        FetchInput {
            url: url.into(),
            user_agent: "test-agent".to_string(),
            timeout_seconds: 30,
            raw: false,
            force: false,
            start_index: None,
            max_length: None,
        }
    }

    // ==================== Default and constructor tests ====================

    #[test]
    fn test_default() {
        let tool: FetchTool = Default::default();
        assert_eq!(tool.name(), "fetch");
    }

    #[test]
    fn test_tool_name() {
        let tool = FetchTool::new();
        assert_eq!(tool.name(), "fetch");
    }

    #[test]
    fn test_tool_description() {
        let tool = FetchTool::new();
        assert!(!tool.description().is_empty());
        assert!(tool.description().contains("Fetch"));
    }

    // ==================== Default value function tests ====================

    #[test]
    fn test_default_max_length() {
        assert_eq!(default_max_length(), Some(5000));
    }

    #[test]
    fn test_default_user_agent() {
        let ua = default_user_agent();
        assert!(ua.contains("mixtape"));
    }

    #[test]
    fn test_default_timeout() {
        assert_eq!(default_timeout(), 30);
    }

    // ==================== parse_fetch_header tests ====================

    #[test]
    fn test_parse_fetch_header_complete() {
        let output = "URL: https://example.com\nTitle: Test Page\nContent Length: 1000 characters\nShowing: characters 0-500 (truncated)\n\n---\n\nThis is the content.";
        let (metadata, content) = parse_fetch_header(output);

        assert_eq!(metadata.len(), 4);
        assert_eq!(metadata[0], ("URL", "https://example.com"));
        assert_eq!(metadata[1], ("Title", "Test Page"));
        assert_eq!(metadata[2], ("Content Length", "1000 characters"));
        assert_eq!(metadata[3], ("Showing", "characters 0-500 (truncated)"));
        assert!(content.contains("This is the content"));
    }

    #[test]
    fn test_parse_fetch_header_no_separator() {
        let output = "Just plain content without headers";
        let (metadata, content) = parse_fetch_header(output);

        // Without "---" separator, content_start stays at 0
        // so the entire output is returned as content
        assert!(metadata.is_empty());
        // Content is the full output when there's no "---" separator
        assert_eq!(content, output);
    }

    #[test]
    fn test_parse_fetch_header_with_metadata_no_separator() {
        // Has metadata-like content but no "---" separator
        let output = "URL: https://example.com\nTitle: Test";
        let (metadata, content) = parse_fetch_header(output);

        // Metadata is extracted even without separator
        assert_eq!(metadata.len(), 2);
        assert_eq!(metadata[0], ("URL", "https://example.com"));
        // But content includes everything since content_start=0
        assert!(content.contains("URL:"));
    }

    #[test]
    fn test_parse_fetch_header_minimal() {
        let output = "URL: https://example.com\n\n---\n\nContent";
        let (metadata, content) = parse_fetch_header(output);

        assert_eq!(metadata.len(), 1);
        assert_eq!(metadata[0], ("URL", "https://example.com"));
        assert!(content.contains("Content"));
    }

    #[test]
    fn test_parse_fetch_header_empty() {
        let output = "";
        let (metadata, content) = parse_fetch_header(output);

        assert!(metadata.is_empty());
        assert_eq!(content, "");
    }

    #[test]
    fn test_parse_fetch_header_no_content_after_separator() {
        // When "---" is the last line with no content after it
        // The implementation doesn't update content_start if there's nothing after "---"
        // so content includes everything (content_start stays 0)
        let output = "URL: https://example.com\n---";
        let (metadata, content) = parse_fetch_header(output);

        assert_eq!(metadata.len(), 1);
        // Due to implementation: content includes the whole output since content_start stays 0
        // This is a quirk - when "---" is the last line, i+1 < lines.len() is false
        assert!(content.contains("URL:"));
    }

    #[test]
    fn test_parse_fetch_header_content_after_separator() {
        // When there IS content after "---", content_start is properly set
        let output = "URL: https://example.com\n---\nBody content here";
        let (metadata, content) = parse_fetch_header(output);

        assert_eq!(metadata.len(), 1);
        assert_eq!(metadata[0], ("URL", "https://example.com"));
        // Content should be just the body, not the URL
        assert_eq!(content, "Body content here");
        assert!(!content.contains("URL:"));
    }

    // ==================== format_output_plain tests ====================

    #[test]
    fn test_format_output_plain_no_metadata() {
        let tool = FetchTool::new();
        let result: ToolResult = "Plain content without headers".into();

        let formatted = tool.format_output_plain(&result);
        assert_eq!(formatted, "Plain content without headers");
    }

    #[test]
    fn test_format_output_plain_with_metadata() {
        let tool = FetchTool::new();
        let result: ToolResult = "URL: https://example.com\nTitle: Test\nContent Length: 100 characters\n\n---\n\nContent here".into();

        let formatted = tool.format_output_plain(&result);

        // Should have separator line
        assert!(formatted.contains("─"));
        // Should have icon indicators
        assert!(
            formatted.contains("[>]") || formatted.contains("[#]") || formatted.contains("[=]")
        );
        // Should have content
        assert!(formatted.contains("Content here"));
    }

    #[test]
    fn test_format_output_plain_icons() {
        let tool = FetchTool::new();
        let result: ToolResult = "URL: https://example.com\nTitle: Test Title\nContent Length: 500 characters\nShowing: 0-100\n\n---\n\nBody".into();

        let formatted = tool.format_output_plain(&result);

        // Check icons for different metadata types
        assert!(formatted.contains("[>]")); // URL
        assert!(formatted.contains("[#]")); // Title
        assert!(formatted.contains("[=]")); // Content Length
        assert!(formatted.contains("[~]")); // Showing
    }

    // ==================== format_output_ansi tests ====================

    #[test]
    fn test_format_output_ansi_no_metadata() {
        let tool = FetchTool::new();
        let result: ToolResult = "Plain content".into();

        let formatted = tool.format_output_ansi(&result);
        assert_eq!(formatted, "Plain content");
    }

    #[test]
    fn test_format_output_ansi_with_metadata() {
        let tool = FetchTool::new();
        let result: ToolResult = "URL: https://example.com\nTitle: Test\n\n---\n\nContent".into();

        let formatted = tool.format_output_ansi(&result);

        // Should contain ANSI escape codes
        assert!(formatted.contains("\x1b["));
        // Should have dimmed separator
        assert!(formatted.contains("\x1b[2m"));
    }

    #[test]
    fn test_format_output_ansi_colors() {
        let tool = FetchTool::new();
        let result: ToolResult = "URL: https://example.com\nTitle: Test\nContent Length: 100 characters\nShowing: 0-50\n\n---\n\nBody".into();

        let formatted = tool.format_output_ansi(&result);

        // URL should be blue
        assert!(formatted.contains("\x1b[34m"));
        // Title should be bold
        assert!(formatted.contains("\x1b[1m"));
        // Content Length should be green
        assert!(formatted.contains("\x1b[32m"));
        // Showing should be cyan
        assert!(formatted.contains("\x1b[36m"));
    }

    // ==================== format_output_markdown tests ====================

    #[test]
    fn test_format_output_markdown_no_metadata() {
        let tool = FetchTool::new();
        let result: ToolResult = "Plain content".into();

        let formatted = tool.format_output_markdown(&result);
        assert_eq!(formatted, "Plain content");
    }

    #[test]
    fn test_format_output_markdown_with_title() {
        let tool = FetchTool::new();
        let result: ToolResult =
            "URL: https://example.com\nTitle: My Page Title\n\n---\n\nContent".into();

        let formatted = tool.format_output_markdown(&result);

        // Title should be a heading
        assert!(formatted.contains("## My Page Title"));
    }

    #[test]
    fn test_format_output_markdown_metadata_as_list() {
        let tool = FetchTool::new();
        let result: ToolResult =
            "URL: https://example.com\nTitle: Test\nContent Length: 500 characters\n\n---\n\nBody"
                .into();

        let formatted = tool.format_output_markdown(&result);

        // Non-title metadata should be in list format with bold keys
        assert!(formatted.contains("- **URL**: https://example.com"));
        assert!(formatted.contains("- **Content Length**: 500 characters"));
        // Title should NOT be in the list (it's a heading)
        assert!(!formatted.contains("- **Title**"));
    }

    #[test]
    fn test_format_output_markdown_separator() {
        let tool = FetchTool::new();
        let result: ToolResult = "URL: https://example.com\n\n---\n\nBody content".into();

        let formatted = tool.format_output_markdown(&result);

        // Should have horizontal rule separator
        assert!(formatted.contains("---"));
        // Should have content
        assert!(formatted.contains("Body content"));
    }

    // ==================== paginate_content edge cases ====================

    #[test]
    fn test_paginate_content_start_beyond_length() {
        let tool = FetchTool::new();
        let content = "Short".to_string();

        let (result, truncated, total) = tool.paginate_content(content, Some(100), Some(10));

        assert_eq!(result, "");
        assert!(!truncated);
        assert_eq!(total, 5);
    }

    #[test]
    fn test_paginate_content_exact_length() {
        let tool = FetchTool::new();
        let content = "12345".to_string();

        let (result, truncated, total) = tool.paginate_content(content, Some(0), Some(5));

        assert_eq!(result, "12345");
        assert!(!truncated);
        assert_eq!(total, 5);
    }

    // ==================== Integration tests ====================

    #[test]
    fn test_extract_content() {
        let html = r#"
            <html>
                <head><title>Test Page</title></head>
                <body>
                    <nav>Navigation</nav>
                    <article>
                        <h1>Main Content</h1>
                        <p>This is the article content.</p>
                    </article>
                    <footer>Footer</footer>
                </body>
            </html>
        "#;

        let (title, content) = extract_content(html);
        assert_eq!(title, Some("Test Page".to_string()));
        // The content should include the article body
        assert!(content.contains("This is the article content"));
        // Navigation and footer should be removed by readability
        assert!(!content.contains("Navigation") || content.len() < html.len());
    }

    #[test]
    fn test_paginate_content() {
        let tool = FetchTool::new();
        let content = "0123456789".to_string();

        // Full content
        let (result, truncated, total) = tool.paginate_content(content.clone(), None, None);
        assert_eq!(result, "0123456789");
        assert!(!truncated);
        assert_eq!(total, 10);

        // Paginated
        let (result, truncated, total) = tool.paginate_content(content.clone(), Some(2), Some(5));
        assert_eq!(result, "23456");
        assert!(truncated);
        assert_eq!(total, 10);

        // Last page
        let (result, truncated, total) = tool.paginate_content(content.clone(), Some(5), Some(10));
        assert_eq!(result, "56789");
        assert!(!truncated);
        assert_eq!(total, 10);
    }

    #[test]
    fn test_html_to_markdown() {
        let html = "<h1>Title</h1><p>Paragraph with <strong>bold</strong> text.</p>";
        let markdown = parse_html(html);

        assert!(markdown.contains("Title"));
        assert!(markdown.contains("Paragraph"));
        assert!(markdown.contains("bold"));
    }

    // ===== Tests with wiremock for execute() method =====

    #[tokio::test]
    async fn test_fetch_successful_html() {
        let mock_server = MockServer::start().await;

        let html_body = r#"
            <html>
                <head><title>Test Article</title></head>
                <body>
                    <article>
                        <h1>Main Heading</h1>
                        <p>This is the main content of the article.</p>
                    </article>
                </body>
            </html>
        "#;

        Mock::given(method("GET"))
            .and(path("/test"))
            .respond_with(ResponseTemplate::new(200).set_body_string(html_body))
            .mount(&mock_server)
            .await;

        let tool = FetchTool::unrestricted();
        let input = test_input(format!("{}/test", mock_server.uri()));

        let result = tool.execute(input).await.unwrap();
        let output = result.as_text();

        assert!(output.contains("URL:"));
        assert!(output.contains("Title: Test Article"));
        assert!(output.contains("main content"));
    }

    #[tokio::test]
    async fn test_fetch_404_error() {
        let mock_server = MockServer::start().await;

        Mock::given(method("GET"))
            .and(path("/notfound"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&mock_server)
            .await;

        let tool = FetchTool::unrestricted();
        let input = test_input(format!("{}/notfound", mock_server.uri()));

        let result = tool.execute(input).await;
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(err.contains("HTTP error") || err.contains("404"));
    }

    #[tokio::test]
    async fn test_fetch_timeout() {
        let mock_server = MockServer::start().await;

        Mock::given(method("GET"))
            .and(path("/slow"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(std::time::Duration::from_millis(1500))
                    .set_body_string("<html><body>Slow</body></html>"),
            )
            .mount(&mock_server)
            .await;

        let tool = FetchTool::unrestricted();
        let mut input = test_input(format!("{}/slow", mock_server.uri()));
        input.timeout_seconds = 1; // Short timeout

        let result = tool.execute(input).await;
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(err.contains("timeout") || err.contains("timed out"));
    }

    #[tokio::test]
    async fn test_fetch_raw_mode() {
        let mock_server = MockServer::start().await;

        let html_body = "<html><body><h1>Raw HTML</h1><p>Content</p></body></html>";

        Mock::given(method("GET"))
            .and(path("/raw"))
            .respond_with(ResponseTemplate::new(200).set_body_string(html_body))
            .mount(&mock_server)
            .await;

        let tool = FetchTool::unrestricted();
        let mut input = test_input(format!("{}/raw", mock_server.uri()));
        input.raw = true;

        let result = tool.execute(input).await.unwrap();
        let output = result.as_text();

        // Should contain HTML tags when in raw mode
        assert!(output.contains("<h1>") || output.contains("Raw HTML"));
    }

    #[tokio::test]
    async fn test_fetch_with_pagination() {
        let mock_server = MockServer::start().await;

        let html_body = r#"
            <html>
                <body>
                    <article>
                        <p>This is a very long article with lots of content that will be paginated.</p>
                    </article>
                </body>
            </html>
        "#;

        Mock::given(method("GET"))
            .and(path("/paginated"))
            .respond_with(ResponseTemplate::new(200).set_body_string(html_body))
            .mount(&mock_server)
            .await;

        let tool = FetchTool::unrestricted();
        let mut input = test_input(format!("{}/paginated", mock_server.uri()));
        input.start_index = Some(0);
        input.max_length = Some(50);

        let result = tool.execute(input).await.unwrap();
        let output = result.as_text();

        assert!(output.contains("Showing:") || output.contains("truncated"));
    }

    #[tokio::test]
    async fn test_fetch_invalid_url() {
        let tool = FetchTool::new();
        let input = test_input("not-a-valid-url");

        let result = tool.execute(input).await;
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(err.contains("Invalid URL") || err.contains("scheme"));
    }

    #[tokio::test]
    async fn test_fetch_disallowed_scheme() {
        let tool = FetchTool::new();
        let input = test_input("file:///etc/passwd");

        let result = tool.execute(input).await;
        assert!(result.is_err());
        // The error message may vary based on implementation
        // Just verify it fails for non-HTTP schemes
    }

    // ==================== Address restriction tests ====================

    /// A server that fails the test if it gets any request
    async fn unreachable_server() -> MockServer {
        let mock_server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200).set_body_string("secret"))
            .expect(0)
            .mount(&mock_server)
            .await;
        mock_server
    }

    #[tokio::test]
    async fn test_fetch_rejects_private_addresses() {
        let mock_server = unreachable_server().await;
        let port = mock_server.address().port();

        // The first is a literal address, the second goes through name resolution
        for host in ["127.0.0.1", "localhost"] {
            for force in [false, true] {
                let mut input = test_input(format!("http://{host}:{port}/"));
                input.force = force;

                let error = FetchTool::new().execute(input).await.unwrap_err();

                let error = error.to_string();
                assert!(error.contains("is not a public address"), "{error}");
            }
        }
    }

    /// Checks the redirect policy with a client that may connect to the first server.
    #[tokio::test]
    async fn test_redirect_to_private_address_is_not_followed() {
        let target = unreachable_server().await;
        let redirecting = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(302).insert_header("Location", target.uri()))
            .mount(&redirecting)
            .await;

        let client = Client::builder()
            .redirect(redirect_policy())
            .build()
            .unwrap();
        let error = client.get(redirecting.uri()).send().await.unwrap_err();

        assert!(with_causes(&error).contains("is not a public address"));
    }

    #[tokio::test]
    async fn test_robots_txt_uses_the_port_of_the_url() {
        let mock_server = MockServer::start().await;
        Mock::given(path("/robots.txt"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string("User-agent: *\nDisallow: /private"),
            )
            .mount(&mock_server)
            .await;

        let input = test_input(format!("{}/private/page?q=1", mock_server.uri()));
        let error = FetchTool::unrestricted().execute(input).await.unwrap_err();

        assert!(error.to_string().contains("disallowed by robots.txt"));
    }

    #[test]
    fn test_paginate_content_counts_characters() {
        let tool = FetchTool::new();

        let page = tool.paginate_content("aéé世界".to_string(), Some(2), Some(2));
        assert_eq!(page, ("é世".to_string(), true, 5));

        let page = tool.paginate_content("aéé世界".to_string(), Some(2), Some(usize::MAX));
        assert_eq!(page, ("é世界".to_string(), false, 5));
    }

    #[tokio::test]
    async fn test_fetch_rejects_large_page() {
        let mock_server = MockServer::start().await;
        for (route, size) in [("/fits", MAX_PAGE_BYTES), ("/large", MAX_PAGE_BYTES + 1)] {
            Mock::given(method("GET"))
                .and(path(route))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'x'; size]))
                .mount(&mock_server)
                .await;
        }

        let response = reqwest::get(format!("{}/fits", mock_server.uri()))
            .await
            .unwrap();
        let (text, too_large) = read_text(response, MAX_PAGE_BYTES).await.unwrap();
        assert_eq!((text.len(), too_large), (MAX_PAGE_BYTES, false));

        let error = FetchTool::unrestricted()
            .execute(test_input(format!("{}/large", mock_server.uri())))
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "The page is larger than the limit of 10 MiB"
        );
    }

    #[tokio::test]
    async fn test_large_robots_txt_is_cut() {
        let mock_server = MockServer::start().await;
        let robots = format!(
            "User-agent: *\nDisallow: /private\n{}",
            "#\n".repeat(MAX_ROBOTS_BYTES)
        );
        Mock::given(method("GET"))
            .and(path("/robots.txt"))
            .respond_with(ResponseTemplate::new(200).set_body_string(robots))
            .mount(&mock_server)
            .await;

        let mut input = test_input(format!("{}/private", mock_server.uri()));
        input.force = false;
        let error = FetchTool::unrestricted().execute(input).await.unwrap_err();
        assert!(
            error.to_string().contains("disallowed by robots.txt"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn test_fetch_rejects_deeply_nested_page() {
        let mock_server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<div>".repeat(100_000)))
            .mount(&mock_server)
            .await;

        let error = FetchTool::unrestricted()
            .execute(test_input(mock_server.uri()))
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "The page has too many nested elements");
    }
}
