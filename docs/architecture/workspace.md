# Workspace and crate responsibilities

The workspace is a Cargo virtual workspace. Every crate is small, has a single
responsibility, and declares its dependencies explicitly.

## Dependency rules

1. `beacon-core` depends only on foundational libraries.
2. Domain crates never depend on `beacon-ui` or `beacon-app`.
3. `beacon-command` may depend on domain crates; domain crates never depend on
   `beacon-command`.
4. `beacon-ai` depends on `beacon-command` and `beacon-effects` and exposes
   serialization and tool dispatch without depending on a UI.
5. `beacon-mcp` depends on `beacon-ai`, `beacon-command`, and `beacon-project`;
   it never depends on `beacon-ui` or `beacon-app`.
6. `beacon-playback` depends on render, audio, media, project, and core. It is
   platform-facing but UI-independent.
7. `beacon-export` depends on render, audio, media, project, and core. It runs
   the FFmpeg sidecar and never depends on the UI or playback.
8. `beacon-ui` may depend on domain, command, playback, export, and AI crates.
9. No cycles are permitted.

## Crates

### `beacon-core`

Foundation: typed IDs, `Frame`, `FrameRate`, `TimeRange`, `Resolution`,
`SampleRate`, and core errors. It contains no editing policy.

### `beacon-effects`

Effect metadata and parameter schemas. `EffectDefinition` describes an effect
type; `EffectInstance` is a configured node. `EffectRegistry` ships built-in
definitions (`opacity`, `brightness`, `saturation`, `transform`, `audio-gain`). Instances
store source-relative `Keyframe` tracks and evaluate them with linear, hold, or
ease interpolation. Pixel and sample processing belong to render/audio backends.

### `beacon-media`

`MediaAsset` metadata, `MediaLibrary`, `MediaKind`, audio properties, probe and
decoder traits, the bounded `MediaWorker`, and the default `FfmpegSidecar`
backend. The sidecar covers probing, thumbnails, preview frames, waveform peaks,
scaled frame decode, target-format audio range decode, and sequential streaming
video decode through `StreamingVideoDecoder`. A future bindings backend can
implement the same traits for lower-latency playback.

### `beacon-audio`

`AudioFormat`, `AudioBuffer`, `Gain`, `AudioSource`, `MediaAudioSource`, and
`mix_timeline`. The mixer is deterministic and testable: it applies track
mute/solo, clip enablement, source offsets, `audio-gain`, and constant-power
audio crossfade envelopes, then mixes into one interleaved buffer. Device output
lives in `beacon-playback`.

### `beacon-timeline`

`Timeline`, `Track`, `Clip`, `Transition`, and `TrackKind`. Owns overlap, lock,
track mute/solo state, track reordering, split, trim, move, effect-attachment,
and transition rules. `Timeline::validate` is the post-load integrity check.

### `beacon-project`

`Project`, `ProjectSettings`, versioned JSON serialization, media library
ownership, and project-level validation. Saving rewrites media paths inside the
project directory as relative paths; loading resolves them against the project
file.

### `beacon-render`

`RenderPlan`, `VideoLayer`, `AudioLayer`, `RenderRequest`, `PreviewQuality`, the
`FrameRenderer` trait, `FrameSource`, `MediaFrameSource`, and `CpuCompositor`.
`plan_frame` is pure and testable. `CpuCompositor` applies opacity, brightness,
saturation, and affine transforms, then blends RGBA layers bottom to top; it is
the reference path for preview and export. `MediaFrameSource` keeps a bounded
per-clip cache of streaming decoders and falls back to per-frame decode when a
backend cannot stream. `RgbaHistogram` derives preview scope data from a
composited frame without touching project state.

### `beacon-playback`

`PlaybackClock` (wall-clock fallback with work-range looping), `RenderWorker`
(one background compositor thread with a single-slot queue), and `AudioOutput`
(pre-mixed `cpal` stream fed through a lock-free `rtrb` ring buffer). When audio
is active, `AudioClock` derives the playhead from device callbacks and
latency; `AudioOutput::levels` exposes peak/RMS metering. The crate keeps
real-time policy out of the UI and out of the domain model.

### `beacon-export`

`Container`, `VideoCodec`, `AudioCodec`, `ExportSettings`, `ExportPreset`,
`ExportJob` with a validated state machine, `ExportQueue` for ordered jobs with
retry and history, and `export_project`. The runner composites frames, mixes
audio, writes raw inputs to FFmpeg, reports progress, and supports cancellation.
The queue allows one active job at a time; the UI owns the project snapshot for
each queued job. The default supported preset is H.264/AAC MP4; other settings
are modelled and validated but require dedicated regression fixtures.

### `beacon-command`

`Command` enum, `CommandResult`, `CommandBatchResult`, `CommandError`, and
`Editor` with snapshot-based undo/redo. `Editor::execute_group` applies commands
atomically as one history entry and rolls back on failure. History entries carry
summaries and command counts, with depth jumps for the history UI. Timeline
operations include split, trim, roll, ripple trim, move, duplicate, insert/copy,
ripple delete, source slip, slide, track mute/solo/lock, track reordering, marker
management, in/out work-range selection, and ripple range deletion. Effect
parameter keyframes are edited through the same command path. This is the only
supported editing mutation path.

### `beacon-ai`

MCP protocol constants, `ToolDescriptor`, `ToolResponse`, `tool_catalog`,
`server_manifest`, `project_snapshot`, and `execute_tool`. It translates JSON
tool calls into commands and command groups, exposes effect discovery, validates
single commands and groups, and exposes history and undo/redo tools.

### `beacon-mcp`

Standalone MCP stdio server. It owns one `Editor` session, negotiates a protocol
revision, advertises the `beacon-ai` catalog, serves read-only project resources,
and executes tool calls. It has no UI, network listener, or shell access.

### `beacon-ui`

Native desktop shell built on `eframe`/`egui`. Panels: toolbar, media bin,
preview, inspector, timeline, status bar. The preview submits `RenderPlan`s to
the playback render worker, displays the latest composite, and overlays a
histogram and peak/RMS audio meter. The timeline is painted directly and
dispatches `TimelineAction`s back to the app. The media bin
manages track state and unused-asset removal. The inspector edits clip names,
project settings, and effect keyframes at the playhead. Playback can loop within
the work range, starts audio when the timeline has audio clips, and stops when
the user seeks or edits. The timeline supports multi-selection, grouped dragging,
and batch edits. The History window shows labelled undo and redo entries. The
toolbar starts a background export and shows progress or a cancel action.

### `beacon-app`

Binary entry point, tracing initialization, and window startup. The package is
`beacon-app` and the installed binary is `beacon`.

## Adding a crate

Create a crate only when a new responsibility has a stable boundary and would
otherwise force unrelated dependencies into an existing crate. Update this file
and add an ADR if the dependency graph changes.
