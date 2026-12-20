# Beacon documentation

Start here if you are new to the repository.

## Architecture

- [Overview](architecture/overview.md) — layering, editing flow, invariants.
- [Workspace](architecture/workspace.md) — crate responsibilities and rules.
- [Project format](architecture/project-format.md) — JSON schema and compatibility.
- [AI and MCP integration](architecture/ai-integration.md) — tool catalog and command bridge.
- [MCP server](architecture/mcp-server.md) — stdio server, tools, client setup, security.

## Development

- [Setup](development/setup.md) — Windows and Linux prerequisites.
- [Testing](development/testing.md) — test layers and quality gates.

## Decisions

- [ADR 0001](adr/0001-rust-and-ui-stack.md) — Rust, `eframe`/`egui`, and `wgpu`.
- [ADR 0002](adr/0002-workspace-boundaries.md) — workspace and crate boundaries.
- [ADR 0003](adr/0003-project-format.md) — versioned JSON project format.
- [ADR 0004](adr/0004-command-layer.md) — command layer as the mutation boundary.
- [ADR 0005](adr/0005-undo-strategy.md) — snapshot-based undo.
- [ADR 0006](adr/0006-media-pipeline-deferred.md) — media pipeline selection deferred.
- [ADR 0007](adr/0007-license.md) — MIT license.
- [ADR 0008](adr/0008-media-backend.md) — FFmpeg sidecar for media ingestion.
- [ADR 0009](adr/0009-mcp-stdio-server.md) — standalone MCP stdio server.
- [ADR 0010](adr/0010-playback-render-export.md) — CPU compositor, playback clock, audio output, and FFmpeg export.
- [ADR 0011](adr/0011-audio-master-motion-scopes.md) — audio-master playback, device-format mixing, motion transforms, and preview scopes.
- [ADR 0012](adr/0012-transitions.md) — video and audio transitions as edit-point effects.
- [ADR 0013](adr/0013-streaming-video-decode.md) — streaming video decode through the media backend.
- [ADR 0014](adr/0014-export-queue.md) — in-memory export queue with retry and history.
- [ADR 0015](adr/0015-command-groups-and-multi-selection.md) — atomic command groups, multi-selection, and history.

## Planning

- [Roadmap](roadmap.md)
- [Licensing](licensing.md)
