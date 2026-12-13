# Contributing to Beacon

Thank you for helping build Beacon. This project aims to be a serious,
long-lived open-source video editor, so contributions should favour clarity,
correctness, and maintainability over speed.

## Before you start

- Read the [architecture overview](docs/architecture/overview.md) and the
  relevant [ADRs](docs/adr/).
- For large features or cross-crate changes, open an issue first. Significant
  architectural decisions require an ADR.
- Keep changes focused. Unrelated refactors belong in a separate pull request.

## Development setup

Follow [docs/development/setup.md](docs/development/setup.md). The short version:

```bash
rustup show
cargo build --workspace
cargo test --workspace --all-targets
```

## Quality gates

Every pull request must pass:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --all-features
cargo doc --workspace --no-deps
```

CI runs these on Windows and Linux. Windows is the primary release target, so
avoid Linux-only assumptions in platform-independent crates.

## Coding standards

- Use idiomatic, modern Rust (edition 2024).
- Keep `beacon-core` and other domain crates free of UI dependencies.
- Validate at boundaries: constructors and commands should reject invalid state.
- Prefer typed identifiers and frame-accurate time over raw integers and floats.
- Use `thiserror` for library errors and structured error variants.
- Add tests for new invariants and editing operations.
- Do not add placeholder implementations that appear functional. If a backend is
  not implemented, expose a documented trait or return an explicit error.
- Keep dependencies minimal and justified. New dependencies need a short
  rationale in the pull request.
- Document public APIs. Missing documentation is treated as a warning.

## Commit messages

Use [Conventional Commits](https://www.conventionalcommits.org/) where practical:

```text
feat(timeline): support moving clips between tracks
fix(project): reject unsupported schema versions
docs(adr): record command layer decision
```

Keep commits reviewable. Do not rewrite published history on `main`.

## Pull requests

- Fill in the pull request template.
- Link the issue or ADR when applicable.
- Include tests for behaviour changes.
- Update documentation when architecture, public APIs, or workflows change.
- Keep the title and description accurate as the change evolves.
- Do not commit generated build output, local project files, or secrets.

## Architecture decision records

Create an ADR in `docs/adr/` when a decision:

- changes crate boundaries or dependency direction,
- introduces a major dependency or platform assumption,
- defines a persistent format or protocol,
- affects performance or threading strategy,
- is difficult or expensive to reverse.

Use the existing ADRs as a template and number new records sequentially.

## Reporting bugs and requesting features

Use the GitHub issue templates. For security issues, follow
[SECURITY.md](SECURITY.md) instead of opening a public issue.

## Code of conduct

Participation is governed by [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
