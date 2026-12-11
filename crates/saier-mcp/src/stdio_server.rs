use std::io::{BufRead, Write};

use serde::{Deserialize, Serialize};

use crate::router::McpToolRouter;

#[derive(Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: String,
    id: Option<serde_json::Value>,
    method: String,
    #[serde(default)]
    params: serde_json::Value,
}

#[derive(Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Serialize)]
struct JsonRpcError {
    code: i64,
    message: String,
}

/// Runs a synchronous newline-delimited JSON-RPC 2.0 MCP server over `reader` / `writer`.
pub fn serve_stdio<R: BufRead, W: Write>(
    router: &mut McpToolRouter,
    reader: R,
    writer: W,
) -> std::io::Result<()> {
    serve_stdio_with_version(router, env!("CARGO_PKG_VERSION"), reader, writer)
}

/// Runs the stdio server using the embedding application's version in the initialize response.
pub fn serve_stdio_with_version<R: BufRead, W: Write>(
    router: &mut McpToolRouter,
    server_version: &str,
    reader: R,
    mut writer: W,
) -> std::io::Result<()> {
    for line_res in reader.lines() {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(err) => {
                let resp = JsonRpcResponse {
                    jsonrpc: "2.0",
                    id: serde_json::Value::Null,
                    result: None,
                    error: Some(JsonRpcError {
                        code: -32700,
                        message: format!("Parse error: {err}"),
                    }),
                };
                write_response(&mut writer, &resp)?;
                continue;
            }
        };

        // Notifications do not have an id and expect no reply.
        let Some(id) = req.id else {
            continue;
        };

        let resp = handle_request(router, server_version, id, &req.method, req.params);
        write_response(&mut writer, &resp)?;
    }
    Ok(())
}

fn handle_request(
    router: &mut McpToolRouter,
    server_version: &str,
    id: serde_json::Value,
    method: &str,
    params: serde_json::Value,
) -> JsonRpcResponse {
    match method {
        "initialize" => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(serde_json::json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "saier-mcp",
                    "version": server_version
                }
            })),
            error: None,
        },
        "ping" => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(serde_json::json!({})),
            error: None,
        },
        "tools/list" => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(serde_json::json!({
                "tools": McpToolRouter::tool_definitions()
            })),
            error: None,
        },
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned();
            let mut arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| serde_json::json!({}));

            // Automatically embed PNG base64 for MCP image responses on canvas_capture_view
            // and recording_export(kind = "trajectory_replay_frame").
            let embed_image = name == "canvas_capture_view"
                || (name == "recording_export"
                    && arguments.get("kind").and_then(|v| v.as_str())
                        == Some("trajectory_replay_frame"));
            if name == "canvas_capture_view" {
                if let Some(obj) = arguments.as_object_mut() {
                    obj.insert(
                        "include_png_base64".to_owned(),
                        serde_json::Value::Bool(true),
                    );
                }
            } else if embed_image {
                if let Some(obj) = arguments.as_object_mut() {
                    if !obj.contains_key("include_png_base64") {
                        obj.insert(
                            "include_png_base64".to_owned(),
                            serde_json::Value::Bool(true),
                        );
                    }
                }
            }

            match router.dispatch(&name, arguments) {
                Ok(mut val) => {
                    let mut content = Vec::new();
                    if embed_image {
                        if let Some(b64) = val
                            .as_object_mut()
                            .and_then(|o| o.remove("png_base64"))
                            .and_then(|v| v.as_str().map(str::to_owned))
                        {
                            content.push(serde_json::json!({
                                "type": "image",
                                "data": b64,
                                "mimeType": "image/png"
                            }));
                        }
                    }
                    content.push(serde_json::json!({
                        "type": "text",
                        "text": serde_json::to_string(&val).unwrap_or_default()
                    }));

                    JsonRpcResponse {
                        jsonrpc: "2.0",
                        id,
                        result: Some(serde_json::json!({
                            "content": content,
                            "isError": false
                        })),
                        error: None,
                    }
                }
                Err(err) => JsonRpcResponse {
                    jsonrpc: "2.0",
                    id,
                    result: Some(serde_json::json!({
                        "content": [{
                            "type": "text",
                            "text": err.to_string()
                        }],
                        "isError": true
                    })),
                    error: None,
                },
            }
        }
        other => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(JsonRpcError {
                code: -32601,
                message: format!("Method not found: {other}"),
            }),
        },
    }
}

fn write_response<W: Write>(writer: &mut W, resp: &JsonRpcResponse) -> std::io::Result<()> {
    serde_json::to_writer(&mut *writer, resp)?;
    writer.write_all(b"\n")?;
    writer.flush()
}
