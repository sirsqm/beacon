# Licensing

Beacon is licensed under the **MIT License**. The full text is in
[`LICENSE`](../LICENSE).

## Why MIT

- It is permissive and well understood by users and contributors.
- It allows commercial and non-commercial use, modification, and distribution.
- It is compatible with the project's goal of using mature media libraries under
  their LGPL-compatible configurations.
- It keeps the barrier to contribution and experimentation low.

The project does not use a copyleft license because the goal is broad adoption
and integration, including embedding Beacon components in other tools.

## Dependency policy

Preferred licenses:

1. MIT or Apache-2.0 (including dual-licensed crates).
2. BSD-2-Clause or BSD-3-Clause.
3. ISC, Zlib, Unicode-3.0, and similar permissive licenses.
4. LGPL-2.1-or-later or LGPL-3.0-or-later **only** when the dependency can be
   used in a way that satisfies its relinking and notice requirements.

Avoid:

- GPL-only dependencies in the core application unless the project deliberately
  changes its license.
- Proprietary or source-available licenses that restrict redistribution.
- Dependencies with unclear or missing license metadata.

## FFmpeg

FFmpeg is a likely future dependency. Its licensing depends on the build
configuration:

- LGPL builds can be used with dynamic linking and the required notices.
- GPL builds enable additional codecs but would impose GPL obligations.

Any FFmpeg integration must be documented in an ADR and must ship the required
license notices and corresponding source or relinking information. Codec patent
and distribution rules vary by jurisdiction; packaging decisions must account for
them.

## Third-party notices

When dependencies are added, their licenses must be compatible with MIT
distribution. A generated third-party notice file will be added before the first
public binary release.

## Contributions

By contributing, you agree that your contribution is licensed under the
repository's MIT license. Do not contribute code you cannot license under these
terms.
