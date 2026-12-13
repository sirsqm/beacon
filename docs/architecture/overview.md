# Architecture overview

Beacon is structured around a platform-independent editing core and thin,
replaceable boundaries for UI, media I/O, rendering, audio, and export.

## Goals

- Keep project data and editing rules independent of the UI toolkit.
- Make every edit explicit, validated, serializable, and undoable.
- Allow media, render, audio, and export backends to evolve independently.
- Support AI agents through a stable command, tool, and resource surface.
- Prefer frame-accurate integer time and typed identifiers over ad-hoc values.

## Layering

```mermaid
flowchart TB
    subgraph Presentation
        UI[beacon-ui]
        APP[beacon-app]
    end
    subgraph Automation
        MCP[beacon-mcp]
        AI[beacon-ai]
        CMD[beacon-command]
    end
    subgraph Domain
        PROJECT[beacon-project]
        TIMELINE[beacon-timeline]
        MEDIA[beacon-media]
        EFFECTS[beacon-effects]
        RENDER[beacon-render]
        EXPORT[beacon-export]
        AUDIO[beacon-audio]
    end
    subgraph Foundation
        CORE[beacon-core]
    end

    APP --> UI
    UI --> CMD
    UI --> AI
    MCP --> AI
    AI --> CMD
    CMD --> PROJECT
    PROJECT --> TIMELINE
    PROJECT --> MEDIA
    TIMELINE --> EFFECTS
    RENDER --> PROJECT
    EXPORT --> PROJECT
    TIMELINE --> CORE
    MEDIA --> CORE
    EFFECTS --> CORE
    AUDIO --> CORE
    PROJECT --> CORE
```

Dependencies point inward. `beacon-core` has no knowledge of editing, media, or
UI. `beacon-project` owns the document. `beacon-command` is the only supported
editing mutation path; project open and save replace or persist the document.
`beacon-ui` renders state and dispatches commands; it does not own a second copy
of editing logic.

## Editing flow

1. The UI or an AI tool constructs a `beacon_command::Command`.
2. `Editor::execute` snapshots the project and applies the command.
3. The command validates IDs, track locks, overlaps, source ranges, and names.
4. On success, the snapshot is retained for undo and the result is returned as
   structured data.
5. On failure, the snapshot is restored, so commands are atomic.
6. The UI re-renders from the updated project.

This gives the desktop shell, tests, and automation identical semantics.

## Time and identifiers

- `Frame` is an integer frame count.
- `FrameRate` is a validated rational number, including NTSC rates.
- `TimeRange` is half-open: `[start, start + duration)`.
- `AssetId`, `ClipId`, `TrackId`, and `EffectId` are typed UUID newtypes.

Floating-point seconds are used only at playback, UI, and export boundaries.
Editing decisions use frames.

## Timeline invariants

- Clips on one track never overlap.
- Adjacent clips are allowed (`end == next.start`).
- Clips have non-zero duration and non-empty names.
- Locked tracks reject structural edits.
- Effect IDs are unique within a clip.
- `Timeline::validate` checks invariants after deserialization.

## Render and audio boundary

`beacon-render::plan_frame` converts the project at a frame into ordered video
and audio layers, including source frame offsets and effect chains. A renderer
implements `FrameRenderer`; it does not interpret tracks or clips.

`beacon-audio` provides deterministic buffer and gain arithmetic. Device output,
resampling, and clock synchronization are future backend responsibilities.

## Media boundary

`beacon-media` owns asset metadata, the media library, and backend-neutral
traits: `MediaProbe`, `MediaBackend`, `VideoDecoder`, and `AudioDecoder`. It also
provides a bounded worker that executes probe, thumbnail, preview-frame, and
waveform jobs and returns typed events to the caller.

The default backend is the FFmpeg sidecar (`FfmpegSidecar`). It shells out to
`ffmpeg` and `ffprobe`, so Beacon builds without FFmpeg development headers and
keeps unsafe FFI out of the crate graph. The sidecar is intended for ingestion,
not real-time playback; a future FFmpeg bindings backend will implement the same
traits for playback and frame-accurate decoding. See
[ADR 0008](../adr/0008-media-backend.md).

The desktop preview requests decoded frames at the paused playhead and keeps a
bounded texture cache. While playback runs it reuses cached frames or falls back
to the asset thumbnail; real-time compositing is Phase 2 work.

Media paths inside the project directory are saved relative to the project file
and resolved against it on load. Media outside the project directory keeps an
absolute path. The document never stores decoded frames or backend-specific
handles.

## Export boundary

`beacon-export` defines validated container/codec settings, presets, and an
explicit export job state machine. An encoder backend will consume these types;
the current crate does not claim to encode media.

## Threading and performance

The application layer owns the project document on the UI thread. Media work
already runs through a bounded worker, and future work will follow these rules:

- The project document remains owned by one thread or actor.
- Media decoding, rendering, and encoding run on worker threads and communicate
  through explicit requests and results.
- UI never blocks on media I/O or export.
- Shared immutable snapshots are preferred over shared mutable state.

See [ADR 0002](../adr/0002-workspace-boundaries.md) for the boundary rationale and
[workspace.md](workspace.md) for crate-level details.
