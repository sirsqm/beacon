//! MCP-ready tool catalog and command bridge.
//!
//! This crate does not run an AI model or a network server. It defines the
//! stable, serializable surface that an MCP server can expose: read-only project
//! inspection, command discovery, and structured command execution.

#![forbid(unsafe_code)]

use beacon_command::{COMMAND_NAMES, Command, CommandError, Editor};
use beacon_project::Project;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

/// MCP protocol revisions this bridge is designed to negotiate.
pub const MCP_PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// Server identity advertised to MCP clients.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    /// Server name.
    pub name: String,
    /// Server version.
    pub version: String,
}

impl Default for ServerInfo {
    fn default() -> Self {
        Self {
            name: "beacon".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        }
    }
}

/// One tool exposed to an MCP client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolDescriptor {
    /// Stable tool name.
    pub name: String,
    /// Description shown to the model.
    pub description: String,
    /// JSON Schema for the tool arguments.
    pub input_schema: Value,
}

/// A text item in an MCP tool result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolContent {
    /// MCP content type, currently always `text`.
    #[serde(rename = "type")]
    pub content_type: String,
    /// Text payload.
    pub text: String,
}

/// A tool result in the shape expected by MCP clients.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolResponse {
    /// Result content items.
    pub content: Vec<ToolContent>,
    /// Whether the tool call failed.
    #[serde(rename = "isError")]
    pub is_error: bool,
}

impl ToolResponse {
    /// Creates a successful text response.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![ToolContent {
                content_type: "text".to_owned(),
                text: text.into(),
            }],
            is_error: false,
        }
    }

    /// Creates an error response.
    #[must_use]
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            content: vec![ToolContent {
                content_type: "text".to_owned(),
                text: text.into(),
            }],
            is_error: true,
        }
    }
}

/// Errors produced by the command bridge.
#[derive(Debug, Error)]
pub enum AiError {
    /// The requested tool does not exist.
    #[error("unknown tool {0:?}")]
    UnknownTool(String),
    /// Tool arguments are missing or malformed.
    #[error("invalid arguments for tool {tool}: {message}")]
    InvalidArguments {
        /// Tool name.
        tool: String,
        /// Explanation.
        message: String,
    },
    /// A command failed to apply.
    #[error(transparent)]
    Command(#[from] CommandError),
    /// JSON serialization failed.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// Returns the MCP tool catalog.
#[must_use]
pub fn tool_catalog() -> Vec<ToolDescriptor> {
    vec![
        ToolDescriptor {
            name: "beacon_get_project".to_owned(),
            description:
                "Return a read-only snapshot of the current project, tracks, clips, and media."
                    .to_owned(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDescriptor {
            name: "beacon_list_commands".to_owned(),
            description: "List every structured editing command supported by Beacon.".to_owned(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDescriptor {
            name: "beacon_execute_command".to_owned(),
            description: "Apply one structured editing command and return its result. \
                          Commands are undoable and validated before mutation."
                .to_owned(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "command": {
                        "type": "object",
                        "description": "A Beacon command object.",
                        "required": ["command"],
                        "properties": {
                            "command": {
                                "type": "string",
                                "enum": COMMAND_NAMES
                            }
                        },
                        "additionalProperties": true
                    }
                },
                "required": ["command"],
                "additionalProperties": false
            }),
        },
    ]
}

/// Returns the MCP server manifest for discovery.
#[must_use]
pub fn server_manifest() -> Value {
    let server = ServerInfo::default();
    json!({
        "name": server.name,
        "version": server.version,
        "protocol_versions": MCP_PROTOCOL_VERSIONS,
        "tools": tool_catalog()
    })
}

/// Executes a tool call against an editor session.
pub fn execute_tool(
    editor: &mut Editor,
    name: &str,
    arguments: &Value,
) -> Result<ToolResponse, AiError> {
    match name {
        "beacon_get_project" => {
            let snapshot = project_snapshot(editor.project());
            Ok(ToolResponse::text(serde_json::to_string_pretty(&snapshot)?))
        },
        "beacon_list_commands" => {
            let commands = COMMAND_NAMES
                .iter()
                .map(|name| json!({ "name": name }))
                .collect::<Vec<_>>();
            Ok(ToolResponse::text(serde_json::to_string_pretty(
                &json!({ "commands": commands }),
            )?))
        },
        "beacon_execute_command" => {
            let command_value =
                arguments
                    .get("command")
                    .ok_or_else(|| AiError::InvalidArguments {
                        tool: name.to_owned(),
                        message: "missing `command` field".to_owned(),
                    })?;
            let command: Command =
                serde_json::from_value(command_value.clone()).map_err(|error| {
                    AiError::InvalidArguments {
                        tool: name.to_owned(),
                        message: error.to_string(),
                    }
                })?;
            let result = editor.execute(&command)?;
            Ok(ToolResponse::text(serde_json::to_string_pretty(&result)?))
        },
        other => Err(AiError::UnknownTool(other.to_owned())),
    }
}

/// Builds a stable, read-only JSON snapshot of a project.
#[must_use]
pub fn project_snapshot(project: &Project) -> Value {
    let settings = project.settings();
    let tracks = project
        .timeline()
        .tracks()
        .iter()
        .map(|track| {
            let clips = track
                .clips()
                .iter()
                .map(|clip| {
                    json!({
                        "id": clip.id(),
                        "asset_id": clip.asset_id(),
                        "name": clip.name(),
                        "start": clip.range().start(),
                        "duration": clip.range().duration(),
                        "source_start": clip.source_start(),
                        "enabled": clip.enabled(),
                        "effects": clip.effects().iter().map(|effect| json!({
                            "id": effect.id(),
                            "type": effect.effect_type(),
                            "enabled": effect.enabled(),
                            "parameters": effect.parameters(),
                        })).collect::<Vec<_>>()
                    })
                })
                .collect::<Vec<_>>();
            json!({
                "id": track.id(),
                "name": track.name(),
                "kind": track.kind(),
                "muted": track.muted(),
                "locked": track.locked(),
                "clips": clips
            })
        })
        .collect::<Vec<_>>();
    let media = project
        .media()
        .iter()
        .map(|asset| {
            json!({
                "id": asset.id(),
                "name": asset.name(),
                "path": asset.path(),
                "kind": asset.kind(),
                "duration": asset.duration(),
                "resolution": asset.resolution(),
                "audio": asset.audio()
            })
        })
        .collect::<Vec<_>>();
    json!({
        "name": project.name(),
        "settings": {
            "frame_rate": settings.frame_rate(),
            "resolution": settings.resolution(),
            "sample_rate": settings.sample_rate()
        },
        "duration": project.timeline().duration(),
        "tracks": tracks,
        "media": media
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use beacon_core::{AssetId, Frame};
    use beacon_media::{MediaAsset, MediaKind};
    use beacon_project::{Project, ProjectSettings};

    fn editor() -> (Editor, AssetId) {
        let mut project = Project::new("AI", ProjectSettings::default()).expect("project");
        let asset = MediaAsset::new(
            AssetId::new(),
            "asset.mp4",
            "media/asset.mp4",
            MediaKind::Video,
        )
        .expect("asset")
        .with_duration(Frame::new(300));
        let asset_id = asset.id();
        project.add_asset(asset).expect("asset");
        (Editor::new(project), asset_id)
    }

    #[test]
    fn catalog_exposes_expected_tools() {
        let catalog = tool_catalog();
        let names = catalog
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            vec![
                "beacon_get_project",
                "beacon_list_commands",
                "beacon_execute_command"
            ]
        );
        let execute = catalog
            .iter()
            .find(|tool| tool.name == "beacon_execute_command")
            .expect("execute tool");
        assert_eq!(
            execute.input_schema["properties"]["command"]["properties"]["command"]["enum"]
                .as_array()
                .expect("enum")
                .len(),
            COMMAND_NAMES.len()
        );
    }

    #[test]
    fn project_snapshot_is_serializable() {
        let (editor, _) = editor();
        let snapshot = project_snapshot(editor.project());
        assert_eq!(snapshot["name"], "AI");
        assert_eq!(snapshot["tracks"].as_array().expect("tracks").len(), 2);
        assert!(serde_json::to_string(&snapshot).is_ok());
    }

    #[test]
    fn execute_command_tool_applies_command() {
        let (mut editor, asset_id) = editor();
        let track = editor.project().timeline().tracks()[0].id();
        let arguments = json!({
            "command": {
                "command": "add_clip",
                "track_id": track,
                "asset_id": asset_id,
                "name": "AI clip",
                "start": 0,
                "duration": 60,
                "source_start": 0
            }
        });
        let response =
            execute_tool(&mut editor, "beacon_execute_command", &arguments).expect("tool call");
        assert!(!response.is_error);
        assert_eq!(editor.project().timeline().duration(), Frame::new(60));
    }

    #[test]
    fn invalid_arguments_and_unknown_tools_are_reported() {
        let (mut editor, _) = editor();
        assert!(matches!(
            execute_tool(&mut editor, "missing", &json!({})),
            Err(AiError::UnknownTool(_))
        ));
        assert!(matches!(
            execute_tool(&mut editor, "beacon_execute_command", &json!({})),
            Err(AiError::InvalidArguments { .. })
        ));
    }

    #[test]
    fn server_manifest_contains_tools_and_protocols() {
        let manifest = server_manifest();
        assert_eq!(manifest["name"], "beacon");
        assert_eq!(
            manifest["protocol_versions"]
                .as_array()
                .expect("protocols")
                .len(),
            MCP_PROTOCOL_VERSIONS.len()
        );
        assert_eq!(manifest["tools"].as_array().expect("tools").len(), 3);
    }
}
