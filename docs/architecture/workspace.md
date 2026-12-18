# Workspace and crate responsibilities

The workspace is a Cargo virtual workspace. Every crate is small, has a single
responsibility, and declares its dependencies explicitly.

## Dependency rules

1. `beacon-core` depends only on foundational libraries.
2. Domain crates never depend on `beacon-ui` or `beacon-app`.
3. `beacon-command` may depend on domain crates; domain crates never depend on
   `beacon-command`.
4. `beacon-ai` depends on `beacon-command` and exposes serialization and tool
   dispatch without depending on a UI.
5. `beacon-mcp` depends on `beacon-ai`, `beacon-command`, and `beacon-project`;
   it never depends on `beacon-ui` or `beacon-app`.
6. `beacon-ui` may depend on domain, command, and AI crates.
7. No cycles are permitted.

## Crates

### `beacon-core`

Foundation: typed IDs, `Frame`, `FrameRate`, `TimeRange`, `Resolution`,
`SampleRate`, and core errors. It contains no editing policy.

### `beacon-effects`

Effect metadata and parameter schemas. `EffectDefinition` describes an effect
type; `EffectInstance` is a configured node. `EffectRegistry` ships built-in
definitions (`opacity`, `brightness`, `saturation`, `audio-gain`). Instances
store source-relative `Keyframe` tracks and evaluate them with linear, hold, or
ease interpolation. Pixel and sample processing belong to render/audio backends.

### `beacon-media`

`MediaAsset` metadata, `MediaLibrary`, `MediaKind`, audio properties, probe and
decoder traits, the bounded `MediaWorker`, and the default `FfmpegSidecar`
backend. The sidecar covers probing, thumbnails, preview frames, waveform peaks,
and non-real-time decode. Real-time playback will use a bindings backend behind
the same traits.

### `beacon-audio`

`AudioFormat`, `AudioBuffer`, `Gain`, and deterministic mixing. Useful for
mixdown tests and future playback/export backends.

### `beacon-timeline`

`Timeline`, `Track`, `Clip`, and `TrackKind`. Owns overlap, lock, track
mute/solo state, track reordering, split, trim, move, and effect-attachment
rules. `Timeline::validate` is the post-load integrity check.

### `beacon-project`

`Project`, `ProjectSettings`, versioned JSON serialization, media library
ownership, and project-level validation. Saving rewrites media paths inside the
project directory as relative paths; loading resolves them against the project
file.

### `beacon-render`

`RenderPlan`, `VideoLayer`, `AudioLayer`, `RenderRequest`, `PreviewQuality`, and
the `FrameRenderer` trait. `plan_frame` is pure and testable.

### `beacon-export`

`Container`, `VideoCodec`, `AudioCodec`, `ExportSettings`, `ExportPreset`, and
`ExportJob` with a validated state machine. No encoder is included yet.

### `beacon-command`

`Command` enum, `CommandResult`, `CommandError`, and `Editor` with snapshot-based
undo/redo. Timeline operations include split, trim, roll, ripple trim, move,
duplicate, insert/copy, ripple delete, source slip, track mute/solo/lock,
track reordering, marker management, in/out work-range selection, and ripple
range deletion. Effect parameter keyframes are edited through the same command
path. This is the only supported editing mutation path.

### `beacon-ai`

MCP protocol constants, `ToolDescriptor`, `ToolResponse`, `tool_catalog`,
`server_manifest`, `project_snapshot`, and `execute_tool`. It translates JSON
tool calls into commands and exposes validation and undo/redo tools.

### `beacon-mcp`

Standalone MCP stdio server. It owns one `Editor` session, negotiates a protocol
revision, advertises the `beacon-ai` catalog, serves read-only project resources,
and executes tool calls. It has no UI, network listener, or shell access.

### `beacon-ui`

Native desktop shell built on `eframe`/`egui`. Panels: toolbar, media bin,
preview, inspector, timeline, status bar. The preview requests decoded frames
from the media worker and keeps a bounded texture cache. The timeline is painted
directly and dispatches `TimelineAction`s back to the app. The media bin manages
track state and unused-asset removal. The inspector edits clip names, project
settings, and effect keyframes at the playhead. Playback can loop within the
work range, and the timeline supports zoom-to-fit and previous/next clip
navigation.

### `beacon-app`

Binary entry point, tracing initialization, and window startup. The package is
`beacon-app` and the installed binary is `beacon`.

## Adding a crate

Create a crate only when a new responsibility has a stable boundary and would
otherwise force unrelated dependencies into an existing crate. Update this file
and add an ADR if the dependency graph changes.
