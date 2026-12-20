# ADR 0012: Transitions as edit-point effects

## Status

Accepted.

## Context

Adjacent clips on a track are hard cuts. A cross dissolve needs frames from both
clips at the same timeline frame. The timeline model is gapless
(`clip.end == next.start`), so a transition cannot be represented by moving or
overlapping clips without weakening that invariant and the trim/ripple logic
built on it.

The same source-handle problem applies to audio. A constant-power audio
crossfade needs the incoming clip's samples before its timeline in point, and it
should follow the same edit-point model as a video dissolve.

## Decision

A transition is a first-class object attached to the edit point between two
adjacent clips on one video or audio track. It stores a typed `TransitionId`,
both clip IDs, a duration in frames, and a `TransitionKind`.

The initial kinds are:

- `CrossDissolve` for video tracks;
- `AudioCrossfade` for audio tracks.

The kind must match the track kind. Subtitle tracks reject transitions.

The transition occupies the final frames of the outgoing clip. During that
window, the outgoing clip fades out and the incoming clip is sampled *before*
its timeline in point, using its source handles. Validation requires:

- both clips exist on the same video or audio track and are adjacent;
- the transition kind matches the track kind;
- duration is at least two frames;
- duration does not exceed the outgoing clip duration;
- the incoming clip has at least `duration` frames of source handle before its
  in point.

`Timeline` owns add, remove, and resize operations. Structural edits prune
transitions that are no longer valid. `beacon-command` exposes the operations as
`add_transition`, `remove_transition`, and `set_transition_duration`; the
editor prunes after every command so undo and redo cannot retain stale objects.

`beacon-render::plan_frame` expands a video transition into two `VideoLayer`s
with complementary opacity values. The CPU compositor multiplies layer opacity
into the existing blend path, so no new rendering pipeline is needed.

`beacon-audio::mix_timeline` handles audio transitions. It decodes the incoming
handle range as a separate segment and applies constant-power gains per sample:

```text
outgoing = cos(progress * pi / 2)
incoming = sin(progress * pi / 2)
```

The outgoing clip's normal segment receives the fade-out envelope. The incoming
handle segment receives the fade-in envelope. The incoming clip's normal body
starts at full gain on the edit point. Clip gain and `audio-gain` effects still
apply on top of the transition envelope.

## Consequences

- The gapless timeline invariant remains intact.
- Transitions are serializable, undoable, addressable by ID, and visible to MCP
  clients through the project snapshot.
- Incoming clips need source handles. Clips starting at source frame zero cannot
  receive a transition until the media has handles or the timeline gains a
  handle-independent transition model.
- Video and audio transitions share one model, command path, and validation
  layer. Additional kinds can be added without changing the edit-point model.
- Audio transitions are mixed during preview preparation and export; they do not
  add an effect node to the clip.
