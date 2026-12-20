//! Minimal Model Context Protocol (MCP) server for Beacon.
//!
//! The server speaks newline-delimited JSON-RPC 2.0 over stdio and exposes the
//! tool catalog from `beacon-ai`. Tool calls execute against a single `Editor`
//! session, so agents use the same validated command layer as the desktop UI.
//!
//! Run `beacon-mcp [project.json]`, or set `BEACON_PROJECT`, to open a project.
//! With no project the server starts an empty in-memory project.

#![forbid(unsafe_code)]

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use beacon_ai::{
    AiError, MCP_PROTOCOL_VERSIONS, ToolResponse, execute_tool, project_snapshot, tool_catalog,
};
use beacon_command::{COMMAND_NAMES, Editor};
use beacon_project::{Project, ProjectError};
use serde_json::{Value, json};

const PROJECT_RESOURCE: &str = "beacon://project";
const TIMELINE_RESOURCE: &str = "beacon://timeline";
const MEDIA_RESOURCE: &str = "beacon://media";
const COMMANDS_RESOURCE: &str = "beacon://commands";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const INTERNAL_ERROR: i64 = -32603;

/// Errors that prevent an MCP server session from starting.
#[derive(Debug, thiserror::Error)]
pub enum McpError {
    /// The project file could not be loaded.
    #[error(transparent)]
    Project(#[from] ProjectError),
}

/// An MCP server bound to one Beacon editor session.
pub struct McpServer {
    editor: Editor,
    project_path: Option<PathBuf>,
}

impl McpServer {
    /// Creates a server around an in-memory project.
    #[must_use]
    pub fn new(project: Project) -> Self {
        Self {
            editor: Editor::new(project),
            project_path: None,
        }
    }

    /// Opens a project file and creates a server around it.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, McpError> {
        let path = path.as_ref();
        let project = Project::load(path)?;
        Ok(Self {
            editor: Editor::new(project),
            project_path: Some(path.to_path_buf()),
        })
    }

    /// Returns the editor session used by tool calls.
    #[must_use]
    pub const fn editor(&self) -> &Editor {
        &self.editor
    }

    /// Returns the project file this session was opened from, when known.
    #[must_use]
    pub fn project_path(&self) -> Option<&Path> {
        self.project_path.as_deref()
    }

    /// Handles one newline-delimited JSON-RPC message.
    ///
    /// Notifications return `None`. Requests return a serialized JSON-RPC
    /// response.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(request) => self.handle_message(&request),
            Err(error) => Some(error_response(
                Value::Null,
                PARSE_ERROR,
                format!("Parse error: {error}"),
            )),
        }
    }

    fn handle_message(&mut self, request: &Value) -> Option<String> {
        if !request.is_object() {
            return Some(error_response(
                Value::Null,
                INVALID_REQUEST,
                "Invalid request: expected an object".to_owned(),
            ));
        }
        let id = request.get("id").cloned();
        let is_notification = id.is_none();
        let Some(method) = request.get("method").and_then(Value::as_str) else {
            return if is_notification {
                None
            } else {
                Some(error_response(
                    id.unwrap_or(Value::Null),
                    INVALID_REQUEST,
                    "Invalid request: missing method".to_owned(),
                ))
            };
        };
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let outcome = match method {
            "initialize" => Ok(initialize_result(&params)),
            "notifications/initialized" | "notifications/cancelled" => return None,
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_catalog() })),
            "tools/call" => self.call_tool(&params),
            "resources/list" => Ok(json!({ "resources": resource_catalog() })),
            "resources/read" => self.read_resource(&params),
            "shutdown" => Ok(Value::Null),
            _ => Err(RpcError::method_not_found(method)),
        };
        match outcome {
            Ok(result) => {
                if is_notification {
                    None
                } else {
                    Some(success_response(id.unwrap_or(Value::Null), result))
                }
            },
            Err(error) => {
                if is_notification {
                    None
                } else {
                    Some(error_response(
                        id.unwrap_or(Value::Null),
                        error.code,
                        error.message,
                    ))
                }
            },
        }
    }

    fn call_tool(&mut self, params: &Value) -> Result<Value, RpcError> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::invalid_params("missing tool `name`"))?;
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if !arguments.is_object() {
            return Err(RpcError::invalid_params(
                "tool `arguments` must be an object",
            ));
        }
        let response = match execute_tool(&mut self.editor, name, &arguments) {
            Ok(response) => response,
            Err(AiError::UnknownTool(tool)) => {
                return Err(RpcError::invalid_params(format!("unknown tool {tool:?}")));
            },
            Err(error) => ToolResponse::error(error.to_string()),
        };
        if !response.is_error
            && matches!(name, "beacon_open_project" | "beacon_save_project")
            && let Some(path) = arguments.get("path").and_then(Value::as_str)
        {
            self.project_path = Some(PathBuf::from(path));
        }
        serde_json::to_value(response).map_err(|error| RpcError::internal(error.to_string()))
    }

    fn read_resource(&self, params: &Value) -> Result<Value, RpcError> {
        let uri = params
            .get("uri")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::invalid_params("missing resource `uri`"))?;
        let snapshot = match uri {
            PROJECT_RESOURCE => project_snapshot(self.editor.project()),
            TIMELINE_RESOURCE => {
                let project = project_snapshot(self.editor.project());
                json!({
                    "duration": project["duration"],
                    "in_point": project["in_point"],
                    "out_point": project["out_point"],
                    "work_range": project["work_range"],
                    "tracks": project["tracks"],
                    "markers": project["markers"]
                })
            },
            MEDIA_RESOURCE => {
                let project = project_snapshot(self.editor.project());
                json!({ "media": project["media"] })
            },
            COMMANDS_RESOURCE => json!({ "commands": COMMAND_NAMES }),
            _ => {
                return Err(RpcError::invalid_params(format!(
                    "unknown resource {uri:?}"
                )));
            },
        };
        let text = serde_json::to_string_pretty(&snapshot)
            .map_err(|error| RpcError::internal(error.to_string()))?;
        Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": "application/json",
                "text": text
            }]
        }))
    }
}

/// Returns the read-only resources advertised by the server.
fn resource_catalog() -> Value {
    json!([
        {
            "uri": PROJECT_RESOURCE,
            "name": "Project snapshot",
            "description": "Settings, duration, work range, tracks, clips, transitions, effects, and media.",
            "mimeType": "application/json"
        },
        {
            "uri": TIMELINE_RESOURCE,
            "name": "Timeline",
            "description": "Track and clip structure plus in/out points, without media metadata.",
            "mimeType": "application/json"
        },
        {
            "uri": MEDIA_RESOURCE,
            "name": "Media library",
            "description": "Imported media assets and their metadata.",
            "mimeType": "application/json"
        },
        {
            "uri": COMMANDS_RESOURCE,
            "name": "Command names",
            "description": "Structured editing commands accepted by beacon_execute_command and beacon_execute_commands.",
            "mimeType": "application/json"
        }
    ])
}

/// Runs the MCP server over stdin/stdout until EOF.
pub fn run_stdio(mut server: McpServer) -> io::Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if let Some(response) = server.handle_line(&line) {
            writeln!(stdout, "{response}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

fn initialize_result(params: &Value) -> Value {
    let requested = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or(MCP_PROTOCOL_VERSIONS[0]);
    let protocol_version = if MCP_PROTOCOL_VERSIONS.contains(&requested) {
        requested
    } else {
        MCP_PROTOCOL_VERSIONS[0]
    };
    json!({
        "protocolVersion": protocol_version,
        "capabilities": {
            "tools": {
                "listChanged": false
            },
            "resources": {
                "subscribe": false,
                "listChanged": false
            }
        },
        "serverInfo": {
            "name": "beacon",
            "version": env!("CARGO_PKG_VERSION")
        },
        "instructions": "Use beacon_get_project or the beacon://project resource to inspect state, beacon_list_commands before editing, beacon_validate_command or beacon_validate_commands to preview edits without changing the project, beacon_execute_command or beacon_execute_commands to apply them, beacon_get_history to inspect labelled undo/redo entries, beacon_undo/beacon_redo to navigate history, and beacon_save_project to persist changes."
    })
}

fn success_response(id: Value, result: Value) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
    .to_string()
}

fn error_response(id: Value, code: i64, message: String) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
    .to_string()
}

struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(INVALID_PARAMS, message)
    }

    fn method_not_found(method: &str) -> Self {
        Self::new(METHOD_NOT_FOUND, format!("Method not found: {method}"))
    }

    fn internal(message: impl Into<String>) -> Self {
        Self::new(INTERNAL_ERROR, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beacon_core::{AssetId, Frame};
    use beacon_media::{MediaAsset, MediaKind};
    use beacon_project::ProjectSettings;

    fn server() -> (McpServer, AssetId) {
        let mut project = Project::new("MCP", ProjectSettings::default()).expect("project");
        let asset = MediaAsset::new(
            AssetId::new(),
            "clip.mp4",
            "media/clip.mp4",
            MediaKind::Video,
        )
        .expect("asset")
        .with_duration(Frame::new(300));
        let asset_id = asset.id();
        project.add_asset(asset).expect("asset");
        (McpServer::new(project), asset_id)
    }

    fn call(server: &mut McpServer, message: Value) -> Value {
        let response = server.handle_line(&message.to_string()).expect("response");
        serde_json::from_str(&response).expect("json response")
    }

    #[test]
    fn initialize_negotiates_a_supported_protocol() {
        let (mut server, _) = server();
        let response = call(
            &mut server,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2025-06-18" }
            }),
        );
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], 1);
        assert_eq!(response["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(
            response["result"]["capabilities"]["tools"]["listChanged"],
            false
        );
        assert_eq!(
            response["result"]["capabilities"]["resources"]["subscribe"],
            false
        );
        assert_eq!(response["result"]["serverInfo"]["name"], "beacon");
    }

    #[test]
    fn tools_list_contains_project_tools() {
        let (mut server, _) = server();
        let response = call(
            &mut server,
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        );
        let tools = response["result"]["tools"].as_array().expect("tools array");
        assert_eq!(tools.len(), tool_catalog().len());
        assert!(tools[0].get("inputSchema").is_some());
        assert!(tools[0].get("input_schema").is_none());
        assert!(
            tools
                .iter()
                .any(|tool| tool["name"] == "beacon_save_project")
        );
        assert!(tools.iter().any(|tool| tool["name"] == "beacon_undo"));
        assert!(
            tools
                .iter()
                .any(|tool| tool["name"] == "beacon_validate_command")
        );
        assert!(
            tools
                .iter()
                .any(|tool| tool["name"] == "beacon_execute_commands")
        );
        assert!(
            tools
                .iter()
                .any(|tool| tool["name"] == "beacon_get_history")
        );
        assert!(
            tools
                .iter()
                .any(|tool| tool["name"] == "beacon_list_effects")
        );
    }

    #[test]
    fn resources_list_and_read_project_state() {
        let (mut server, _) = server();
        let response = call(
            &mut server,
            json!({ "jsonrpc": "2.0", "id": 8, "method": "resources/list" }),
        );
        let resources = response["result"]["resources"]
            .as_array()
            .expect("resources array");
        assert_eq!(resources.len(), 4);
        assert!(
            resources
                .iter()
                .any(|resource| resource["uri"] == PROJECT_RESOURCE)
        );

        let response = call(
            &mut server,
            json!({
                "jsonrpc": "2.0",
                "id": 9,
                "method": "resources/read",
                "params": { "uri": PROJECT_RESOURCE }
            }),
        );
        let text = response["result"]["contents"][0]["text"]
            .as_str()
            .expect("resource text");
        let snapshot: Value = serde_json::from_str(text).expect("snapshot json");
        assert_eq!(snapshot["name"], "MCP");
        assert_eq!(snapshot["tracks"].as_array().expect("tracks").len(), 2);

        let response = call(
            &mut server,
            json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "resources/read",
                "params": { "uri": "beacon://missing" }
            }),
        );
        assert_eq!(response["error"]["code"], INVALID_PARAMS);
    }

    #[test]
    fn tool_calls_execute_commands() {
        let (mut server, asset_id) = server();
        let track = server.editor().project().timeline().tracks()[0].id();
        let response = call(
            &mut server,
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "beacon_execute_command",
                    "arguments": {
                        "command": {
                            "command": "add_clip",
                            "track_id": track,
                            "asset_id": asset_id,
                            "name": "MCP clip",
                            "start": 0,
                            "duration": 60,
                            "source_start": 0
                        }
                    }
                }
            }),
        );
        assert_eq!(response["result"]["isError"], false);
        assert_eq!(
            server.editor().project().timeline().duration(),
            Frame::new(60)
        );
    }

    #[test]
    fn tool_calls_execute_command_groups_atomically() {
        let (mut server, asset_id) = server();
        let track = server.editor().project().timeline().tracks()[0].id();
        let response = call(
            &mut server,
            json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "beacon_execute_commands",
                    "arguments": {
                        "commands": [
                            {
                                "command": "add_clip",
                                "track_id": track,
                                "asset_id": asset_id,
                                "name": "first",
                                "start": 0,
                                "duration": 30,
                                "source_start": 0
                            },
                            {
                                "command": "add_clip",
                                "track_id": track,
                                "asset_id": asset_id,
                                "name": "second",
                                "start": 30,
                                "duration": 30,
                                "source_start": 30
                            }
                        ]
                    }
                }
            }),
        );
        assert_eq!(response["result"]["isError"], false);
        assert_eq!(server.editor().undo_depth(), 1);
        assert_eq!(
            server.editor().project().timeline().duration(),
            Frame::new(60)
        );

        let history = call(
            &mut server,
            json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {
                    "name": "beacon_get_history",
                    "arguments": {}
                }
            }),
        );
        let text = history["result"]["content"][0]["text"]
            .as_str()
            .expect("history text");
        assert!(text.contains("Applied 2 commands"));
    }

    #[test]
    fn tool_errors_are_returned_as_tool_results() {
        let (mut server, _) = server();
        let response = call(
            &mut server,
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "beacon_execute_command",
                    "arguments": {}
                }
            }),
        );
        assert_eq!(response["result"]["isError"], true);
        assert!(response.get("error").is_none());
    }

    #[test]
    fn notifications_do_not_emit_responses() {
        let (mut server, _) = server();
        assert!(
            server
                .handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
                .is_none()
        );
        assert!(
            server
                .handle_line(r#"{"jsonrpc":"2.0","method":"unknown/notification"}"#)
                .is_none()
        );
    }

    #[test]
    fn malformed_json_returns_a_parse_error() {
        let (mut server, _) = server();
        let response: Value =
            serde_json::from_str(&server.handle_line("{").expect("response")).expect("json");
        assert_eq!(response["error"]["code"], PARSE_ERROR);
    }

    #[test]
    fn unknown_methods_return_jsonrpc_errors() {
        let (mut server, _) = server();
        let response = call(
            &mut server,
            json!({ "jsonrpc": "2.0", "id": 5, "method": "unknown/method" }),
        );
        assert_eq!(response["error"]["code"], METHOD_NOT_FOUND);
    }

    #[test]
    fn mcp_can_save_and_open_projects() {
        let dir = std::env::temp_dir().join(format!(
            "beacon-mcp-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let path = dir.join("project.json");
        let path_string = path.to_string_lossy().into_owned();
        let (mut server, _) = server();
        let response = call(
            &mut server,
            json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {
                    "name": "beacon_save_project",
                    "arguments": { "path": path_string }
                }
            }),
        );
        assert_eq!(response["result"]["isError"], false);
        assert_eq!(server.project_path(), Some(path.as_path()));

        let reopened = McpServer::open(&path).expect("open project");
        assert_eq!(reopened.editor().project().name(), "MCP");
        let _ = std::fs::remove_dir_all(dir);
    }
}
