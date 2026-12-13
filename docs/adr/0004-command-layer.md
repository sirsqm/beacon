# ADR 0004: Command layer as the mutation boundary

- Status: Accepted
- Date: 2026-12-13

## Context

The editor needs a reliable way to apply edits from the UI, tests, and future AI
agents. Directly mutating the project from UI callbacks would duplicate
validation, make undo inconsistent, and force automation to imitate widget
interactions.

## Decision

All project mutations go through `beacon_command::Command`. A command:

- is a serializable, tagged enum,
- validates its inputs and timeline invariants,
- returns a structured `CommandResult` with created and removed entities,
- is applied through `Editor::execute`, which provides atomicity and undo/redo.

The UI and `beacon-ai` both use this layer. Domain crates do not depend on it.

## Rationale

- One place for validation and error semantics.
- The same operation is testable without a UI.
- Commands are a natural MCP tool payload.
- Structured results let agents discover generated IDs.
- Undo and dirty-state tracking are centralized.

## Consequences

- Every new edit needs a command variant and tests.
- Command payloads become a compatibility surface; additive changes are preferred.
- Some UI-only concerns (selection, playhead, zoom) stay outside commands.
- Large operations may need command grouping in the future.

## Alternatives considered

- **Direct model mutation** — simpler initially, but inconsistent validation and
  undo.
- **UI automation** — brittle, slow, and dependent on pixels and focus.
- **Event sourcing** — powerful, but more complexity than the foundation needs.
