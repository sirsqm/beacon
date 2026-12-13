# ADR 0009: MCP stdio server for automation

- Status: Accepted
- Date: 2026-12-13

## Context

Beacon already has two pieces needed for agent integration:

- a typed, serializable command layer in `beacon-command`;
- a tool catalog and JSON command bridge in `beacon-ai`.

What was missing was a transport that an MCP client could launch. The main
options were:

1. Embed an MCP server inside the desktop application.
2. Ship a separate `beacon-mcp` binary over stdio.
3. Expose an HTTP server.

Embedding the server in the UI would tie automation to a window, a GPU surface,
and a live user session. An HTTP server would add authentication, port binding,
and network exposure before there is a clear requirement. A stdio sidecar is the
smallest useful boundary: the client owns the process lifecycle, and the server
can run headlessly on Windows and Linux.

## Decision

Ship a separate `beacon-mcp` binary that speaks newline-delimited JSON-RPC 2.0
over stdin/stdout.

The server:

- opens one project at startup, from a command-line path or `BEACON_PROJECT`;
- otherwise starts an empty in-memory project;
- advertises the catalog from `beacon_ai::tool_catalog`;
- executes tools through `beacon_ai::execute_tool`, which delegates to the same
  validated `Editor` used by the desktop UI;
- supports `initialize`, `ping`, `tools/list`, `tools/call`, `resources/list`,
  `resources/read`, and the standard initialized/cancelled notifications;
- adds `beacon_open_project` and `beacon_save_project` tools so clients can
  choose and persist a project without restarting the process;
- adds `beacon_undo` and `beacon_redo` tools for session history;
- serves read-only `beacon://project`, `beacon://timeline`, `beacon://media`, and
  `beacon://commands` resources;
- writes protocol messages to stdout and diagnostics to stderr.

The server does not expose a shell, general-purpose filesystem access, network
access, or the desktop UI. File access is limited to the explicit project paths
supplied by the client.

## Consequences

- MCP clients can launch Beacon automation without a display server.
- The desktop application and automation share one command implementation.
- The server owns a separate editor session; it does not synchronize with a
  running UI instance. Live synchronization needs a future local-socket design.
- Project changes are persisted only when `beacon_save_project` is called.
- Stdio framing is intentionally simple and testable; protocol messages are one
  JSON object per line.
- Authentication is out of scope because the server is a local child process.
  A future network transport must add authentication and authorization.
- Read-only project resources are served over MCP; command grouping and human
  approval flows remain future work.
