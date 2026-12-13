## Summary

Describe the change and the problem it solves.

## Related issue or ADR

Link the issue, discussion, or ADR.

## What changed

- 

## How it was tested

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- [ ] `cargo test --workspace --all-targets --all-features`
- [ ] `cargo doc --workspace --no-deps`
- [ ] Manual UI check, when applicable

## Screenshots or recordings

Include visual evidence for UI changes.

## Checklist

- [ ] The change is focused and does not include unrelated refactors.
- [ ] New public APIs are documented.
- [ ] New invariants and commands have tests.
- [ ] Documentation is updated when architecture or behaviour changes.
- [ ] No secrets, local project files, or build output are committed.
- [ ] Platform-independent crates remain free of UI dependencies.
