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
        PLAYBACK[beacon-playback]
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
    RENDER --> MEDIA
    PLAYBACK --> RENDER
    PLAYBACK --> AUDIO
    PLAYBACK --> PROJECT
    PLAYBACK --> MEDIA
    EXPORT --> RENDER
    EXPORT --> AUDIO
    EXPORT --> PROJECT
    EXPORT --> MEDIA
    AUDIO --> PROJECT
    AUDIO --> MEDIA
    AUDIO --> TIMELINE
    AUDIO --> EFFECTS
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

1. The UI or an AI tool constructs one or more `beacon_command::Command` values.
2. `Editor::execute` applies one command; `Editor::execute_group` applies a
   group against one snapshot.
3. Every command validates IDs, track locks, overlaps, source ranges, and names.
4. On success, one history entry is retained and structured results are returned.
5. On failure, the snapshot is restored, so single commands and groups are atomic.
6. The UI re-renders from the updated project and can inspect labelled history.

The desktop timeline keeps an ordered clip selection set plus a primary clip for
the inspector. Shift/Command-click toggles clips, Select All selects every clip,
and batch delete, duplicate, copy, cut, paste, split, and move operations commit
one command group. The History window lists undo and redo entries and can jump
to an earlier point.

This gives the desktop shell, tests, and automation identical semantics.

## Time and identifiers

- `Frame` is an integer frame count.
- `FrameRate` is a validated rational number, including NTSC rates.
- `TimeRange` is half-open: `[start, start + duration)`.
- `AssetId`, `ClipId`, `TrackId`, `EffectId`, and `TransitionId` are typed UUID
  newtypes.

Floating-point seconds are used only at playback, UI, and export boundaries.
Editing decisions use frames.

## Timeline invariants

- Clips on one track never overlap.
- Adjacent clips are allowed (`end == next.start`).
- Clips have non-zero duration and non-empty names.
- Locked tracks reject structural edits.
- Effect IDs are unique within a clip.
- Transitions only join adjacent clips on video or audio tracks, and the
  transition kind must match the track kind. Their duration fits the outgoing
  clip and the incoming clip's source handles.
- Structural edits prune transitions that no longer satisfy those conditions.
- `Timeline::validate` checks invariants after deserialization.

## Render and audio boundary

`beacon-render::plan_frame` converts the project at a frame into ordered video
and audio layers, including source frame offsets, layer opacity, and effect
chains. Cross dissolves expand into two layers with complementary opacity. The
incoming layer samples source handles before its timeline in point.
`CpuCompositor` consumes a `FrameSource`, decodes each layer at the requested
output resolution, applies layer and effect opacity, brightness/saturation, and
affine transforms, then blends the layers bottom to top. `RgbaHistogram` derives
scope counts from the finished frame. `MediaFrameSource` adapts a `MediaBackend`
and the project media paths to that trait. It keeps a bounded per-clip cache of
streaming decoders, reuses sequential frames, and falls back to per-frame decode
when a backend cannot stream. A future GPU renderer can consume the same
`RenderPlan`.

`beacon-audio` provides deterministic buffer arithmetic, gain, and
`mix_timeline`. The mixer walks audio tracks in order, applies track mute/solo,
clip enablement, `audio-gain`, and source offsets, converts frame boundaries to
sample positions, then mixes decoded ranges into one interleaved buffer. Audio
crossfades add the incoming clip's source handle as a separate segment and apply
constant-power fade envelopes per sample. `MediaAudioSource` adapts a
`MediaBackend` to the mixer.

`beacon-playback` owns real-time concerns: a fallback `PlaybackClock`, a
single-thread `RenderWorker` that composites frames asynchronously, and an
`AudioOutput` that feeds a pre-mixed range to a `cpal` device stream through a
lock-free ring buffer. When audio is active, the device callback position and
reported latency become the playback master; the UI falls back to the wall
clock for silent timelines. The UI submits render jobs, drops stale frames, and
stops audio when playback ends or the timeline changes.

## Media boundary

`beacon-media` owns asset metadata, the media library, and backend-neutral
traits: `MediaProbe`, `MediaBackend`, `VideoDecoder`, `StreamingVideoDecoder`,
and `AudioDecoder`. It also provides a bounded worker that executes probe,
thumbnail, preview-frame, and waveform jobs and returns typed events to the
caller.

The default backend is the FFmpeg sidecar (`FfmpegSidecar`). It shells out to
`ffmpeg` and `ffprobe`, so Beacon builds without FFmpeg development headers and
keeps codec FFI out of the crate graph. The sidecar handles ingestion, scaled
preview decode, audio range decode, and export input. Sequential video frames
use a long-lived FFmpeg process that writes scaled RGBA at the requested frame
rate, so preview and export do not start a process per frame. Preview playback
still drops frames when decode cannot keep up; a future FFmpeg bindings backend
can implement the same traits for lower-latency playback. See
[ADR 0008](../adr/0008-media-backend.md) and
[ADR 0013](../adr/0013-streaming-video-decode.md).

The desktop preview submits the current `RenderPlan` to the playback render
worker and displays the latest completed composite. During playback the audio
device (when present) supplies the playhead; a slow decode drops frames instead
of slowing playback. The preview also draws a histogram and peak/RMS meter and
falls back to an asset thumbnail while the first composite is pending.

Media paths inside the project directory are saved relative to the project file
and resolved against it on load. Media outside the project directory keeps an
absolute path. The document never stores decoded frames or backend-specific
handles.

## Export boundary

`beacon-export` defines validated container/codec settings, presets, an explicit
export job state machine, and an in-memory queue with one active job. The UI
snapshots the project when a job is enqueued, so editing the live document while
a job waits cannot change that job's output. `export_project` renders the
selected range with `CpuCompositor`, mixes audio with `mix_timeline`, and
streams both to an FFmpeg child process. Video is written as raw RGBA to
standard input; audio is written as interleaved f32 PCM to a temporary file.
FFmpeg writes to a temporary sibling of the destination, which is renamed into
place only after a successful encode, so a failed or cancelled job does not
leave a partial output that looks finished. The runner reports progress, honours
a cancellation flag, and returns a structured report. The UI runs one job at a
time on a background thread, polls progress events tagged with the job
identifier, and advances the queue when the active job finishes.

The default preset is H.264/AAC MP4. The settings model already describes other
codecs and containers, but each additional path needs an explicit fixture and
regression test before it is considered supported.

## Threading and performance

The application layer owns the project document on the UI thread. Media work
runs through a bounded worker, preview compositing through `RenderWorker`, and
export through a dedicated background thread, with one active export job from
the in-memory queue. These rules keep the boundary predictable:

- The project document remains owned by one thread or actor.
- Media decoding, rendering, and encoding run on worker threads and communicate
  through explicit requests and results.
- UI never blocks on media I/O or export; audio pre-mixing is the one deliberate
  exception in the current preview path.
- Shared immutable snapshots are preferred over shared mutable state.
- Render jobs carry an owned `RenderPlan` and asset path map, so the worker never
  reads the live document.

See [ADR 0002](../adr/0002-workspace-boundaries.md) for the boundary rationale and
[workspace.md](workspace.md) for crate-level details.
