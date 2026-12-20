# ADR 0015: Atomic command groups, multi-selection, and history

- Status: Accepted
- Date: 2026-12-13
- Extends: [ADR 0004](0004-command-layer.md) and
  [ADR 0005](0005-undo-strategy.md)

## Context

The command layer applied one command per undo entry, and the desktop timeline
tracked one selected clip. That was sufficient for early editing, but it made
common operations awkward: deleting three clips produced three undo steps, and
automation had no way to apply a multi-step edit atomically. The undo stack was
also only visible as a count, so users could not tell what would be undone.

Multi-selection is not just a UI concern. Batch edits must validate as one unit,
roll back on the first failure, and produce one history entry. The same
semantics need to be available to the MCP bridge.

## Decision

1. **`Editor::execute_group` is the batch boundary.** It applies commands in
   order against one project snapshot. If any command fails, the snapshot is
   restored and no history entry is recorded. A successful group returns a
   `CommandBatchResult` with per-command results and aggregated created/removed
   entities.
2. **Groups are one undo step.** History entries carry a summary and command
   count. Undo and redo preserve those labels. `undo_to_depth` and
   `redo_to_depth` allow the history UI to jump across several entries.
3. **Selection is a set with a primary item.** The desktop keeps an ordered
   selection set plus a primary selection for the inspector and single-clip
   tools. Shift-click or Command-click toggles a clip, and Select All selects
   every clip. All selected clips are painted in the timeline.
4. **Batch editing uses command groups.** Delete, duplicate, copy, cut, paste,
   split, and move-to-playhead operate on the full selection and commit one
   group. Grouped moves are ordered right-to-left for positive deltas and
   left-to-right for negative deltas so selected clips do not collide with each
   other mid-group.
5. **The clipboard preserves relative layout.** Copied clips retain their source
   track, track kind, and offset from the earliest selected clip. Pasting places
   the set at the playhead and falls back to the first compatible track when a
   source track no longer exists.
6. **The UI exposes history.** A History window lists undo and redo entries with
   their summaries and command counts. Clicking an undo entry jumps back to that
   point; the toolbar and keyboard shortcuts remain available.
7. **MCP gains group and history tools.** `beacon_execute_commands`,
   `beacon_validate_commands`, and `beacon_get_history` expose the same editor
   operations without duplicating command logic.

## Consequences

Positive:

- Multi-clip edits are atomic and require one undo step.
- The command layer now supports automation that must succeed or fail as a
  unit, which is a prerequisite for approval flows and dry-run previews.
- Users can see and navigate the history instead of guessing from a count.
- Selection state stays in the UI; the project format and command serialization
  remain unchanged.

Negative:

- Snapshot undo still stores one full project per group, so very large groups
  consume memory proportional to project size.
- Selection is not yet linked across audio/video pairs or persisted.
- The clipboard is session-only and does not survive application restart.
- Batch moves can fail if any selected clip collides with an unselected clip;
  the whole group rolls back, which is correct but may require a second attempt
  after rearranging.
- Command summaries are descriptive, not a full audit log.

## Alternatives considered

- **Apply commands one at a time from the UI.** Rejected because it produces
  multiple undo entries and can leave a partial edit when a later command fails.
- **Add a recursive `Command::Group` variant.** Rejected for now. Keeping groups
  at the editor boundary avoids recursive command serialization and lets the MCP
  surface accept an array of existing commands.
- **Store selection in the project document.** Rejected because selection is
  session state, not editable content.
- **Keep the history as counts only.** Rejected because users and automation
  need to know what a history step contains.

## References

- [Architecture overview](../architecture/overview.md)
- [Workspace responsibilities](../architecture/workspace.md)
- [AI and MCP integration](../architecture/ai-integration.md)
- [Roadmap](../roadmap.md)
- [ADR 0004: command layer](0004-command-layer.md)
- [ADR 0005: snapshot-based undo](0005-undo-strategy.md)
