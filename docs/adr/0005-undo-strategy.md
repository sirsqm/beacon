# ADR 0005: Snapshot-based undo

- Status: Accepted
- Date: 2026-12-13
- Revised by: [ADR 0015](0015-command-groups-and-multi-selection.md) (atomic command groups and history labels)

## Context

The command layer needs correct undo and redo from the start. Project documents
are currently small: tracks, clips, effects, and metadata. A compact inverse
command for every operation would add significant complexity and risk.

## Decision

`Editor` retains up to 128 cloned project snapshots for undo. Redo stores the
current project when undoing. Executing a new command clears redo. Undo and redo
are exposed as simple boolean-returning operations.

## Rationale

- Correctness is easy to reason about and test.
- Commands remain simple and do not need paired inverse implementations.
- Project size is dominated by metadata, not media, so snapshots are acceptable.
- The command boundary allows replacing the history strategy later without
  changing callers.

## Consequences

- Memory use grows with history depth and project size.
- Very large projects or high-frequency edits may need a more compact strategy.
- Undo is document-wide rather than selection-aware.
- Command grouping was added by ADR 0015; coalescing remains future work.

## Alternatives considered

- **Inverse commands** — more memory-efficient, but error-prone and doubles the
  implementation surface for every command.
- **Event log replay** — compact and auditable, but slower and more complex.
- **Persistent data structures** — attractive long term, but premature now.
