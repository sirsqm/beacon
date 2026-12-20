# ADR 0008: FFmpeg sidecar for media ingestion

- Status: Accepted
- Date: 2026-12-13
- Extended by: [ADR 0010](0010-playback-render-export.md), which uses the sidecar
  for scaled preview decode, audio range decode, and export input, and
  [ADR 0013](0013-streaming-video-decode.md), which reuses one FFmpeg process
  for sequential video frames.

## Context

Beacon needs real media ingestion before preview playback or export can be
meaningful. The first milestone must:

- probe common video, audio, and image formats;
- produce thumbnails and waveform peaks;
- keep the UI responsive with background work;
- build on Windows and Linux without a fragile native toolchain;
- preserve a clean boundary for a later real-time decoder.

The realistic options are:

1. **FFmpeg bindings** (`ffmpeg-next`, `rsmpeg`, or similar).
2. **FFmpeg sidecar** using the `ffmpeg` and `ffprobe` executables.
3. **Pure-Rust decoders** such as Symphonia for audio and individual video
   decoders.

### FFmpeg bindings

Strengths:

- Direct access to packets, frames, seeking, and hardware decoding.
- Suitable for real-time playback and frame-accurate scrubbing.
- Avoids process startup per operation.

Costs:

- Requires FFmpeg development headers and libraries at build time.
- Adds platform-specific build configuration on Windows and Linux.
- Pulls unsafe FFI into the dependency graph.
- Complicates CI and contributor setup.
- Licensing depends on how FFmpeg is built and linked.

### FFmpeg sidecar

Strengths:

- No C toolchain or FFmpeg development headers required to compile Beacon.
- Same commands and behavior on Windows and Linux.
- Broad codec coverage immediately.
- Easy to test with generated fixtures.
- Keeps unsafe code out of Beacon's crates.
- A missing binary produces a clear runtime error.

Costs:

- Process startup cost per probe, thumbnail, or waveform operation.
- A new process per frame is unsuitable for real-time playback. A streaming
  decoder can reuse one process, but still lacks in-process packet access.
- Requires shipping or installing FFmpeg at runtime.
- Progress and cancellation are coarser than in-process decoding.

### Pure-Rust decoders

Strengths:

- No external runtime dependency.
- Memory safety and straightforward packaging.

Costs:

- Video codec and container coverage is still uneven for professional media.
- Image, audio, and video paths would need several separate crates.
- Hardware acceleration and colour management would remain difficult.

## Decision

Use the **FFmpeg sidecar** as the Phase 1 ingestion backend. It is implemented in
`beacon-media::FfmpegSidecar` behind the `ffmpeg-sidecar` feature, which is on by
default.

The backend is responsible for:

- probing with `ffprobe -print_format json`;
- decoding thumbnails and preview frames with `ffmpeg` to raw RGBA;
- extracting waveform peaks from mono `f32le` audio, streamed in fixed-size
  chunks so long files do not load their full audio into memory;
- opening sidecar-backed video and audio decoders, including sequential
  streaming video decode through ADR 0013.

All callers use the backend-neutral traits in `beacon-media`:

- `MediaProbe`
- `MediaBackend`
- `VideoDecoder`
- `StreamingVideoDecoder`
- `AudioDecoder`

`AudioDecoder::decode_range` receives the project frame rate explicitly so a
source file's frame rate never changes how timeline ranges map to seconds. No
FFmpeg type or command line leaks into the project format, timeline, command
layer, or UI.

Phase 2 will add an **FFmpeg bindings backend** for real-time frame decoding and
GPU upload behind the same traits. The sidecar remains useful for import,
thumbnail, waveform, and recovery workflows.

## Runtime and licensing

Beacon invokes FFmpeg as a separate process; it does not link FFmpeg into the
Rust binaries. Distributors must still comply with the license of the FFmpeg
build they ship or require. Prefer an LGPL build without GPL-only components for
the default distribution, include the applicable notices, and allow users to
replace the FFmpeg binaries.

## CI and developer setup

- Linux CI installs `ffmpeg` from the distribution packages.
- Windows CI installs FFmpeg through Chocolatey.
- Integration tests generate short fixtures with FFmpeg and skip with an
  explanatory message when the binaries are unavailable.
- `BEACON_FFMPEG` and `BEACON_FFPROBE` can point at explicit binary paths.

## Consequences

- Beacon builds without FFmpeg development libraries.
- Media import, thumbnails, and waveforms work on both primary platforms.
- Sequential preview and export decode reuse one process per active clip.
- The lowest-latency playback path still requires a later bindings backend.
- The sidecar process boundary is explicit, testable, and replaceable.
