# Beacon

**A modern, extensible, Rust-native video editor.**

[![CI](https://github.com/sirsqm/beacon/actions/workflows/ci.yml/badge.svg)](https://github.com/sirsqm/beacon/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.95%2B-orange.svg)](rust-toolchain.toml)

Beacon is a long-term, open-source desktop video editor written in Rust. It is
being built around a modular, platform-independent core so that editing,
rendering, export, and automation can evolve independently.

The project is in an **early foundation phase**. The repository contains the
workspace architecture, a command-driven editing model, a working desktop shell
with an interactive timeline, real media ingestion through FFmpeg, decoded
preview frames, portable project files, and a standalone MCP server. The test and
CI infrastructure is in place to grow safely. Smooth real-time playback, audio
output, GPU compositing, and export encoding are not implemented yet.

## Philosophy

- Offer a substantial set of editing features free of charge.
- Build for demanding workflows without compromising responsiveness.
- Keep the interface clean, modern, and professional.
- Make every subsystem modular and replaceable.
- Treat AI integration as a first-class architectural concern through a stable
  command layer and MCP-ready tool surface.
- Avoid unnecessary dependencies and proprietary technology.

## What works today

- A Cargo workspace with explicit crate boundaries and a dependency-safe graph.
- Frame-accurate time, typed identifiers, and validated timeline edits,
  including split, trim, roll, ripple trim, move, duplicate, ripple delete,
  source slip, single-clip copy/cut/paste, markers, in/out points, ripple range
  deletion, and clip-edge snapping.
- Track controls for mute, solo, lock, and composite-order reordering.
- Project documents with versioned JSON serialization, round-trip tests, and
  media paths that stay portable when media lives under the project directory.
- A structured command layer with validation, structured results, and undo/redo.
- Source-relative effect keyframes with linear, hold, and ease interpolation, plus
  schema validation and timeline markers.
- An MCP-ready tool catalog, JSON command bridge, and standalone `beacon-mcp`
  stdio server with project open/save, undo/redo, command validation, and
  read-only resources.
- Real media import through an FFmpeg sidecar: probing, metadata, thumbnails,
  waveform peaks, decoded preview frames, and background worker execution.
- Native open/save/import file dialogs.
- A native desktop shell built with `eframe`/`egui` and `wgpu`:
  media bin with thumbnails, waveforms, and unused-asset removal; preview of
  decoded frames at the playhead; clip renaming and project settings editing;
  effect controls with keyframe editing; marker rename and colour editing; and
  an interactive timeline with scrubbing, selection, previous/next clip
  navigation, zoom-to-fit, dragging, splitting, trimming, roll edits, ripple
  trimming, duplication, ripple deletion, source slipping, copy/cut/paste,
  markers, in/out range selection, ripple range deletion, work-range playback
  with optional looping, snapping, and track controls.
- Keyboard shortcuts for playback, navigation, editing, clipboard, markers, and
  range selection.
- Formatting, linting, documentation, test, and cross-platform CI configuration.

## Is Beacon usable today?

Yes, for focused timeline assembly and inspection. You can launch the desktop
app, import real media, place clips, trim and split them, reorder and solo
tracks, animate effect parameters, edit markers, set a work range, copy and
paste clips, save and reload a project, and inspect decoded preview frames at
the paused playhead.

It is not yet a complete replacement for a professional NLE. Real-time video
playback with composited layers and synchronized audio, GPU effects, and export
encoding are still roadmap work. Treat the current application as a working
editing foundation rather than a finished production tool.

## Not implemented yet

Beacon does **not** play or encode media yet. The preview panel decodes frames
at the paused playhead and caches them; during playback it reuses cached frames
or falls back to the asset thumbnail. It does not composite multiple layers or
synchronize audio. Effect keyframes are stored and evaluated by the effect
model, but the preview/render pipeline does not yet apply effect processing.
GPU compositing, audio device output, playback clocks, and
export encoding are planned roadmap items. The FFmpeg sidecar is an ingestion
backend; real-time playback will use an FFmpeg bindings backend behind the same
traits.

## Architecture at a glance

```mermaid
flowchart TD
    UI[beacon-ui<br/>desktop shell] --> CMD[beacon-command<br/>commands + undo]
    MCP[beacon-mcp<br/>stdio server] --> AI[beacon-ai<br/>tool bridge]
    AI --> CMD
    CMD --> PROJECT[beacon-project<br/>document + persistence]
    PROJECT --> TIMELINE[beacon-timeline<br/>tracks + clips]
    PROJECT --> MEDIA[beacon-media<br/>asset metadata]
    TIMELINE --> EFFECTS[beacon-effects<br/>effect schema + registry]
    RENDER[beacon-render<br/>frame plans] --> PROJECT
    EXPORT[beacon-export<br/>presets + job lifecycle] --> PROJECT
    CORE[beacon-core<br/>IDs + time + errors] --- TIMELINE
    CORE --- MEDIA
    CORE --- EFFECTS
```

The dependency graph flows inward toward `beacon-core`. No domain crate depends
on the UI, and the UI does not own editing state. Every editing mutation is a
`beacon_command::Command`, which is also the surface exposed to AI agents through
`beacon-ai` and `beacon-mcp`.

## Workspace

| Crate | Responsibility |
| --- | --- |
| `beacon-core` | Typed IDs, frame-accurate time, ranges, resolutions, core errors |
| `beacon-effects` | Effect definitions, parameter schemas, registry |
| `beacon-media` | Media metadata, probing, thumbnails, preview frames, waveforms, decoder traits, worker |
| `beacon-audio` | Audio formats, buffers, gain, deterministic mixing |
| `beacon-timeline` | Tracks, clips, overlap validation, trim/split/move/duplicate/ripple/slip operations |
| `beacon-project` | Project settings, document model, versioned JSON persistence |
| `beacon-render` | Frame planning, preview quality, renderer interface |
| `beacon-export` | Export presets, container/codec validation, job lifecycle |
| `beacon-command` | Serializable editing commands, results, undo/redo editor |
| `beacon-ai` | MCP tool catalog, project snapshots, JSON command bridge |
| `beacon-mcp` | Standalone MCP stdio server with project open/save tools |
| `beacon-ui` | Desktop UI built on `eframe`/`egui` |
| `beacon-app` | Application entry point and logging; produces the `beacon` binary |

See [docs/architecture/workspace.md](docs/architecture/workspace.md) for details.

## Quick start

### Prerequisites

- Rust 1.95 or newer (install with [rustup](https://rustup.rs/)).
- Windows 10/11 with the MSVC toolchain, or Linux with the development packages
  listed in [docs/development/setup.md](docs/development/setup.md).
- FFmpeg with `ffmpeg` and `ffprobe` on `PATH`, or set
  `BEACON_FFMPEG` and `BEACON_FFPROBE`. FFmpeg is a runtime dependency for media
  import; building Beacon does not require FFmpeg development libraries.

### Build and run

```bash
cargo run -p beacon-app
```

The first launch opens a demo project. Use **Import media…** to probe a real
video, audio, or image file. Imported assets show a thumbnail and, when audio is
present, a waveform. Add an asset to the timeline, select clips to inspect them,
and move the playhead. The preview decodes a frame from the top video layer at
the paused playhead and caches it. Press Play to scrub the preview plan; playback
reuses cached frames or the asset thumbnail until real-time compositing lands.

Drag a clip to move it. With **Snap** enabled, clip edges snap to the playhead,
markers, and other clip edges. Press **M** to add a marker at the playhead and
click a marker in the ruler to jump to it.

Press **I** and **O** to mark the work-range in and out points. The timeline
shades the range and labels its edges. **Shift+Delete** ripple-deletes the range
on every unlocked track: fully covered clips are removed, edge clips are
trimmed, clips spanning the range are split, and later clips close the gap.
When a work range is set, playback is bounded by it. Press **L** or toggle
**Loop** to repeat the range.

With a clip selected, **R** rolls the shared edit point with the next adjacent
clip using the playhead as the new boundary. **Shift+R** ripple-trims the
selected clip's out point to the playhead and shifts later clips by the same
delta. Both edits validate source availability and remain fully undoable.

### Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Space` | Play or pause |
| `L` | Toggle work-range looping |
| `←` / `→` | Step one frame |
| `Shift+←` / `Shift+→` | Step one second |
| `Home` | Jump to the start |
| `,` / `.` | Previous / next marker |
| `[` / `]` | Select previous / next clip |
| `M` | Add a marker at the playhead |
| `I` / `O` | Set the work-range in / out point |
| `Shift+Delete` / `Shift+Backspace` | Ripple-delete the work range |
| `R` | Roll the selected clip's edit point with the next adjacent clip |
| `Shift+R` | Ripple-trim the selected clip's out point to the playhead |
| `S` | Split the selected clip at the playhead |
| `Ctrl+C` / `Ctrl+X` | Copy / cut the selected clip |
| `Ctrl+V` | Paste at the playhead |
| `Ctrl+D` | Duplicate the selected clip |
| `Delete` / `Backspace` | Remove the selected clip |
| `Ctrl+Z` | Undo |
| `Ctrl+Shift+Z` / `Ctrl+Y` | Redo |
| `Esc` | Cancel an in-progress clip drag |

### MCP server

```bash
cargo build -p beacon-mcp
./target/debug/beacon-mcp path/to/project.json
```

The server speaks newline-delimited JSON-RPC over stdio. See
[docs/architecture/mcp-server.md](docs/architecture/mcp-server.md) for a client
configuration and the full tool list.

### Quality checks

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --all-features
cargo doc --workspace --no-deps
```

Convenience aliases are defined in `.cargo/config.toml`:

```bash
cargo fmt-check
cargo lint
cargo test-all
cargo doc-check
```

## AI and MCP direction

The AI layer is a bridge, not a model integration. `beacon-ai` exposes a stable
tool catalog and `beacon-mcp` serves it over the Model Context Protocol:

- `beacon_get_project` — read-only project snapshot.
- `beacon_list_commands` — discover supported editing commands.
- `beacon_execute_command` — apply one validated, undoable command.
- `beacon_validate_command` — validate a command without changing the project.
- `beacon_undo` / `beacon_redo` — navigate the editing history.
- `beacon_open_project` — load a project file.
- `beacon_save_project` — save the current project.

Read-only MCP resources expose `beacon://project`, `beacon://timeline`,
`beacon://media`, and `beacon://commands` for inspection without a tool call.

The desktop UI and MCP clients share the same serializable editing commands;
project open and save are session operations. See
[docs/architecture/ai-integration.md](docs/architecture/ai-integration.md) and
[docs/architecture/mcp-server.md](docs/architecture/mcp-server.md).

## Documentation

- [Architecture overview](docs/architecture/overview.md)
- [Workspace and crate responsibilities](docs/architecture/workspace.md)
- [Project format](docs/architecture/project-format.md)
- [AI and MCP integration](docs/architecture/ai-integration.md)
- [MCP server](docs/architecture/mcp-server.md)
- [Development setup](docs/development/setup.md)
- [Testing strategy](docs/development/testing.md)
- [Architecture decision records](docs/adr/)
- [Roadmap](docs/roadmap.md)

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) before
opening a pull request. Significant design changes should start with an issue and
an architecture decision record.

## Security

Please report vulnerabilities privately according to [SECURITY.md](SECURITY.md).
Do not open a public issue for a suspected vulnerability.

## License

Beacon is released under the [MIT License](LICENSE). MIT was chosen because it is
permissive, widely understood, and compatible with the project's long-term goal
of integrating mature media libraries such as FFmpeg under their LGPL-compatible
build configurations. See [docs/licensing.md](docs/licensing.md) for the full
rationale and dependency policy.

## Code of conduct

This project follows the [Contributor Covenant](CODE_OF_CONDUCT.md).
