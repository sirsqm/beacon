# ADR 0010: Playback, compositing, audio output, and export

- Status: Accepted
- Date: 2026-12-13
- Revised by: [ADR 0011](0011-audio-master-motion-scopes.md) (audio-master playback and device-format mixing),
  [ADR 0013](0013-streaming-video-decode.md) (sequential sidecar streaming), and
  [ADR 0014](0014-export-queue.md) (in-memory export queue)

## Context

Phase 1 delivered media probing, thumbnails, waveform extraction, and paused
preview frames through an FFmpeg sidecar. Phase 2 needs a composited real-time
preview, audio playback, and a real export path. The foundation must stay
platform-independent where possible and must not make the UI own editing or
rendering policy.

The main constraints are:

- The FFmpeg sidecar originally decoded one frame per process invocation. ADR
  0013 adds sequential streaming, but the sidecar is still not an in-process
  low-latency decoder.
- Audio must be mixed deterministically and must not block the UI thread inside
  the device callback.
- Export must be observable, cancellable, and testable without a display server.
- A GPU renderer is the long-term target, but the first implementation must be
  correct and comparable on every CI runner.

## Decision

1. **CPU compositor first.** `beacon-render::CpuCompositor` consumes a
   `FrameSource`, decodes each video layer at the requested output resolution,
   applies opacity, brightness, and saturation, and blends RGBA layers bottom to
   top. `MediaFrameSource` adapts `MediaBackend` and the project media path map
   to that trait, reusing per-clip streaming decoders where available. The
   compositor is the reference path for preview and export.
2. **Wall-clock playback clock.** `beacon-playback::PlaybackClock` advances from
   a monotonic `Instant`. It resolves the frame at an instant and handles
   work-range bounds and looping. The renderer runs asynchronously; when it falls
   behind, frames are dropped rather than slowing the clock.
3. **Single-slot preview worker.** `RenderWorker` owns one background thread and
   a bounded one-job queue. Jobs carry an owned `RenderPlan` and asset path map,
   so the worker never reads the live project. A busy worker is a normal,
   non-fatal result.
4. **Mix then play.** `beacon-audio::mix_timeline` applies track mute/solo, clip
   enablement, source offsets, and `audio-gain`, converts frame boundaries to
   sample positions, and writes one interleaved buffer. `AudioOutput` sends that
   buffer to a `cpal` stream through an `rtrb` ring buffer. The real-time callback
   performs no allocation or locking.
5. **FFmpeg-backed export.** `beacon-export::export_project` renders the selected
   range with the CPU compositor, mixes audio, writes raw RGBA to FFmpeg's
   standard input, and writes interleaved f32 PCM to a temporary file. FFmpeg
   writes to a temporary sibling of the destination, which is renamed into place
   only after a successful encode. The output muxer is selected from the validated
   container, and FFmpeg is polled so cancellation can kill the child during the
   final encode. It reports progress and returns a structured report. The UI runs
   it on a background thread.
6. **Match the project frame rate.** The export runner currently rejects a video
   frame rate that differs from the project frame rate. This keeps frame counts
   and source offsets exact until a deliberate frame-rate conversion stage
   exists.

## Consequences

Positive:

- Preview and export share the same compositor, so a frame looks the same in
  both paths.
- The compositor and mixer are pure enough to test without a window or audio
  device.
- The UI remains responsive during export and never owns render policy.
- A GPU renderer can be added behind the same `RenderPlan` and `FrameSource`
  boundaries.

Negative:

- Per-frame sidecar decode limits real-time playback on long or high-resolution
  timelines.
- Audio is pre-mixed for the selected range; starting playback on a very long
  range can pause briefly.
- The export path is CPU-bound and not yet the fastest encoder path.
- The device sample rate is assumed to match the project sample rate. This was
  revised by ADR 0011, which mixes at the device format and lets the media
  backend convert source audio during decode.

## Alternatives considered

- **GPU-first compositor.** Rejected for the first slice because it would make
  the only correct path depend on a GPU and a windowing stack, which complicates
  headless tests and CI. The CPU path is the reference and fallback.
- **Streaming decoder in the sidecar.** Deferred. It is the right next step for
  playback performance, but it needs its own seek, buffering, and frame-rate
  mapping design.
- **Audio-clock master immediately.** Deferred. A wall-clock video clock plus a
  pre-mixed audio stream is simpler and sufficient for short previews. Audio
  master clock and latency compensation are tracked in the roadmap.
- **Native encoder stack now.** Deferred. FFmpeg already gives a correct,
  inspectable first export path and keeps the repository focused on architecture
  rather than codec implementation.

## References

- [Architecture overview](../architecture/overview.md)
- [Workspace responsibilities](../architecture/workspace.md)
- [Roadmap](../roadmap.md)
- [FilmCraft](https://github.com/storytold/filmcraft) as a long-term benchmark
