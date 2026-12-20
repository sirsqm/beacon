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
place it on the timeline without blocking the UI. Phase 1 provides decoded
preview frames; Phase 2 replaces them with composited playback.

## Phase 2 — Preview rendering and playback (foundation complete)

- [x] Implement a CPU compositor over decoded RGBA layers.
- [x] Composite video layers, opacity, brightness, and saturation.
- [x] Implement a frame-accurate monotonic playback clock.
- [x] Add an asynchronous preview render worker with a single-slot queue.
- [x] Drop frames when compositing cannot keep up instead of slowing the clock.
- [x] Implement timeline audio mixing with track mute/solo and `audio-gain`.
- [x] Implement `cpal` audio device output with a lock-free ring buffer.
- [x] Keep playback within the work range and loop on request.
- [ ] Implement the first GPU `FrameRenderer` on `wgpu`.
- [x] Replace per-frame FFmpeg sidecar decode with a streaming decoder.
- [x] Make audio the master clock and compensate for device latency.
- [x] Mix at the device sample rate and channel count so source audio is
  converted during decode.
- [x] Add motion/transform composition.
- [x] Add cross-dissolve transitions.
- [x] Add constant-power audio crossfades.
- [x] Add a histogram scope and peak/RMS audio meters to the preview.
- [ ] Add waveform, vectorscope, false-colour, and loudness (LUFS) scopes.

Exit criteria: smooth preview of a multi-clip timeline with synchronized audio,
at preview quality, without blocking editing. The current CPU path is the
reference implementation; GPU compositing and hardware decode are the next
performance steps.

## Phase 3 — Editing depth

- [x] Duplicate, ripple delete, and source slip edits.
- [x] Roll edits and ripple trimming.
- [x] Slide edits with neighbouring edit-point adjustment.
- [x] Effect keyframe animation with linear, hold, and ease interpolation.
- [x] Cross-dissolve and audio-crossfade transitions with duration editing.
- [x] Single-clip copy, cut, and paste with effects preserved.
- [x] Multi-selection across clips and tracks with batch edits.
- [x] Track mute, solo, lock, and composite-order reordering.
- [x] Timeline markers, marker editing, and clip-edge snapping.
- [x] In/out points and ripple range deletion.
- Compound clips or nested sequences.
- [x] Undo history UI and atomic command grouping.

## Phase 4 — Export (first path complete)

- [x] Select an encoding stack and document licensing (FFmpeg sidecar; ADR 0008).
- [x] Implement render graph execution and audio mixdown.
- [x] Add progress, cancellation, and a deterministic H.264/AAC preset.
- [x] Run export on a background thread so editing stays responsive.
- [x] Validate container/codec combinations before starting.
- [x] Add regression tests with short generated fixtures, including audio muxing.
- [x] Add an export queue with per-job state, retry, and history.
- [ ] Add dedicated fixtures for H.265, VP9, AV1, ProRes, Opus, FLAC, and PCM.
- [ ] Add image-sequence, animated GIF, and audio-only export destinations.
- [ ] Add hardware encoders (NVENC, VideoToolbox, VA-API) behind explicit opt-in.
- [ ] Add render previews and a content-addressed render cache.
- [ ] Add burn-in captions, marker export, and sequence review notes.

Exit criteria: every advertised preset has a generated fixture, a decode check,
and a documented codec/container matrix. A failed job never leaves a partial
output that looks successful.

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
- [x] Add operation grouping and dry-run previews.
- [ ] Add human approval and audit flows for destructive operations.
- [ ] Add export and render-inspection tools.
- [x] Add effect discovery; parameter and keyframe edits use the command tools.
- [ ] Add media organisation, bin search, and asset relinking tools.
- [ ] Add subtitle generation, rough-cut assistance, and transcript alignment as
  optional services, not core dependencies.
- [x] Keep the editor fully functional offline and without AI.

## Feature backlog

This backlog records the remaining work so it is not lost. Items move into a
phase when they have an owner, an acceptance test, and a boundary that fits the
workspace.

### Editing and timeline

- Slide edits are implemented; a slip monitor with previous/current/next frame
  context remains.
- Multi-selection is implemented; linked audio/video selection, sync locks, and
  track targeting remain.
- More transition kinds (dip to black, wipes, slides). Video cross dissolves and
  constant-power audio crossfades, both with source handles and duration
  editing, are implemented.
- Nested sequences, compound clips, and sequence-in-sequence rendering.
- Rate stretch, time remapping, reverse playback, and freeze frames.
- Paste insert, overwrite mode, lift/extract, close-gap commands, and edit
  points selected in trim mode.
- Dynamic trimming while playback runs, with one undo step per committed trim.
- A visible undo history panel and atomic command grouping are implemented;
  history compaction and coalescing remain.
- Keyboard shortcut editor with conflict detection and NLE-style presets.
- Autosave, crash-recovery journal, and atomic multi-version project saves.
- Markers with names, colours, durations, and CSV export.
- Three-point editing with source monitor in/out points.

### Effects, colour, and compositing

- Motion controls: position, scale, and rotation are implemented; anchor point,
  crop, and blend modes remain.
- Blur, sharpen, glow, vignette, keying, and mask/matte effects.
- Colour correction, curves, colour wheels, HSL secondary, and LUT support.
- Linear-light compositing and colour management with explicit input/output
  transforms.
- GPU renderer and CPU/GPU parity tests.
- Keyframe value/velocity graphs and Bezier influence handles.
- Effect presets, favourites, and a searchable effects browser.
- Additional transition definitions and renderers beyond cross dissolve and
  audio crossfade.
- Scopes: histogram is implemented; waveform, vectorscope, and false colour
  remain.

### Audio

- Per-track fader, pan, mute/solo, and per-clip gain controls.
- EQ, high-pass/low-pass, dynamics, limiter, delay, and reverb inserts.
- Sends, submixes, and a master mix bus.
- Track automation in read/latch/touch/write modes.
- Audio clock as the playback master with latency compensation is implemented.
- Resampling, channel mapping, and mono/stereo/surround handling.
- Loudness (ITU-R BS.1770 / EBU R128) and true-peak meters.
- Waveform rendering during playback and sample-accurate scrubbing.

### Media and asset management

- Streaming video decode is implemented through the media backend; hardware
  acceleration and lower-latency bindings decode remain.
- Proxy media generation and background transcoding.
- Image sequences, animated GIF/APNG/WebP clips, and still-image duration rules.
- Camera RAW, additional containers, and explicit codec support matrices.
- Media relinking, bins, collections, search, and duplicate detection.
- Metadata editing, colour space tagging, and audio channel metadata.
- Frame-accurate source frame-rate conversion and variable-frame-rate media.
- Cache management and deterministic eviction policies.

### Export and delivery

- Export queue, job history, and retry are implemented; per-job logs and queue
  persistence remain.
- Presets for YouTube, Vimeo, social formats, and audio-only delivery.
- Hardware encoding and codec/container fixture coverage.
- Image sequences, GIF, WAV, and separate video/audio outputs.
- Render previews, render cache, and partial re-render after edits.
- Burn-in captions, title-safe overlays, and marker/notes export.
- EDL, FCP XML, and other interchange formats.
- Deterministic output verification and checksum tests.

### UI and workflow

- Docking, saved workspaces, and panel layout persistence.
- Source monitor, trim monitor, and multi-viewer layouts.
- Timeline minimap, breadcrumbs, and large-project navigation.
- Accessible focus order, screen-reader labels, and high-contrast themes.
- Localisation and translated documentation.
- Onboarding tour and sample project.
- Theme editor and consistent design tokens.
- Crash reporting with explicit user consent and no silent uploads.

### Platform and operations

- Linux packaging (AppImage/Flatpak) and Windows installer/signing.
- Auto-update with signed manifests and rollback.
- CI artifacts for Windows and Linux builds.
- Reproducible release builds and dependency/license audits.
- Performance benchmarks for decode, composite, mix, and export.
- Memory and GPU budget tracking with regression thresholds.
- Fuzzing for project parsing and untrusted media metadata.
- Golden-frame tests for compositor and colour changes.
- UI tests with `egui_kittest` for critical editing flows.

### AI and automation

- Grouped commands with a preview/dry-run and explicit approval.
- Export and render-inspection tools.
- Effect discovery, parameter, and keyframe tools.
- Media organisation and bin search tools.
- Optional subtitle generation, transcript alignment, and rough-cut assistance.
- MCP resources for render status and export history.
- Authentication and transport hardening before any network MCP transport.

## Reference implementations

[FilmCraft](https://github.com/storytold/filmcraft) is a useful benchmark for the
long-term target: exact integer time, a GPU compositor with a CPU reference
path, audio-clock playback, background export jobs, and a command surface that
agents can drive. Beacon does not copy its code or dependency choices; it uses
the project as a checklist for capabilities and as a reminder that correctness,
observable jobs, and deterministic fixtures matter more than feature count.

## Continuous work

- Performance profiling on large timelines.
- Memory and GPU budget tracking.
- Dependency and license audits.
- Cross-platform packaging and signing.
- Documentation and contributor onboarding.
