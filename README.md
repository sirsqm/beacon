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
with an interactive timeline, real media ingestion through FFmpeg, and the test
and CI infrastructure needed to grow safely. Preview compositing, real-time
playback, audio output, and export are not implemented yet.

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
- Frame-accurate time, typed identifiers, and validated timeline edits.
- Project documents with versioned JSON serialization and round-trip tests.
- A structured command layer with validation, structured results, and undo/redo.
- An MCP-ready tool catalog and JSON command bridge.
- Real media import through an FFmpeg sidecar: probing, metadata, thumbnails,
  waveform peaks, and background worker execution.
- Native open/save/import file dialogs.
- A native desktop shell built with `eframe`/`egui` and `wgpu`:
  media bin with thumbnails and waveforms, preview plan, inspector, effect
  controls, and an interactive timeline with scrubbing, selection, splitting,
  trimming, and track controls.
- Formatting, linting, documentation, test, and cross-platform CI configuration.

## Not implemented yet

Beacon does **not** play or encode media yet. The preview panel shows a decoded
thumbnail for the active video layer rather than a real-time composited frame.
GPU compositing, audio device output, playback clocks, and export encoding are
planned roadmap items. The FFmpeg sidecar is an ingestion backend; real-time
playback will use an FFmpeg bindings backend behind the same traits.

## Architecture at a glance

```mermaid
flowchart TD
    UI[beacon-ui<br/>desktop shell] --> CMD[beacon-command<br/>commands + undo]
    AI[beacon-ai<br/>MCP tool bridge] --> CMD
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
on the UI, and the UI does not own editing state. Every mutation is a
`beacon_command::Command`, which is also the surface exposed to future AI agents.

## Workspace

| Crate | Responsibility |
| --- | --- |
| `beacon-core` | Typed IDs, frame-accurate time, ranges, resolutions, core errors |
| `beacon-effects` | Effect definitions, parameter schemas, registry |
| `beacon-media` | Media metadata, probing, thumbnails, waveforms, decoder traits, worker |
| `beacon-audio` | Audio formats, buffers, gain, deterministic mixing |
| `beacon-timeline` | Tracks, clips, overlap validation, trim/split/move operations |
| `beacon-project` | Project settings, document model, versioned JSON persistence |
| `beacon-render` | Frame planning, preview quality, renderer interface |
| `beacon-export` | Export presets, container/codec validation, job lifecycle |
| `beacon-command` | Serializable editing commands, results, undo/redo editor |
| `beacon-ai` | MCP tool catalog, project snapshots, JSON command bridge |
| `beacon-ui` | Desktop UI built on `eframe`/`egui` |
| `beacon-app` | Application entry point and logging |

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
and press Play to scrub the preview plan. The preview shows the active video
layer's thumbnail until real-time compositing lands.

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

The AI layer is intentionally a bridge, not a model integration. `beacon-ai`
exposes a stable tool catalog:

- `beacon_get_project` — read-only project snapshot.
- `beacon_list_commands` — discover supported editing commands.
- `beacon_execute_command` — apply one validated, undoable command.

Because commands are serializable and UI-independent, a future MCP server can
drive the same editing paths as the desktop shell. See
[docs/architecture/ai-integration.md](docs/architecture/ai-integration.md).

## Documentation

- [Architecture overview](docs/architecture/overview.md)
- [Workspace and crate responsibilities](docs/architecture/workspace.md)
- [Project format](docs/architecture/project-format.md)
- [AI and MCP integration](docs/architecture/ai-integration.md)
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
