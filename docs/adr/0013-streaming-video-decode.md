# ADR 0013: Streaming video decode through the media backend

## Status

Accepted.

## Context

The FFmpeg sidecar originally decoded one frame per request by starting a new
`ffmpeg` process, seeking, decoding, and exiting. That kept the media boundary
simple, but it paid process startup and seek costs for every preview and export
frame. Sequential playback and export therefore left a large performance gap
without changing the project model or compositor.

Beacon still wants to avoid C FFI and unsafe code in its own crates. The
solution must:

- reuse one decoder for sequential frames;
- support seeking when the playhead jumps;
- keep output resolution and frame rate under the caller's control;
- bound the number of open processes;
- leave room for a future bindings or hardware backend.

## Decision

Add a backend-neutral `StreamingVideoDecoder` trait to `beacon-media`:

- `next_frame` reports the next frame in display order;
- `decode_next` returns the next `DecodedFrame`;
- `seek` restarts the stream at a requested frame.

`MediaBackend::open_video_stream` creates a decoder at a start frame. Its
default implementation returns `MediaError::StreamingUnavailable`, so existing
backends keep working and callers can fall back to per-frame decode.

The FFmpeg sidecar implements the trait with a long-lived child process that
writes raw RGBA frames to stdout. The command applies the requested output
scale, letterboxes to preserve the source aspect ratio, and normalizes frames
to the requested project frame rate:

```text
ffmpeg -ss <seconds> -i <input> -an -sn \
  -vf "scale=<w>:<h>:force_original_aspect_ratio=decrease:flags=lanczos,pad=<w>:<h>:(ow-iw)/2:(oh-ih)/2:color=black,fps=<num>/<den>" \
  -f rawvideo -pix_fmt rgba -
```

Frames are read in fixed-size RGBA buffers. A seek drops the process and starts
a new one at the target timestamp. The stream is closed when the decoder is
dropped.

`beacon-render::MediaFrameSource` keeps a small least-recently-used cache of
streams, keyed by clip, output resolution, and frame rate. Per-clip keys let two
layers reuse the same asset without sharing a cursor. Sequential requests reuse
the stream. Small forward jumps skip frames; larger jumps or backward seeks
restart it. The cache is bounded to eight decoders. If a backend reports
`StreamingUnavailable`, the source records that decision and uses per-frame
decode for that key. The FFmpeg backend reports still images as unavailable so
image clips keep using per-frame decode.

## Consequences

- Preview and export decode sequentially through one FFmpeg process per active
  clip instead of one process per frame.
- Audio decoding remains range-based; this ADR is about video frames only.
- The stream is normalized to the project frame rate, so source and timeline
  frame-rate differences are handled before compositing.
- Process memory and file descriptors are bounded by the cache size.
- The sidecar still requires FFmpeg at runtime and does not provide hardware
  decode. A bindings or platform backend can implement the same trait later.
- The first frame after a seek still pays process startup and keyframe seek
  costs. A future backend can reduce that latency without changing callers.
