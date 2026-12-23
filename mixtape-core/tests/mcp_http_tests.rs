//! Tests for the MCP client over the streamable HTTP transport

#![cfg(feature = "mcp")]

use mixtape_core::mcp::{McpClient, McpServerConfig, McpTransport};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

/// Answer the JSON-RPC messages the client sends for connect, list and call
fn respond(request: &Request) -> ResponseTemplate {
    let message: Value = request.body_json().unwrap();
    let result = match message["method"].as_str().unwrap() {
        "initialize" => json!({
            "protocolVersion": "2025-06-18",
            "serverInfo": {"name": "http-mock", "version": "1.0.0"},
            "capabilities": {"tools": {}}
        }),
        "tools/list" => json!({
            "tools": [{
                "name": "echo",
                "description": "Echo back the input",
                "inputSchema": {"type": "object"}
            }]
        }),
        "tools/call" => json!({
            "content": [{
                "type": "text",
                "text": message["params"]["arguments"]["message"]
            }]
        }),
        _ => return ResponseTemplate::new(202),
    };
    ResponseTemplate::new(200).set_body_json(json!({
        "jsonrpc": "2.0",
        "id": message["id"],
        "result": result
    }))
}

fn client(url: String) -> McpClient {
    McpClient::new(McpServerConfig::new(
        "http-mock",
        McpTransport::http(url).header("X-Api-Key", "secret"),
    ))
    .unwrap()
}

async fn mount_mcp(server: &MockServer) {
    // Requests without the configured header get wiremock's default 404
    Mock::given(method("POST"))
        .and(path("/mcp"))
        .and(header("X-Api-Key", "secret"))
        .respond_with(respond)
        .mount(server)
        .await;
}

#[tokio::test]
async fn http_round_trip_sends_configured_headers() {
    let server = MockServer::start().await;
    mount_mcp(&server).await;
    let client = client(format!("{}/mcp", server.uri()));

    let tools = client.list_tools().await.unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "echo");

    let result = client
        .call_tool("echo".to_string(), json!({"message": "hello"}))
        .await
        .unwrap();
    assert_eq!(
        result,
        json!({"content": [{"type": "text", "text": "hello"}]})
    );
}

#[tokio::test]
async fn same_origin_redirect_is_followed() {
    let server = MockServer::start().await;
    mount_mcp(&server).await;
    Mock::given(path("/old"))
        .respond_with(ResponseTemplate::new(307).insert_header("Location", "/mcp"))
        .mount(&server)
        .await;

    let tools = client(format!("{}/old", server.uri()))
        .list_tools()
        .await
        .unwrap();
    assert_eq!(tools.len(), 1);
}

#[tokio::test]
async fn cross_origin_redirect_does_not_leak_headers() {
    let other = MockServer::start().await;
    mount_mcp(&other).await;
    let server = MockServer::start().await;
    Mock::given(path("/mcp"))
        .respond_with(
            ResponseTemplate::new(307).insert_header("Location", format!("{}/mcp", other.uri())),
        )
        .mount(&server)
        .await;

    let result = client(format!("{}/mcp", server.uri())).connect().await;

    assert!(result.is_err());
    assert!(other.received_requests().await.unwrap().is_empty());
}

/// reqwest builds without TLS unless a feature enables it, and then rejects
/// every https URL. Check that the client really starts a TLS handshake.
#[tokio::test]
async fn https_url_starts_tls_handshake() {
    const TLS_HANDSHAKE_RECORD: u8 = 0x16;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let client = client(format!("https://127.0.0.1:{port}/mcp"));

    let first_byte = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        stream.read_u8().await.unwrap()
    };
    let (byte, result) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(first_byte, client.connect())
    })
    .await
    .expect("client never opened a TLS connection");

    assert_eq!(byte, TLS_HANDSHAKE_RECORD);
    assert!(result.is_err());
}
