# Testing strategy

Beacon treats the editing model as the primary correctness boundary. Tests focus
on invariants, command semantics, serialization, and pure planning functions.

## Layers

### Unit tests

Each crate contains focused unit tests next to the code:

- `beacon-core`: frame-rate validation, half-open ranges, timecode, conversions.
- `beacon-effects`: registry uniqueness, parameter defaults and validation.
- `beacon-media`: library identity and removal rules, metadata validation,
  FFmpeg JSON parsing, and sidecar integration tests with generated fixtures.
- `beacon-audio`: interleaved buffer validation, gain, offset mixing, timeline
  placement, mute/solo filtering, `audio-gain` evaluation, and constant-power
  audio crossfade envelopes.
- `beacon-timeline`: overlap rejection, move/split/trim/roll/ripple/slip/slide,
  locks, transition kind and handle validation, transition pruning, and
  timeline validation.
- `beacon-project`: JSON round trips including audio transitions, schema
  rejection, save/load, relative media path rewriting and resolution.
- `beacon-render`: source-frame mapping, mute/disable filtering, preview scale,
  layer blending, opacity/brightness/saturation/transform composition,
  streaming decoder selection, and histogram scope counts.
- `beacon-playback`: wall-clock advancement, work-range bounds, looping, clock
  re-anchoring, audio-clock latency compensation and looping, meter snapshots,
  and the single-slot preview worker. Device output is exercised manually
  because CI has no audio device.
- `beacon-export`: preset compatibility, job state transitions, queue ordering,
  one-active-job enforcement, retry, history clearing, frame-rate validation,
  cancellation, and FFmpeg export of generated video-only and video-plus-audio
  fixtures.
- `beacon-command`: command serialization, slide/slip/roll/ripple semantics,
  atomic command groups, history labels and depth jumps, undo/redo, and atomic
  failures.
- `beacon-ai`: catalog shape, snapshots, tool dispatch, effect discovery,
  invalid arguments, grouped commands, history inspection, and project open/save
  tools.
- `beacon-mcp`: JSON-RPC parsing, protocol negotiation, tool listing and calls,
  notifications, and project open/save over the server API.

### Integration tests

Cross-crate tests live in `tests/` and exercise realistic flows: build a project,
apply commands through the editor, plan a frame, snapshot it, serialize it, and
reload it.

`beacon-media/tests/ffmpeg_backend.rs` generates short fixtures with FFmpeg and
covers probing, thumbnail RGBA output, scaled and letterboxed frame decode,
sequential streaming decode with seeking, still-image streaming fallback,
target-format audio range decode,
preview-frame worker events, waveform peaks, corrupt input, asset construction,
and background worker execution. The tests skip with an explanatory message when
`ffmpeg` or `ffprobe` is unavailable.

`beacon-export` tests also generate short fixtures. They assert that a real MP4
is produced, that a video-plus-audio export contains both stream types when
`ffprobe` is available, and that cancellation or invalid settings never leave a
misleading output file. `tests/real_media_export.rs` exercises the full path:
probe a generated file, build a project, stream through `MediaFrameSource`, mix
through `MediaAudioSource`, composite, and encode with FFmpeg.

### UI tests

Widget-level snapshot tests are not part of the foundation. UI state transitions
that do not need a display are tested directly, including command dispatch,
multi-selection toggling, batch delete/copy/paste/duplicate/move, grouped undo
behavior, failed-command atomicity, track compatibility, selection cleanup,
work-range playback bounds, and looping.

## Running

```bash
cargo test --workspace --all-targets --all-features
```

Run a single crate:

```bash
cargo test -p beacon-timeline
```

## What to test

- Every new invariant needs a rejection test.
- Every new command needs a success test and a failure/atomicity test.
- Every format change needs a round-trip test and a compatibility test.
- Pure functions such as `plan_frame` should have table-driven tests.

## What not to do

- Do not use mocks for core model behaviour; test real code paths.
- Do not assert on private implementation details when public behaviour suffices.
- Do not add tests that require a display server or an audio device to the
  default suite.
- Do not claim media decoding works until a real backend is tested.
- Keep export fixtures short and generated; do not commit large binaries.

## CI

GitHub Actions runs formatting and documentation on Ubuntu, and Clippy, tests,
and builds on both Ubuntu and Windows. Windows is the primary release target;
Linux catches portability issues. The test jobs install FFmpeg so the media
integration tests run. Dependencies are cached with `Swatinem/rust-cache`.
