# AI and MCP integration

AI integration is a first-class architectural concern, but Beacon does not embed
an AI model or a network server in the foundation. Instead, it exposes a stable,
serializable command surface that an MCP server can wrap.

## Design

```mermaid
sequenceDiagram
    participant Agent as AI agent
    participant MCP as MCP server (future)
    participant Bridge as beacon-ai
    participant Editor as beacon-command::Editor
    participant Project as beacon-project

    Agent->>MCP: tools/call beacon_execute_command
    MCP->>Bridge: execute_tool(editor, name, args)
    Bridge->>Editor: execute(Command)
    Editor->>Project: apply + validate
    Project-->>Editor: updated document
    Editor-->>Bridge: CommandResult
    Bridge-->>MCP: ToolResponse (JSON text)
    MCP-->>Agent: tool result
```

## Tool catalog

`beacon_ai::tool_catalog()` returns three tools:

| Tool | Purpose |
| --- | --- |
| `beacon_get_project` | Read-only snapshot of settings, tracks, clips, effects, media |
| `beacon_list_commands` | Discover supported command names |
| `beacon_execute_command` | Apply one validated, undoable command |

The catalog is static metadata. It does not claim that a transport server exists.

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

## Why a command layer instead of UI automation

- Agents should not need to understand pixels, widget positions, or window focus.
- Commands are typed, testable, and undoable.
- The same operation can be invoked by a button, a test, or an MCP tool.
- Validation and invariants stay in one place.
- Structured results give agents entity IDs and summaries.

## MCP server roadmap

A future `beacon-mcp` binary or feature will:

1. negotiate one of the supported protocol revisions,
2. advertise the catalog from `beacon_ai`,
3. own or connect to an editor session,
4. translate tool calls into `execute_tool`,
5. expose read-only resources for project inspection.

Transport, authentication, and process isolation are deliberately deferred until
the editing surface is stable.

## Safety requirements

- All commands are validated before mutation.
- Commands are atomic; failures restore the previous project snapshot.
- File paths from tools must be treated as untrusted input when import/export is
  implemented.
- The MCP server must not expose arbitrary filesystem or shell access.
- Tool results must not leak secrets or local paths beyond what the user intends.
