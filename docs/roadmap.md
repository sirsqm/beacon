# Roadmap

The roadmap is directional, not a promise of dates. Each phase should leave the
repository buildable, tested, and documented.

## Phase 0 — Foundation (complete)

- [x] Cargo workspace and crate boundaries
- [x] Typed IDs, frame-accurate time, validated timeline model
- [x] Versioned project format
- [x] Command layer with undo/redo
- [x] MCP-ready tool catalog
- [x] Desktop shell with media bin, preview plan, inspector, timeline
- [x] Formatting, linting, tests, documentation, Windows/Linux CI

Exit criteria: `cargo test`, `cargo clippy -D warnings`, and the desktop shell
run on Windows and Linux.

## Phase 1 — Real media ingestion (complete)

- [x] Select the ingestion backend in an ADR (FFmpeg sidecar; see ADR 0008).
- [x] Implement probing for common video, audio, and image formats.
- [x] Generate thumbnails and waveform peaks in a bounded worker.
- [x] Support imported files in the media bin alongside the demo project.
- [x] Add explicit, tested error handling for corrupt or unsupported media.
- [x] Add a frame cache and preview frame pipeline on top of the decoder traits.
- [x] Persist and resolve media paths relative to the project file.

Exit criteria: import a real file, see its metadata, thumbnail, and waveform, and
place it on the timeline without blocking the UI. The preview panel decodes
frames at the paused playhead and caches them; real-time playback remains Phase 2.

## Phase 2 — Preview rendering and playback

- Implement the first `FrameRenderer` on `wgpu`.
- Composite video layers, opacity, and basic colour effects.
- Implement audio device output and an audio clock.
- [x] Work-range playback bounds and loop toggle.
- [ ] Frame-accurate playback clock and frame dropping.
- Introduce preview quality scaling and frame dropping policy.

Exit criteria: smooth preview of a multi-clip timeline with synchronized audio.

## Phase 3 — Editing depth

- [x] Duplicate, ripple delete, and source slip edits.
- [x] Roll edits and ripple trimming.
- [ ] Slide edits.
- [x] Effect keyframe animation with linear, hold, and ease interpolation.
- [ ] Transitions.
- [x] Single-clip copy, cut, and paste with effects preserved.
- [ ] Multi-selection.
- [x] Track mute, solo, lock, and composite-order reordering.
- [x] Timeline markers, marker editing, and clip-edge snapping.
- [x] In/out points and ripple range deletion.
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

- [x] Ship a standalone MCP server binary over stdio (see ADR 0009).
- [x] Expose the command tools and project open/save tools.
- [x] Expose read-only resources for project inspection.
- [x] Expose undo and redo tools.
- [x] Expose command validation without mutating the project.
- [ ] Add operation grouping and human approval flows.
- [ ] Add subtitle generation, rough-cut assistance, and media organisation as
  optional services, not core dependencies.
- [x] Keep the editor fully functional offline and without AI.

## Continuous work

- Performance profiling on large timelines.
- Memory and GPU budget tracking.
- Dependency and license audits.
- Cross-platform packaging and signing.
- Documentation and contributor onboarding.
