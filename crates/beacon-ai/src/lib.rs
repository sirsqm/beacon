//! MCP-ready tool catalog and command bridge.
//!
//! This crate does not run an AI model. It defines the stable, serializable
//! surface exposed by the companion `beacon-mcp` stdio server: read-only project
//! inspection, command discovery, structured command execution, and project
//! open/save operations.

#![forbid(unsafe_code)]

use beacon_command::{COMMAND_NAMES, Command, CommandError, Editor};
use beacon_effects::EffectRegistry;
use beacon_project::{Project, ProjectError};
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
    #[serde(rename = "inputSchema")]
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
    /// Project loading or saving failed.
    #[error(transparent)]
    Project(#[from] ProjectError),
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
            name: "beacon_list_effects".to_owned(),
            description: "List effect types with their parameter definitions, ranges, and defaults."
                .to_owned(),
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
        ToolDescriptor {
            name: "beacon_validate_command".to_owned(),
            description: "Validate and preview one structured editing command without mutating                           the project or history. Returns the command result when valid."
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
        ToolDescriptor {
            name: "beacon_execute_commands".to_owned(),
            description: "Apply a group of structured editing commands atomically. \
                          The whole group is one undo step and is rolled back if any command fails."
                .to_owned(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "commands": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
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
                    }
                },
                "required": ["commands"],
                "additionalProperties": false
            }),
        },
        ToolDescriptor {
            name: "beacon_validate_commands".to_owned(),
            description: "Validate and preview a command group without mutating the project \
                          or history. Returns the batch result when every command is valid."
                .to_owned(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "commands": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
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
                    }
                },
                "required": ["commands"],
                "additionalProperties": false
            }),
        },
        ToolDescriptor {
            name: "beacon_get_history".to_owned(),
            description: "Return the undo and redo stacks with command summaries.".to_owned(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDescriptor {
            name: "beacon_undo".to_owned(),
            description: "Undo the most recent editing command.".to_owned(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDescriptor {
            name: "beacon_redo".to_owned(),
            description: "Redo the most recently undone editing command.".to_owned(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDescriptor {
            name: "beacon_open_project".to_owned(),
            description: "Load a Beacon project file and replace the current editor session."
                .to_owned(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Path to a Beacon project JSON file."
                    }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        },
        ToolDescriptor {
            name: "beacon_save_project".to_owned(),
            description: "Save the current project to a Beacon project JSON file.".to_owned(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Destination path for the Beacon project JSON file."
                    }
                },
                "required": ["path"],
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
        "beacon_list_effects" => {
            let registry = EffectRegistry::with_builtins();
            let effects = registry
                .iter()
                .map(serde_json::to_value)
                .collect::<Result<Vec<_>, _>>()?;
            Ok(ToolResponse::text(serde_json::to_string_pretty(
                &json!({ "effects": effects }),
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
        "beacon_validate_command" => {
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
            let mut preview = Editor::new(editor.project().clone());
            match preview.execute(&command) {
                Ok(result) => Ok(ToolResponse::text(serde_json::to_string_pretty(&json!({
                    "valid": true,
                    "result": result
                }))?)),
                Err(error) => Ok(ToolResponse::text(serde_json::to_string_pretty(&json!({
                    "valid": false,
                    "error": error.to_string()
                }))?)),
            }
        },
        "beacon_execute_commands" => {
            let commands = tool_commands(name, arguments)?;
            let result = editor.execute_group(&commands)?;
            Ok(ToolResponse::text(serde_json::to_string_pretty(&result)?))
        },
        "beacon_validate_commands" => {
            let commands = tool_commands(name, arguments)?;
            let mut preview = Editor::new(editor.project().clone());
            match preview.execute_group(&commands) {
                Ok(result) => Ok(ToolResponse::text(serde_json::to_string_pretty(&json!({
                    "valid": true,
                    "result": result
                }))?)),
                Err(error) => Ok(ToolResponse::text(serde_json::to_string_pretty(&json!({
                    "valid": false,
                    "error": error.to_string()
                }))?)),
            }
        },
        "beacon_get_history" => {
            let history = editor.history();
            Ok(ToolResponse::text(serde_json::to_string_pretty(&history)?))
        },
        "beacon_undo" => {
            if editor.undo() {
                Ok(ToolResponse::text("Undid the most recent command."))
            } else {
                Ok(ToolResponse::error("Nothing to undo."))
            }
        },
        "beacon_redo" => {
            if editor.redo() {
                Ok(ToolResponse::text(
                    "Redid the most recently undone command.",
                ))
            } else {
                Ok(ToolResponse::error("Nothing to redo."))
            }
        },
        "beacon_open_project" => {
            let path = tool_path(name, arguments)?;
            let project = Project::load(path)?;
            editor.replace_project(project);
            Ok(ToolResponse::text(format!("Opened project from {path}")))
        },
        "beacon_save_project" => {
            let path = tool_path(name, arguments)?;
            editor.project().save(path)?;
            editor.mark_saved();
            Ok(ToolResponse::text(format!("Saved project to {path}")))
        },
        other => Err(AiError::UnknownTool(other.to_owned())),
    }
}

fn tool_commands(tool: &str, arguments: &Value) -> Result<Vec<Command>, AiError> {
    let commands = arguments
        .get("commands")
        .and_then(Value::as_array)
        .ok_or_else(|| AiError::InvalidArguments {
            tool: tool.to_owned(),
            message: "missing `commands` array".to_owned(),
        })?;
    if commands.is_empty() {
        return Err(AiError::InvalidArguments {
            tool: tool.to_owned(),
            message: "`commands` must contain at least one command".to_owned(),
        });
    }
    commands
        .iter()
        .cloned()
        .map(|value| {
            serde_json::from_value(value).map_err(|error| AiError::InvalidArguments {
                tool: tool.to_owned(),
                message: error.to_string(),
            })
        })
        .collect()
}

fn tool_path<'a>(tool: &str, arguments: &'a Value) -> Result<&'a str, AiError> {
    arguments
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| !path.trim().is_empty())
        .ok_or_else(|| AiError::InvalidArguments {
            tool: tool.to_owned(),
            message: "missing non-empty `path` field".to_owned(),
        })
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
                            "keyframes": effect.keyframes(),
                        })).collect::<Vec<_>>()
                    })
                })
                .collect::<Vec<_>>();
            let transitions = track
                .transitions()
                .iter()
                .map(|transition| {
                    json!({
                        "id": transition.id(),
                        "left_clip_id": transition.left_clip_id(),
                        "right_clip_id": transition.right_clip_id(),
                        "duration": transition.duration(),
                        "kind": transition.kind(),
                    })
                })
                .collect::<Vec<_>>();
            json!({
                "id": track.id(),
                "name": track.name(),
                "kind": track.kind(),
                "muted": track.muted(),
                "solo": track.solo(),
                "locked": track.locked(),
                "clips": clips,
                "transitions": transitions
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
                "source_frame_rate": asset.source_frame_rate(),
                "audio": asset.audio()
            })
        })
        .collect::<Vec<_>>();
    let markers = project
        .timeline()
        .markers()
        .iter()
        .map(|marker| {
            json!({
                "id": marker.id(),
                "frame": marker.frame(),
                "name": marker.name(),
                "color": marker.color()
            })
        })
        .collect::<Vec<_>>();
    json!({
        "schema_version": project.schema_version(),
        "name": project.name(),
        "settings": {
            "frame_rate": settings.frame_rate(),
            "resolution": settings.resolution(),
            "sample_rate": settings.sample_rate()
        },
        "duration": project.timeline().duration(),
        "in_point": project.timeline().in_point(),
        "out_point": project.timeline().out_point(),
        "work_range": project.timeline().work_range(),
        "tracks": tracks,
        "markers": markers,
        "media": media
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use beacon_command::EntityRef;
    use beacon_core::{AssetId, ClipId, Frame, TrackId};
    use beacon_effects::{
        EffectInstance, EffectRegistry, EffectTypeId, KeyframeInterpolation, ParameterValue,
    };
    use beacon_media::{MediaAsset, MediaKind};
    use beacon_project::{Project, ProjectSettings};
    use beacon_timeline::TransitionKind;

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
                "beacon_list_effects",
                "beacon_execute_command",
                "beacon_validate_command",
                "beacon_execute_commands",
                "beacon_validate_commands",
                "beacon_get_history",
                "beacon_undo",
                "beacon_redo",
                "beacon_open_project",
                "beacon_save_project"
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
    fn list_effects_returns_builtin_definitions() {
        let (mut editor, _) = editor();
        let response =
            execute_tool(&mut editor, "beacon_list_effects", &json!({})).expect("list effects");
        assert!(!response.is_error);
        assert!(response.content[0].text.contains("\"opacity\""));
        assert!(response.content[0].text.contains("\"transform\""));
    }

    #[test]
    fn validate_command_does_not_mutate_the_project() {
        let (mut editor, _) = editor();
        let response = execute_tool(
            &mut editor,
            "beacon_validate_command",
            &json!({
                "command": {
                    "command": "rename_project",
                    "name": "Preview"
                }
            }),
        )
        .expect("validate");
        assert!(!response.is_error);
        assert!(response.content[0].text.contains("\"valid\": true"));
        assert_eq!(editor.project().name(), "AI");
        assert!(!editor.can_undo());
    }

    #[test]
    fn validate_command_reports_invalid_edits() {
        let (mut editor, _) = editor();
        let response = execute_tool(
            &mut editor,
            "beacon_validate_command",
            &json!({
                "command": {
                    "command": "remove_clip",
                    "track_id": TrackId::new(),
                    "clip_id": ClipId::new()
                }
            }),
        )
        .expect("validate");
        assert!(!response.is_error);
        assert!(response.content[0].text.contains("\"valid\": false"));
        assert!(!editor.can_undo());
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
    fn project_snapshot_includes_markers() {
        let (mut editor, _) = editor();
        execute_tool(
            &mut editor,
            "beacon_execute_command",
            &json!({
                "command": {
                    "command": "add_marker",
                    "frame": 45,
                    "name": "Intro",
                    "color": "green"
                }
            }),
        )
        .expect("add marker");
        let snapshot = project_snapshot(editor.project());
        assert_eq!(snapshot["markers"][0]["name"], "Intro");
        assert_eq!(snapshot["markers"][0]["frame"], 45);
        assert_eq!(snapshot["markers"][0]["color"], "green");
    }

    #[test]
    fn project_snapshot_includes_track_state() {
        let (mut editor, _) = editor();
        let track = editor.project().timeline().tracks()[0].id();
        editor
            .execute(&Command::SetTrackSolo {
                track_id: track,
                solo: true,
            })
            .expect("solo");
        let snapshot = project_snapshot(editor.project());
        assert_eq!(snapshot["tracks"][0]["solo"], true);
    }

    #[test]
    fn project_snapshot_includes_work_range() {
        let (mut editor, _) = editor();
        execute_tool(
            &mut editor,
            "beacon_execute_command",
            &json!({
                "command": { "command": "set_in_point", "frame": 12 }
            }),
        )
        .expect("set in");
        execute_tool(
            &mut editor,
            "beacon_execute_command",
            &json!({
                "command": { "command": "set_out_point", "frame": 48 }
            }),
        )
        .expect("set out");
        let snapshot = project_snapshot(editor.project());
        assert_eq!(snapshot["in_point"], 12);
        assert_eq!(snapshot["out_point"], 48);
        assert_eq!(snapshot["work_range"]["start"], 12);
        assert_eq!(snapshot["work_range"]["duration"], 36);
    }

    #[test]
    fn project_snapshot_includes_transitions() {
        let (mut editor, asset_id) = editor();
        let track = editor.project().timeline().tracks()[0].id();
        let left = editor
            .execute(&Command::AddClip {
                track_id: track,
                asset_id,
                name: "left".to_owned(),
                start: Frame::ZERO,
                duration: Frame::new(50),
                source_start: Frame::ZERO,
            })
            .expect("left clip");
        let EntityRef::Clip(left_id) = left.created[0] else {
            panic!("expected left clip");
        };
        let right = editor
            .execute(&Command::AddClip {
                track_id: track,
                asset_id,
                name: "right".to_owned(),
                start: Frame::new(50),
                duration: Frame::new(50),
                source_start: Frame::new(20),
            })
            .expect("right clip");
        let EntityRef::Clip(right_id) = right.created[0] else {
            panic!("expected right clip");
        };
        let added = editor
            .execute(&Command::AddTransition {
                track_id: track,
                left_clip_id: left_id,
                right_clip_id: right_id,
                duration: Frame::new(10),
                kind: TransitionKind::CrossDissolve,
            })
            .expect("transition");
        let EntityRef::Transition(transition_id) = added.created[0] else {
            panic!("expected transition");
        };
        let snapshot = project_snapshot(editor.project());
        let transition = &snapshot["tracks"][0]["transitions"][0];
        assert_eq!(transition["id"], transition_id.to_string());
        assert_eq!(transition["left_clip_id"], left_id.to_string());
        assert_eq!(transition["right_clip_id"], right_id.to_string());
        assert_eq!(transition["duration"], 10);
        assert_eq!(transition["kind"], "cross_dissolve");
    }

    #[test]
    fn project_snapshot_includes_effect_keyframes() {
        let (mut editor, asset_id) = editor();
        let track = editor.project().timeline().tracks()[0].id();
        let result = editor
            .execute(&Command::AddClip {
                track_id: track,
                asset_id,
                name: "Animated".to_owned(),
                start: Frame::ZERO,
                duration: Frame::new(60),
                source_start: Frame::ZERO,
            })
            .expect("add clip");
        let EntityRef::Clip(clip_id) = result.created[0] else {
            panic!("expected clip");
        };
        let definition = EffectRegistry::with_builtins()
            .get(&EffectTypeId::new("opacity").expect("id"))
            .expect("opacity")
            .clone();
        let effect = EffectInstance::from_definition(&definition);
        let effect_id = effect.id();
        editor
            .execute(&Command::AddEffect {
                track_id: track,
                clip_id,
                effect,
            })
            .expect("add effect");
        editor
            .execute(&Command::SetEffectKeyframe {
                track_id: track,
                clip_id,
                effect_id,
                parameter: "amount".to_owned(),
                frame: Frame::ZERO,
                value: ParameterValue::Float(0.0),
                interpolation: KeyframeInterpolation::Linear,
            })
            .expect("add keyframe");

        let snapshot = project_snapshot(editor.project());
        let keyframe = &snapshot["tracks"][0]["clips"][0]["effects"][0]["keyframes"]["amount"][0];
        assert_eq!(keyframe["frame"], 0);
        assert_eq!(keyframe["value"]["value"], 0.0);
        assert_eq!(keyframe["interpolation"], "linear");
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
    fn undo_and_redo_tools_control_history() {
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
        execute_tool(&mut editor, "beacon_execute_command", &arguments).expect("add clip");
        assert_eq!(editor.project().timeline().duration(), Frame::new(60));

        let undo = execute_tool(&mut editor, "beacon_undo", &json!({})).expect("undo");
        assert!(!undo.is_error);
        assert_eq!(editor.project().timeline().duration(), Frame::ZERO);

        let redo = execute_tool(&mut editor, "beacon_redo", &json!({})).expect("redo");
        assert!(!redo.is_error);
        assert_eq!(editor.project().timeline().duration(), Frame::new(60));

        assert!(
            execute_tool(&mut editor, "beacon_redo", &json!({}))
                .expect("empty redo")
                .is_error
        );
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
    fn open_and_save_tools_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "beacon-ai-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let path = dir.join("project.json");
        let path = path.to_string_lossy().into_owned();
        let (mut editor, asset_id) = editor();
        let track = editor.project().timeline().tracks()[0].id();
        execute_tool(
            &mut editor,
            "beacon_execute_command",
            &json!({
                "command": {
                    "command": "add_clip",
                    "track_id": track,
                    "asset_id": asset_id,
                    "name": "saved clip",
                    "start": 0,
                    "duration": 60,
                    "source_start": 0
                }
            }),
        )
        .expect("add clip");
        let saved = execute_tool(&mut editor, "beacon_save_project", &json!({ "path": path }))
            .expect("save project");
        assert!(!saved.is_error);

        let mut opened =
            Editor::new(Project::new("Different", ProjectSettings::default()).expect("project"));
        let response = execute_tool(&mut opened, "beacon_open_project", &json!({ "path": path }))
            .expect("open project");
        assert!(!response.is_error);
        assert_eq!(opened.project().name(), "AI");
        assert!(opened.project().media().get(asset_id).is_some());
        assert_eq!(opened.project().timeline().duration(), Frame::new(60));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn execute_commands_tool_groups_edits_atomically() {
        let (mut editor, asset_id) = editor();
        let track = editor.project().timeline().tracks()[0].id();
        let arguments = json!({
            "commands": [
                {
                    "command": "add_clip",
                    "track_id": track,
                    "asset_id": asset_id,
                    "name": "first",
                    "start": 0,
                    "duration": 40,
                    "source_start": 0
                },
                {
                    "command": "add_clip",
                    "track_id": track,
                    "asset_id": asset_id,
                    "name": "second",
                    "start": 40,
                    "duration": 40,
                    "source_start": 40
                }
            ]
        });
        let response =
            execute_tool(&mut editor, "beacon_execute_commands", &arguments).expect("group tool");
        assert!(!response.is_error);
        assert_eq!(editor.project().timeline().duration(), Frame::new(80));
        assert_eq!(editor.undo_depth(), 1);

        let history =
            execute_tool(&mut editor, "beacon_get_history", &json!({})).expect("history tool");
        assert!(!history.is_error);
        assert!(history.content[0].text.contains("Applied 2 commands"));

        execute_tool(&mut editor, "beacon_undo", &json!({})).expect("undo");
        assert_eq!(editor.project().timeline().duration(), Frame::ZERO);
    }

    #[test]
    fn validate_commands_reports_group_failures_without_mutating() {
        let (mut editor, asset_id) = editor();
        let track = editor.project().timeline().tracks()[0].id();
        let response = execute_tool(
            &mut editor,
            "beacon_validate_commands",
            &json!({
                "commands": [
                    {
                        "command": "add_clip",
                        "track_id": track,
                        "asset_id": asset_id,
                        "name": "first",
                        "start": 0,
                        "duration": 40,
                        "source_start": 0
                    },
                    {
                        "command": "add_clip",
                        "track_id": track,
                        "asset_id": asset_id,
                        "name": "overlap",
                        "start": 0,
                        "duration": 40,
                        "source_start": 0
                    }
                ]
            }),
        )
        .expect("validate group");
        assert!(!response.is_error);
        assert!(response.content[0].text.contains("\"valid\": false"));
        assert_eq!(editor.project().timeline().duration(), Frame::ZERO);
        assert!(!editor.can_undo());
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
        assert_eq!(
            manifest["tools"].as_array().expect("tools").len(),
            tool_catalog().len()
        );
    }
}
