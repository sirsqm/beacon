# Roadmap

The roadmap is directional, not a promise of dates. Each phase should leave the
repository buildable, tested, and documented.

## Phase 0 — Foundation (current)

- [x] Cargo workspace and crate boundaries
- [x] Typed IDs, frame-accurate time, validated timeline model
- [x] Versioned project format
- [x] Command layer with undo/redo
- [x] MCP-ready tool catalog
- [x] Desktop shell with media bin, preview plan, inspector, timeline
- [x] Formatting, linting, tests, documentation, Windows/Linux CI

Exit criteria: `cargo test`, `cargo clippy -D warnings`, and the desktop shell
run on Windows and Linux.

## Phase 1 — Real media ingestion

- Evaluate and select a decoding stack (FFmpeg bindings versus pure-Rust
  decoders) in an ADR.
- Implement `MediaProbe` for common video, audio, and image formats.
- Generate thumbnails and waveform peaks in a worker pool.
- Replace metadata-only demo assets with imported files.
- Add explicit, tested error handling for corrupt or unsupported media.

Exit criteria: import a real file, see its metadata, thumbnail, and waveform, and
place it on the timeline without blocking the UI.

## Phase 2 — Preview rendering and playback

- Implement the first `FrameRenderer` on `wgpu`.
- Composite video layers, opacity, and basic colour effects.
- Implement audio device output and an audio clock.
- Add frame-accurate play, pause, scrub, and loop.
- Introduce preview quality scaling and frame dropping policy.

Exit criteria: smooth preview of a multi-clip timeline with synchronized audio.

## Phase 3 — Editing depth

- Ripple, roll, slip, and slide edits.
- Transitions and keyframes.
- Multi-selection and clipboard operations.
- Markers, in/out points, and snapping.
- Compound clips or nested sequences.
- Undo history UI and command grouping.

## Phase 4 — Export

- Select an encoding stack and document licensing.
- Implement render graph execution and audio mixdown.
- Add export queue, cancellation, progress, and deterministic presets.
- Validate container/codec combinations against real encoders.
- Add regression tests with short generated fixtures.

## Phase 5 — Professional workflow

- Colour management and LUT support.
- Proxy media and background transcoding.
- Subtitle and caption tracks.
- Plugin or effect extension model.
- Autosave, crash recovery, and project backups.
- Accessibility, keyboard-driven editing, and localisation.

## Phase 6 — AI and MCP

- Ship a standalone MCP server binary over stdio and/or local transport.
- Expose read-only resources and the command tools.
- Add operation grouping and human approval flows.
- Add subtitle generation, rough-cut assistance, and media organisation as
  optional services, not core dependencies.
- Keep the editor fully functional offline and without AI.

## Continuous work

- Performance profiling on large timelines.
- Memory and GPU budget tracking.
- Dependency and license audits.
- Cross-platform packaging and signing.
- Documentation and contributor onboarding.
