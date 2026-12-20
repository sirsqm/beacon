# AI and MCP integration

AI integration is a first-class architectural concern. Beacon does not embed a
model in the editor, but it exposes a stable command surface through
`beacon-ai` and a standalone MCP server through `beacon-mcp`.

## Design

```mermaid
sequenceDiagram
    participant Agent as MCP client / agent
    participant MCP as beacon-mcp
    participant Bridge as beacon-ai
    participant Editor as beacon-command::Editor
    participant Project as beacon-project

    Agent->>MCP: initialize
    MCP-->>Agent: protocol version + tool/resource capabilities
    Agent->>MCP: tools/list
    MCP-->>Agent: tool catalog
    Agent->>MCP: tools/call beacon_execute_command
    MCP->>Bridge: execute_tool(editor, name, args)
    Bridge->>Editor: execute(Command)
    Editor->>Project: apply + validate
    Project-->>Editor: updated document
    Editor-->>Bridge: CommandResult
    Bridge-->>MCP: ToolResponse (JSON text)
    MCP-->>Agent: tool result
```

The desktop UI and MCP clients share the same command implementation for
editing. Project open and save are session operations, not editing commands.

## Tool catalog

`beacon_ai::tool_catalog()` returns twelve tools:

| Tool | Purpose |
| --- | --- |
| `beacon_get_project` | Read-only snapshot of settings, tracks, clips, transitions, effects, media |
| `beacon_list_commands` | Discover supported command names |
| `beacon_list_effects` | Discover built-in effect types, parameter ranges, and defaults |
| `beacon_execute_command` | Apply one validated, undoable command |
| `beacon_validate_command` | Validate a command without mutating the project or history |
| `beacon_execute_commands` | Apply a command group atomically as one undo step |
| `beacon_validate_commands` | Validate a command group without mutating the project or history |
| `beacon_get_history` | Return labelled undo and redo entries |
| `beacon_undo` | Undo the most recent command |
| `beacon_redo` | Redo the most recently undone command |
| `beacon_open_project` | Load a project file and replace the editor session |
| `beacon_save_project` | Save the current project to a file |

`beacon-mcp` also exposes read-only resources for `beacon://project`,
`beacon://timeline`, `beacon://media`, and `beacon://commands`. Resources return
project-derived JSON without consuming a tool call. See
[MCP server](mcp-server.md) for transport and client configuration.

## Command payload

`beacon_execute_command` takes a wrapper object:

```json
{
  "command": {
    "command": "add_clip",
    "track_id": "…",
    "asset_id": "…",
    "name": "Opening shot",
    "start": 0,
    "duration": 150,
    "source_start": 0
  }
}
```

The inner object is a `beacon_command::Command`, tagged by `command`. Commands
are validated exactly as they are from the desktop UI. Invalid IDs, overlaps,
locked tracks, and source overruns return errors without mutating the project.
`beacon_validate_command` runs the same validation against a disposable copy of
the project and returns `{"valid": true, "result": …}` or
`{"valid": false, "error": …}`, so an agent can check an edit before applying it.
`beacon_execute_commands` takes the same command objects in an array:

```json
{
  "commands": [
    { "command": "add_clip", "track_id": "…", "asset_id": "…", "name": "A", "start": 0, "duration": 90, "source_start": 0 },
    { "command": "add_clip", "track_id": "…", "asset_id": "…", "name": "B", "start": 90, "duration": 90, "source_start": 0 }
  ]
}
```

The group is applied against one snapshot, recorded as one undo entry, and rolled
back completely if any command fails. `beacon_validate_commands` performs the
same dry run. `beacon_get_history` returns labelled undo and redo entries so an
agent can inspect what a later undo will reverse.

Effect keyframes are part of the project snapshot and are edited with
`set_effect_keyframe`, `remove_effect_keyframe`, and `clear_effect_keyframes`.
Track transitions are exposed in the same snapshot and edited with
`add_transition`, `remove_transition`, and `set_transition_duration`. Video and
audio tracks accept their matching transition kind, so agents can create cross
dissolves and constant-power audio crossfades through the same command path.

## Why a command layer instead of UI automation

- Agents should not need to understand pixels, widget positions, or window focus.
- Commands are typed, testable, and undoable.
- The same operation can be invoked by a button, a test, or an MCP tool.
- Validation and invariants stay in one place.
- Structured results give agents entity IDs and summaries.
- A headless server can run on CI or a workstation without a display server.

## Session and persistence

The MCP server owns one editor session and one project per process. Project
changes stay in memory until `beacon_save_project` is called. The server does
not attach to a running desktop instance; the project file is the synchronization
point. `beacon_open_project` replaces the session's project.

## Safety requirements

- All commands are validated before mutation.
- Single commands and command groups are atomic; failures restore the previous
  project snapshot and do not add a history entry.
- File paths from tools are untrusted input and are passed to the project loader
  or saver without shell expansion.
- The MCP server exposes no shell and no general-purpose filesystem access; its
  file operations are limited to project open and save.
- The server has no network listener; authentication is required before any
  future network transport is added.
- Tool results must not leak secrets or local paths beyond what the user intends.
