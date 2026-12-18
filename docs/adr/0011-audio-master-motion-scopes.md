# ADR 0011: Audio-master playback, motion transforms, and preview scopes

- Status: Accepted
- Date: 2026-12-13
- Revises: [ADR 0010](0010-playback-render-export.md)

## Context

ADR 0010 established a wall-clock playback clock, a pre-mixed `cpal` audio
stream, and a CPU compositor. That was the right first slice, but it left three
observable gaps:

- Video could drift from audio because the two paths used independent clocks.
- The device sample rate and channel count were assumed to match the project.
- The compositor had no motion controls, and the preview had no signal
  monitoring.

The next slice must close those gaps without making the UI own render policy or
making headless tests depend on a display server or GPU.

## Decision

1. **Audio output is the playback master when available.**
   `beacon-playback::AudioClock` derives the playhead from device callback
   timestamps, the number of frames consumed by the callback, and the reported
   device latency. The UI uses `AudioOutput::position` while a stream is active
   and falls back to `PlaybackClock` when there is no audio output. Both paths
   share the same `PlaybackPosition` shape and work-range semantics.
2. **The device format is authoritative.**
   `AudioOutput` opens the default device at its native sample rate and channel
   count instead of forcing the project sample rate. The mixer requests that
   format from `MediaAudioSource`, so FFmpeg performs the rate and channel
   conversion while decoding the source range. A dedicated resampler is still
   the right long-term solution for streaming playback, but it is no longer
   required for correctness with a pre-mixed range.
3. **Motion is a normal effect instance.**
   The built-in `transform` effect exposes `x`, `y`, `scale`, and `rotation`
   parameters. `CpuCompositor` applies the affine transform around the layer
   centre with bilinear sampling. Because it is an `EffectInstance`, it supports
   the same parameter validation, keyframes, enable/disable state, undo, and MCP
   command surface as opacity, brightness, and saturation.
4. **Scopes are derived from rendered output.**
   `beacon-render::RgbaHistogram` counts red, green, blue, and Rec. 709 luma
   buckets from the composited frame. `AudioClock` records the peak and RMS
   levels of each callback block, and `AudioOutput::levels` exposes the latest
   snapshot. The preview paints the histogram and peak/RMS meter as an overlay;
   no scope state is stored in the project.
5. **Slide edits move neighbouring edit points.**
   `Timeline::slide_clip` keeps the selected clip's duration and source range,
   extends or shortens the previous clip's out point, and moves the next clip's
   in point and source offset. The command layer validates asset handles before
   mutating and returns the affected clips.

## Consequences

Positive:

- Video follows the audio device instead of drifting against it.
- Preview audio works on devices whose native rate or channel count differs from
  the project settings.
- Motion and keyframes use the existing effect pipeline, so preview and export
  stay consistent.
- Histogram and meter snapshots are cheap, testable, and do not mutate project
  state.
- Slide edits are undoable and use the same validation boundary as other trims.

Negative:

- The audio clock depends on device timestamps being monotonic and meaningful;
  the wall-clock fallback remains necessary for silent timelines and test
  environments without an audio device.
- Histogram and peak/RMS metering are not yet a full scope suite. Vectorscope,
  waveform, false colour, and ITU-R BS.1770 loudness remain roadmap work.
- Pre-mixed audio still has a start-up cost proportional to the playback range.
- Motion uses bilinear sampling in the CPU compositor; GPU compositing and
  higher-quality scaling are future work.

## Alternatives considered

- **Keep the wall clock and nudge it from audio.** Rejected because the
  correction logic would be another source of drift and would complicate seek
  and loop behaviour. Using the device callback position directly is simpler.
- **Force the project sample rate on the device.** Rejected because many devices
  reject unsupported rates and because the backend already supports target-format
  decode.
- **Implement motion in the UI layer.** Rejected because export, preview, and
  future GPU rendering must share one transform definition.
- **Add a full scope suite at once.** Deferred. A histogram and peak/RMS meter
  provide immediate feedback with a small, testable boundary; loudness and
  vectorscope need their own standards and fixtures.

## References

- [Architecture overview](../architecture/overview.md)
- [Workspace responsibilities](../architecture/workspace.md)
- [Roadmap](../roadmap.md)
