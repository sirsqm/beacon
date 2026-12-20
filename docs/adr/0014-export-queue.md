# ADR 0014: In-memory export queue

- Status: Accepted
- Date: 2026-12-13
- Extends: [ADR 0010](0010-playback-render-export.md)

## Context

ADR 0010 established a cancellable FFmpeg export runner and an `ExportJob`
state machine, but the desktop UI started one thread directly and discarded the
job identity after the save dialog. That made repeated exports awkward: there
was no pending queue, no retry path, and no history of completed or failed jobs.

The queue must stay observable to the UI and, later, to MCP tools. It must also
keep encoding deterministic: one FFmpeg process at a time avoids competing for
the CPU and disk while preview playback is active.

## Decision

1. **The queue is a domain state machine.** `beacon-export::ExportQueue` owns an
   ordered list of `ExportJob` records and at most one active job. It exposes
   enqueue, start, progress, complete, fail, cancel, retry, remove, and
   clear-finished operations. The existing `ExportJob` transition rules remain
   the single source of truth for valid state changes.
2. **Retry is explicit.** Only failed or cancelled jobs return to `Queued`.
   Completed jobs stay in history until the user clears them. Retrying keeps the
   same output path, settings, and project snapshot.
3. **Project snapshots are owned by the UI.** The queue does not know how to
   render a project. When a job is enqueued, the UI stores an owned `Project`
   clone keyed by `ExportJobId`; when the job becomes active, the UI hands that
   snapshot to the existing `export_project` runner. Editing the live project
   while a job waits cannot change what that job renders.
4. **One active encoder.** The UI starts a background thread only for the active
   job and pumps progress and completion events tagged with the job identifier.
   When a job finishes, the queue advances to the next queued job. Queue
   operations never run FFmpeg on the UI thread.
5. **History is in memory.** The queue and project snapshots are not written to
   the project document. Restarting Beacon clears pending and completed jobs.
   This keeps the versioned project format focused on editable content.
6. **The UI is a view over the queue.** The toolbar shows the pending count and
   active progress. An export-queue window lists every job with its state,
   progress, and retry/cancel/remove actions.

## Consequences

Positive:

- Users can enqueue multiple exports, inspect their state, retry failures, and
  keep a session history without changing the project document.
- The command and MCP layers can expose the same queue operations later without
  duplicating state.
- Project snapshots make queued output deterministic even if editing continues.
- Serial execution keeps resource use predictable during preview and export.

Negative:

- Pending jobs and history are lost when the application exits.
- Project snapshots remain in memory for failed or cancelled jobs until they are
  retried or removed.
- Per-job FFmpeg logs and queue persistence are not implemented yet.
- Exports do not run in parallel. That is deliberate for the current CPU-bound
  runner; a future hardware encoder can revisit the scheduling policy.

## Alternatives considered

- **Keep the single ad-hoc export thread.** Rejected because it cannot represent
  queued, failed, or historical jobs and gives MCP tools nothing stable to
  inspect.
- **Run exports in parallel.** Rejected for now because the CPU compositor and
  FFmpeg compete with preview rendering, and output ordering would become less
  predictable.
- **Persist the queue in the project file.** Rejected because export jobs are
  session activity, not editable project content. A separate job store can be
  added later if the workflow requires it.
- **Put the queue in the UI crate.** Rejected because retry and history are
  domain behavior that the AI/MCP surface should share.

## References

- [Architecture overview](../architecture/overview.md)
- [Workspace responsibilities](../architecture/workspace.md)
- [Roadmap](../roadmap.md)
- [ADR 0010: playback, compositing, audio, and export](0010-playback-render-export.md)
