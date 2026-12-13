# ADR 0003: Versioned JSON project format

- Status: Accepted
- Date: 2026-12-13

## Context

Projects must survive application upgrades, be inspectable, and eventually be
read and written by AI tools. The format needs stable identifiers, explicit
versioning, and validation after load.

## Decision

Use UTF-8 JSON with a top-level `schema_version` integer. Serialize via `serde`
and `serde_json`. Validate the full document after deserialization. Reject
versions newer than the build supports. Preserve forward compatibility by
ignoring unknown fields.

## Rationale

- Human-readable and easy to diff, debug, and inspect.
- Excellent tooling across languages and platforms.
- Maps naturally to MCP and JSON-based automation.
- Project files are small compared with media, so parse cost is acceptable.
- `serde` keeps the Rust model and wire format aligned.

## Consequences

- The format is a public compatibility surface.
- Breaking changes require a version increment and migration.
- Floating-point values must be used carefully; time is stored as integers.
- Very large projects may need streaming or a binary sidecar later.

## Alternatives considered

- **RON** — Rust-friendly but less universally supported.
- **MessagePack / bincode** — compact, but opaque and less convenient for tools.
- **SQLite** — strong for large or concurrent data, but heavier for a document
  format and less transparent to simple external tools.
