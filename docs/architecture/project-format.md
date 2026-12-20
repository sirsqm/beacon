# Project format

Beacon projects are UTF-8 JSON documents. JSON was chosen for inspectability,
tooling support, and a straightforward path to AI/MCP integration. The format is
versioned and validated on load.

## Versioning

- `schema_version` is an integer and currently `1`.
- A build rejects files whose version is newer than it supports.
- Unknown fields are ignored for forward compatibility.
- Structural invariants are checked after deserialization by
  `Project::validate` and `Timeline::validate`.
- A migration hook will be added when the first breaking change is required.

## Example

```json
{
  "schema_version": 1,
  "name": "Beacon Demo",
  "settings": {
    "frame_rate": { "numerator": 30, "denominator": 1 },
    "resolution": { "width": 1920, "height": 1080 },
    "sample_rate": 48000
  },
  "timeline": {
    "tracks": [
      {
        "id": "2f3c9a5e-7f11-4a0b-9b1c-0d4a3f1e8c21",
        "name": "Video 1",
        "kind": "video",
        "muted": false,
        "solo": false,
        "locked": false,
        "transitions": [
          {
            "id": "9d0e1f2a-3b4c-5d6e-7f80-91a2b3c4d5e6",
            "left_clip_id": "6b7d2f70-1a2b-4c3d-8e4f-5a6b7c8d9e0f",
            "right_clip_id": "7c8e3a81-2b3c-4d5e-9f60-6b7c8d9e0f1a",
            "duration": 12,
            "kind": "cross_dissolve"
          }
        ],
        "clips": [
          {
            "id": "6b7d2f70-1a2b-4c3d-8e4f-5a6b7c8d9e0f",
            "asset_id": "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0",
            "name": "Aurora",
            "range": { "start": 0, "duration": 150 },
            "source_start": 0,
            "enabled": true,
            "effects": [
              {
                "id": "8c9d0e1f-2a3b-4c5d-8e9f-0a1b2c3d4e5f",
                "effect": "opacity",
                "enabled": true,
                "parameters": {
                  "amount": { "type": "float", "value": 1.0 }
                },
                "keyframes": {
                  "amount": [
                    { "frame": 0, "value": { "type": "float", "value": 0.0 }, "interpolation": "linear" },
                    { "frame": 60, "value": { "type": "float", "value": 1.0 }, "interpolation": "ease" }
                  ]
                }
              }
            ]
          },
          {
            "id": "7c8e3a81-2b3c-4d5e-9f60-6b7c8d9e0f1a",
            "asset_id": "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0",
            "name": "Aurora continued",
            "range": { "start": 150, "duration": 150 },
            "source_start": 12,
            "enabled": true,
            "effects": []
          }
        ]
      }
    ],
    "markers": [
      {
        "id": "3a4b5c6d-7e8f-4a0b-8c1d-2e3f4a5b6c7d",
        "frame": 60,
        "name": "Intro",
        "color": "blue"
      }
    ],
    "in_point": 12,
    "out_point": 72
  },
  "media": {
    "assets": [
      {
        "id": "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0",
        "name": "Aurora.mp4",
        "path": "media/aurora.mp4",
        "kind": "video",
        "duration": 300,
        "resolution": { "width": 1920, "height": 1080 },
        "source_frame_rate": { "numerator": 30000, "denominator": 1001 },
        "audio": { "sample_rate": 48000, "channels": 2 }
      }
    ]
  }
}
```

## Media path resolution

`Project::save` writes a portable copy of the document. A media path inside the
project file's directory is stored relative to that directory; a path outside it
keeps its absolute form. `Project::load` resolves relative paths against the
project file's directory. The in-memory project keeps the paths it was given, so
saving does not mutate the active session.

This lets a project and its `media/` directory move together without editing the
JSON, while still supporting shared media elsewhere on disk.

## Invariants

- Project and track names are non-empty after trimming.
- Tracks are stored in composite order, bottom to top. Reordering tracks changes
  the order in which visual layers are composited.
- Track mute, solo, and lock flags default to `false` when absent, so older
  projects remain readable.
- Frame rates are rational and within `1..=1000` fps.
- Resolutions have non-zero width and height.
- Sample rates are within `8000..=192000` Hz.
- Optional asset fields (`duration`, `resolution`, `source_frame_rate`, `audio`,
  codec names) may be absent when a container does not expose them; readers must
  not assume they exist.
- Clip ranges are non-empty and half-open.
- Clips on the same track do not overlap.
- Clip IDs and track IDs are unique across the project.
- Marker IDs are unique, marker names are non-empty, and marker frames are
  unique. Markers are stored in frame order.
- The optional `in_point` and `out_point` frames define the work range. When
  both are present, the in point must be strictly before the out point. The
  range is half-open: it includes the in point and excludes the out point.
- Transitions are stored per track and join adjacent clips on video or audio
  tracks. Their duration is at least two frames, fits the outgoing clip, and
  fits the incoming clip's source handles.
- The transition `kind` must match the track kind. Video tracks use
  `cross_dissolve`; audio tracks use `audio_crossfade`. Older transitions
  without a `kind` field default to `cross_dissolve`.
- Transition IDs are unique and a clip pair has at most one transition.
- A track without a `transitions` field loads with no transitions, so older
  projects remain readable.
- Effect instance IDs are unique within a clip.
- Effect keyframe frames are source-relative, strictly increasing within a
  parameter, and values conform to the parameter schema.
- Effect instances without a `keyframes` field load with no animation, so older
  projects remain readable.
- Clip source ranges may be checked against known asset duration by commands.
- A timeline without `markers`, `in_point`, or `out_point` fields loads with no
  markers and no work range, so older projects remain readable.

## Compatibility policy

The project format is a public interface. Breaking changes require:

1. an ADR,
2. a schema version increment,
3. a migration path or an explicit rejection message,
4. round-trip and migration tests.

## Why JSON instead of a binary format

Binary formats can be faster and smaller, but Beacon's project files are expected
to be small relative to media, and inspectability is valuable for debugging,
version control, and AI agents. A binary sidecar cache can be introduced later
without changing the canonical document format.
