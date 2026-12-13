# ADR 0006: Media pipeline selection deferred

- Status: Partially superseded by ADR 0008 (ingestion backend selected; playback backend remains deferred)
- Date: 2026-12-13

## Context

Beacon will need demuxing, decoding, resampling, colour conversion, GPU upload,
encoding, and muxing. The ecosystem offers FFmpeg bindings, platform frameworks,
and pure-Rust crates. Each option differs in licensing, codec coverage, build
complexity, and safety.

Committing prematurely would hard-code a backend into the project model.

## Decision

Defer the concrete media backend. Define a stable boundary now:

- `beacon-media::MediaProbe` for metadata inspection.
- `beacon-render::FrameRenderer` for visual output.
- `beacon-audio::AudioBuffer` for deterministic audio arithmetic.
- `beacon-export` settings and job lifecycle for encoding requests.

The demo uses metadata-only assets. No decoder or encoder is claimed to work.

## Evaluation criteria for the future decision

- Windows-first support with Linux parity.
- Codec coverage for common editing formats.
- Hardware acceleration path.
- Licensing and redistribution constraints.
- Build complexity and CI reliability.
- Memory safety and crash isolation.
- Seek accuracy and timestamp handling.
- Active maintenance and community support.

## Candidate directions

- FFmpeg (LGPL build) with Rust bindings for broad coverage.
- Platform decoders (Media Foundation on Windows, VA-API/V4L2 on Linux).
- Pure-Rust decoders for selected formats, with FFmpeg as a fallback.

The chosen combination must be recorded in a new ADR with licensing and
packaging consequences.

## Consequences

- The foundation can be built and tested without native media dependencies.
- The UI currently shows a render plan rather than decoded frames.
- A future backend must map decoded frames and audio into the existing layer and
  buffer types.
