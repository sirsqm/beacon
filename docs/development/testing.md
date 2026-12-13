# Testing strategy

Beacon treats the editing model as the primary correctness boundary. Tests focus
on invariants, command semantics, serialization, and pure planning functions.

## Layers

### Unit tests

Each crate contains focused unit tests next to the code:

- `beacon-core`: frame-rate validation, half-open ranges, timecode, conversions.
- `beacon-effects`: registry uniqueness, parameter defaults and validation.
- `beacon-media`: library identity and removal rules.
- `beacon-audio`: interleaved buffer validation, gain, mixing.
- `beacon-timeline`: overlap rejection, move/split/trim, locks, validation.
- `beacon-project`: JSON round trips, schema rejection, save/load.
- `beacon-render`: source-frame mapping, mute/disable filtering, preview scale.
- `beacon-export`: preset compatibility, job state transitions.
- `beacon-command`: command serialization, undo/redo, atomic failures.
- `beacon-ai`: catalog shape, snapshots, tool dispatch, invalid arguments.

### Integration tests

Cross-crate tests live in `tests/` and exercise realistic flows: build a project,
apply commands through the editor, plan a frame, snapshot it, serialize it, and
reload it.

### UI tests

The UI is currently a thin shell. Its logic is kept in testable model crates.
Widget-level snapshot tests are not part of the foundation; they will be added
when the UI stabilizes.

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
- Do not add tests that require a display server to the default suite.
- Do not claim media decoding works until a real backend is tested.

## CI

GitHub Actions runs formatting, Clippy, tests, and documentation on Ubuntu and
Windows. Windows is the primary release target; Linux catches portability issues.
Dependencies are cached with `Swatinem/rust-cache`.
