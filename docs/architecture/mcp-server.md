# MCP server

`beacon-mcp` is a standalone Model Context Protocol server. It lets an MCP client
inspect and edit a Beacon project without launching the desktop UI.

The server is a local child process. It uses newline-delimited JSON-RPC 2.0 over
stdin/stdout, so every protocol message is one JSON object on one line.

## Build and run

```bash
cargo build -p beacon-mcp
./target/debug/beacon-mcp path/to/project.json
```

On Windows:

```powershell
cargo build -p beacon-mcp
.\target\debug\beacon-mcp.exe path\to\project.json
```

If no path is supplied, the server reads `BEACON_PROJECT`. If neither is set, it
starts an empty in-memory project.

A typical MCP client configuration is:

```json
{
  "mcpServers": {
    "beacon": {
      "command": "/absolute/path/to/beacon-mcp",
      "args": ["/absolute/path/to/project.json"]
    }
  }
}
```

Use the absolute path to the built binary. On Windows, point at
`beacon-mcp.exe`.

## Tools

The catalog comes from `beacon_ai::tool_catalog()`:

| Tool | Purpose |
| --- | --- |
| `beacon_get_project` | Read-only snapshot of settings, tracks, clips, effects, and media |
| `beacon_list_commands` | Discover every supported structured editing command |
| `beacon_execute_command` | Apply one validated, undoable command |
| `beacon_open_project` | Load a project file and replace the current editor session |
| `beacon_save_project` | Save the current project to a project file |

Tool execution errors are returned as MCP tool results with `"isError": true`.
Malformed JSON-RPC requests and unknown methods use JSON-RPC error objects.

## Protocol support

- `initialize` negotiates a protocol revision from `MCP_PROTOCOL_VERSIONS`.
- `notifications/initialized` and `notifications/cancelled` are accepted.
- `ping` returns an empty result.
- `tools/list` returns the tool catalog.
- `tools/call` executes a tool.
- `resources/list` currently returns an empty list.
- `shutdown` returns a null result.

Requests without an `id` are treated as notifications and produce no response.

## Example session

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"beacon_get_project","arguments":{}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"beacon_execute_command","arguments":{"command":{"command":"add_clip","track_id":"…","asset_id":"…","name":"Opening shot","start":0,"duration":150,"source_start":0}}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"beacon_save_project","arguments":{"path":"C:\\Projects\\demo.json"}}}
```

A client normally performs `initialize`, sends
`notifications/initialized`, and then calls tools. The server does not require
this ordering, but clients should follow the protocol.

## Session model

- One process owns one editor session and one project.
- `beacon_open_project` replaces the session's project.
- Changes are in memory until `beacon_save_project` is called.
- The server does not attach to a running desktop instance. Use the project file
  as the synchronization point, or open the file after the server saves it.
- Undo and redo exist in the editor but are not yet exposed as MCP tools.

## Security boundaries

- The server exposes no shell and no general-purpose filesystem API. The only
  file operations are project load/save on explicit client-supplied paths.
- Project paths are supplied explicitly by the client and are passed to the
  project loader/saver.
- Media paths inside a project are resolved relative to the project file when
  possible; external paths stay absolute.
- The server has no network listener. It inherits the permissions of the user
  who launched it.
- Diagnostics go to stderr so stdout stays a clean protocol stream.

## Future work

- Read-only MCP resources for project snapshots and media metadata.
- Undo/redo and command grouping tools.
- A local socket for live synchronization with the desktop application.
- Approval and audit hooks for destructive operations.
- A render/export tool once the export backend exists.
