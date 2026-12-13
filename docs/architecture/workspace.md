# Workspace and crate responsibilities

The workspace is a Cargo virtual workspace. Every crate is small, has a single
responsibility, and declares its dependencies explicitly.

## Dependency rules

1. `beacon-core` depends only on foundational libraries.
2. Domain crates never depend on `beacon-ui` or `beacon-app`.
3. `beacon-command` may depend on domain crates; domain crates never depend on
   `beacon-command`.
4. `beacon-ai` depends on `beacon-command` and exposes serialization only.
5. `beacon-ui` may depend on domain, command, and AI crates.
6. No cycles are permitted.

## Crates

### `beacon-core`

Foundation: typed IDs, `Frame`, `FrameRate`, `TimeRange`, `Resolution`,
`SampleRate`, and core errors. It contains no editing policy.

### `beacon-effects`

Effect metadata and parameter schemas. `EffectDefinition` describes an effect
type; `EffectInstance` is a configured node. `EffectRegistry` ships built-in
definitions (`opacity`, `brightness`, `saturation`, `audio-gain`). Pixel and
sample processing belong to render/audio backends.

### `beacon-media`

`MediaAsset` metadata, `MediaLibrary`, `MediaKind`, audio properties, probe and
decoder traits, the bounded `MediaWorker`, and the default `FfmpegSidecar`
backend. The sidecar covers probing, thumbnails, waveform peaks, and
non-real-time decode. Real-time playback will use a bindings backend behind the
same traits.

### `beacon-audio`

`AudioFormat`, `AudioBuffer`, `Gain`, and deterministic mixing. Useful for
mixdown tests and future playback/export backends.

### `beacon-timeline`

`Timeline`, `Track`, `Clip`, and `TrackKind`. Owns overlap, lock, split, trim,
move, and effect-attachment rules. `Timeline::validate` is the post-load
integrity check.

### `beacon-project`

`Project`, `ProjectSettings`, versioned JSON serialization, media library
ownership, and project-level validation.

### `beacon-render`

`RenderPlan`, `VideoLayer`, `AudioLayer`, `RenderRequest`, `PreviewQuality`, and
the `FrameRenderer` trait. `plan_frame` is pure and testable.

### `beacon-export`

`Container`, `VideoCodec`, `AudioCodec`, `ExportSettings`, `ExportPreset`, and
`ExportJob` with a validated state machine. No encoder is included yet.

### `beacon-command`

`Command` enum, `CommandResult`, `CommandError`, and `Editor` with snapshot-based
undo/redo. This is the only supported project mutation path.

### `beacon-ai`

MCP protocol constants, `ToolDescriptor`, `ToolResponse`, `tool_catalog`,
`server_manifest`, `project_snapshot`, and `execute_tool`. It translates JSON
tool calls into commands.

### `beacon-ui`

Native desktop shell built on `eframe`/`egui`. Panels: toolbar, media bin,
preview, inspector, timeline, status bar. The timeline is painted directly and
dispatches `TimelineAction`s back to the app.

### `beacon-app`

Binary entry point, tracing initialization, and window startup.

## Adding a crate

Create a crate only when a new responsibility has a stable boundary and would
otherwise force unrelated dependencies into an existing crate. Update this file
and add an ADR if the dependency graph changes.
