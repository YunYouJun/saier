//! Headless stdio JSON-RPC 2.0 MCP server for **云打样 (YunMerch)**.
//!
//! Strictly depends only on `saier-merch-{core,render,ffi}` so external AI agents can inspect
//! templates, mutate merch designs, run preflight checks, export print sheets/3D mockups/SVG,
//! and save/load `.saiermerch` project archives without linking the heavy painting engine.

use std::fs;
use std::io::{BufRead, Write};
use std::path::Path;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use saier_merch_core::artwork::print_template_pixel_size;
use saier_merch_core::export::ExportKind;
use saier_merch_core::template::builtin_print_templates;
use saier_merch_ffi::controller::MerchController;
use saier_merch_render::StageViewMode;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: String,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Serialize)]
struct JsonRpcError {
    code: i64,
    message: String,
}

/// Stateful headless MCP server wrapping a single [`MerchController`].
pub struct MerchMcpServer {
    ctrl: MerchController,
}

impl Default for MerchMcpServer {
    fn default() -> Self {
        Self::new()
    }
}

impl MerchMcpServer {
    #[must_use]
    pub fn new() -> Self {
        Self {
            ctrl: MerchController::new(),
        }
    }

    /// Process a single newline-delimited JSON-RPC 2.0 message line.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }
        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(err) => {
                let resp = JsonRpcResponse {
                    jsonrpc: "2.0",
                    id: Value::Null,
                    result: None,
                    error: Some(JsonRpcError {
                        code: -32700,
                        message: format!("Parse error: {err}"),
                    }),
                };
                return serde_json::to_string(&resp).ok();
            }
        };

        let id = req.id?;
        let resp = self.handle_request(id, &req.method, req.params);
        serde_json::to_string(&resp).ok()
    }

    fn handle_request(&mut self, id: Value, method: &str, params: Value) -> JsonRpcResponse {
        match method {
            "initialize" => JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: Some(json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "saier-merch-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                })),
                error: None,
            },
            "ping" => JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: Some(json!({})),
                error: None,
            },
            "tools/list" => JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: Some(json!({ "tools": tool_definitions() })),
                error: None,
            },
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let result = match self.call_tool(name, args) {
                    Ok(val) => json!({
                        "content": [
                            { "type": "text", "text": serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string()) }
                        ],
                        "isError": false
                    }),
                    Err(msg) => json!({
                        "content": [
                            { "type": "text", "text": msg }
                        ],
                        "isError": true
                    }),
                };
                JsonRpcResponse {
                    jsonrpc: "2.0",
                    id,
                    result: Some(result),
                    error: None,
                }
            }
            _ => JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: None,
                error: Some(JsonRpcError {
                    code: -32601,
                    message: format!("Method not found: {method}"),
                }),
            },
        }
    }

    fn current_state_value(&self) -> Value {
        serde_json::from_str(&self.ctrl.state_json()).unwrap_or_else(|_| json!({}))
    }

    fn call_tool(&mut self, name: &str, args: Value) -> Result<Value, String> {
        match name {
            "merch_get_state" => Ok(self.current_state_value()),
            "merch_list_templates" => {
                let templates = builtin_print_templates();
                serde_json::to_value(templates).map_err(|e| e.to_string())
            }
            "merch_dispatch" => {
                if let Some(cmd) = args.get("command") {
                    let s = serde_json::to_string(cmd).map_err(|e| e.to_string())?;
                    self.ctrl.dispatch_command(&s)?;
                } else if let Some(list) = args.get("commands").and_then(Value::as_array) {
                    for cmd in list {
                        let s = serde_json::to_string(cmd).map_err(|e| e.to_string())?;
                        self.ctrl.dispatch_command(&s)?;
                    }
                } else {
                    return Err("Provide `command` (object) or `commands` (array)".to_owned());
                }
                Ok(self.current_state_value())
            }
            "merch_import_png" => {
                let display_name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("artwork.png")
                    .to_owned();
                let bytes = if let Some(path) = args.get("path").and_then(Value::as_str) {
                    fs::read(path).map_err(|e| format!("Failed to read {path}: {e}"))?
                } else if let Some(b64) = args.get("base64_png").and_then(Value::as_str) {
                    BASE64
                        .decode(b64.trim())
                        .map_err(|e| format!("Invalid base64_png: {e}"))?
                } else {
                    return Err("Provide `path` or `base64_png`".to_owned());
                };
                self.ctrl.import_png_bytes(&bytes, display_name)?;
                Ok(self.current_state_value())
            }
            "merch_export_png" => {
                let kind_str = args.get("kind").and_then(Value::as_str).unwrap_or("print");
                let output_path = args
                    .get("output_path")
                    .and_then(Value::as_str)
                    .ok_or("Missing `output_path`")?;
                let req_w = args
                    .get("width")
                    .and_then(Value::as_u64)
                    .map(|v| v.clamp(16, 8192) as u32);
                let req_h = args
                    .get("height")
                    .and_then(Value::as_u64)
                    .map(|v| v.clamp(16, 8192) as u32);

                let (bytes, out_w, out_h) = match kind_str {
                    "print" | "trim" | "proof" => {
                        let kind = match kind_str {
                            "print" => ExportKind::Print,
                            "trim" => ExportKind::Trim,
                            _ => ExportKind::Proof,
                        };
                        let png = self.ctrl.export_sheet_png(kind)?;
                        let state = self.current_state_value();
                        let px = state
                            .get("pixelSize")
                            .and_then(Value::as_array)
                            .and_then(|arr| {
                                Some((arr.first()?.as_u64()? as u32, arr.get(1)?.as_u64()? as u32))
                            })
                            .unwrap_or_else(|| {
                                let t = builtin_print_templates();
                                let [w, h] = print_template_pixel_size(&t[0].spec);
                                (w, h)
                            });
                        (png, px.0, px.1)
                    }
                    "flat" | "showcase" | "mockup3d" | "booth" | "compare" | "motion" => {
                        let mode = match kind_str {
                            "flat" => StageViewMode::Flat,
                            "showcase" => StageViewMode::Showcase,
                            "mockup3d" => StageViewMode::Mockup3d,
                            "booth" => StageViewMode::Booth,
                            "compare" => StageViewMode::Compare,
                            _ => StageViewMode::Motion,
                        };
                        let w = req_w.unwrap_or(1024);
                        let h = req_h.unwrap_or(1024);
                        let png = self.ctrl.export_stage_png(mode, w, h)?;
                        (png, w, h)
                    }
                    other => {
                        return Err(format!(
                            "Unsupported export kind `{other}`. Use print|trim|proof|flat|showcase|mockup3d|booth|compare|motion"
                        ));
                    }
                };
                write_file_bytes(output_path, &bytes)?;
                Ok(json!({
                    "output_path": output_path,
                    "bytes": bytes.len(),
                    "width": out_w,
                    "height": out_h,
                    "kind": kind_str,
                }))
            }
            "merch_export_svg" => {
                let output_path = args
                    .get("output_path")
                    .and_then(Value::as_str)
                    .ok_or("Missing `output_path`")?;
                let svg = self.ctrl.export_guide_svg();
                write_file_bytes(output_path, svg.as_bytes())?;
                Ok(json!({
                    "output_path": output_path,
                    "bytes": svg.len(),
                }))
            }
            "merch_project_save" => {
                let output_path = args
                    .get("output_path")
                    .and_then(Value::as_str)
                    .ok_or("Missing `output_path`")?;
                let bytes = self.ctrl.save_project_bytes()?;
                write_file_bytes(output_path, &bytes)?;
                Ok(json!({
                    "output_path": output_path,
                    "bytes": bytes.len(),
                }))
            }
            "merch_project_load" => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or("Missing `path`")?;
                let bytes = fs::read(path).map_err(|e| format!("Failed to read {path}: {e}"))?;
                self.ctrl.load_project_bytes(&bytes)?;
                Ok(self.current_state_value())
            }
            other => Err(format!("Unknown tool: {other}")),
        }
    }
}

fn write_file_bytes(output_path: &str, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = Path::new(output_path).parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create parent directory: {e}"))?;
        }
    }
    fs::write(output_path, bytes).map_err(|e| format!("Failed to write {output_path}: {e}"))
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "merch_get_state",
            "description": "Return the current YunMerch (云打样) state snapshot including template spec, craft styling, view mode, and preflight report.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "merch_list_templates",
            "description": "List all built-in print templates (badges, acrylic standees/keychains, paper goods, books) including catalog family/tag metadata.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "merch_dispatch",
            "description": "Execute one `command` object or a batch `commands` array against the merch engine (select_template, set_view_mode, set_styling, set_transform, fit_artwork, set_poster, set_compare, set_motion, update_spec, toggle_guide, set_die_cut, set_soft_proof, set_theme, undo, redo).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "command": { "type": "object" },
                    "commands": { "type": "array", "items": { "type": "object" } }
                }
            }
        }),
        json!({
            "name": "merch_import_png",
            "description": "Import a PNG artwork from a local `path` or `base64_png` string.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "base64_png": { "type": "string" },
                    "name": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "merch_export_png",
            "description": "Export print/trim/proof sheet PNG or offscreen rendered stage PNG (flat, showcase, mockup3d, booth, compare, motion) to `output_path`.",
            "inputSchema": {
                "type": "object",
                "required": ["output_path"],
                "properties": {
                    "kind": { "type": "string", "default": "print" },
                    "output_path": { "type": "string" },
                    "width": { "type": "integer" },
                    "height": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "merch_export_svg",
            "description": "Export template guide and die-cut SVG to `output_path`.",
            "inputSchema": {
                "type": "object",
                "required": ["output_path"],
                "properties": {
                    "output_path": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "merch_project_save",
            "description": "Save the current design and artwork as a `.saiermerch` ZIP archive at `output_path`.",
            "inputSchema": {
                "type": "object",
                "required": ["output_path"],
                "properties": {
                    "output_path": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "merch_project_load",
            "description": "Load a `.saiermerch` ZIP archive from `path`.",
            "inputSchema": {
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": { "type": "string" }
                }
            }
        }),
    ]
}

/// Run the synchronous newline-delimited JSON-RPC 2.0 loop over `reader` / `writer`.
pub fn serve_stdio<R: BufRead, W: Write>(reader: R, mut writer: W) -> std::io::Result<()> {
    let mut server = MerchMcpServer::new();
    for line_res in reader.lines() {
        let line = line_res?;
        if let Some(reply) = server.handle_line(&line) {
            writer.write_all(reply.as_bytes())?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
    }
    Ok(())
}
