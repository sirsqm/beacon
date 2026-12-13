# ADR 0002: Workspace and crate boundaries

- Status: Accepted
- Date: 2026-12-13

## Context

A video editor spans editing, media I/O, rendering, audio, export, persistence,
UI, and automation. Putting these in one crate would make dependencies opaque and
encourage accidental coupling. Splitting into a crate per type would create
fragmentation and slow iteration.

## Decision

Use a Cargo virtual workspace with these boundaries:

- `beacon-core` — foundation only.
- `beacon-effects`, `beacon-media`, `beacon-audio` — independent domain building
  blocks.
- `beacon-timeline`, `beacon-project` — editing model and document.
- `beacon-render`, `beacon-export` — backend-facing planning and configuration.
- `beacon-command` — the mutation and undo boundary.
- `beacon-ai` — serialization and MCP-facing bridge.
- `beacon-ui`, `beacon-app` — presentation and lifecycle.

Dependencies point inward. Domain crates never depend on UI or automation.

## Rationale

- Explicit crate boundaries make dependency direction reviewable.
- Backends can be replaced without changing the project format.
- Commands and AI can be tested without launching a window.
- Compile times remain reasonable because crates are small and parallelizable.
- The boundaries match likely future teams or contribution areas.

## Consequences

- Cross-crate changes require coordinated versioning and tests.
- Some small types are re-exported through multiple crates.
- New crates require an explicit responsibility and dependency check.
- Workspace-level lints and dependency versions stay centralized.

## Alternatives considered

- **Single crate with modules** — simplest initially, but weak dependency
  enforcement and harder long-term ownership.
- **Crate per concept** — too fragmented for the current size.
- **Separate repositories** — unnecessary coordination overhead at this stage.
