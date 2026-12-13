# ADR 0007: MIT license

- Status: Accepted
- Date: 2026-12-13

## Context

Beacon is intended to be a long-lived open-source project with broad adoption,
commercial-friendly use, and integration with mature media libraries.

## Decision

License the project under the MIT License.

## Rationale

- Permissive and widely understood.
- Allows commercial and non-commercial use and redistribution.
- Compatible with MIT/Apache-2.0 dependencies.
- Compatible with dynamically linked LGPL FFmpeg builds, subject to notices and
  relinking requirements.
- Lowers the barrier to contribution and embedding.

## Consequences

- The project cannot incorporate GPL-only code without a licensing change.
- All dependencies must be audited for compatibility.
- Distribution must include the MIT notice and, eventually, third-party notices.
- Codec patent and distribution obligations remain the distributor's concern.

## Alternatives considered

- **Apache-2.0** — also permissive, with an explicit patent grant, but more
  verbose and sometimes less convenient for small integrations.
- **MPL-2.0** — file-level copyleft; stronger reciprocity but more friction.
- **GPL-3.0** — strong copyleft, incompatible with the project's adoption goals.
