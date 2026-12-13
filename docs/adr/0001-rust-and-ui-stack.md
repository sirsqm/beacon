# ADR 0001: Rust, eframe/egui, and wgpu

- Status: Accepted
- Date: 2026-12-13

## Context

Beacon needs a native desktop foundation that targets Windows first, supports
Linux later, and can grow into a professional video editor. The UI must coexist
with GPU rendering, media decoding, audio, and background work. The core must
remain platform-independent.

## Decision

- Use **Rust** (edition 2024) for the entire application.
- Use **`eframe`/`egui` 0.38** for the desktop shell.
- Use the **`wgpu`** backend exposed by `eframe` for GPU access.
- Keep UI code in `beacon-ui` and application lifecycle in `beacon-app`.

## Rationale

- Rust provides memory safety, predictable performance, and strong cross-platform
  support without a garbage collector.
- `eframe`/`egui` is pure Rust, MIT/Apache-2.0 licensed, actively maintained, and
  works on Windows and Linux with a single codebase.
- `wgpu` provides a modern GPU abstraction that can later back preview rendering
  and compute effects. It is also usable from a custom render pass.
- The immediate-mode model is pragmatic for a foundation. The UI is kept thin so
  it can be replaced or augmented without touching the domain model.

## Consequences

- The project inherits `eframe`'s MSRV (currently 1.95).
- Complex timeline and inspector widgets are custom-painted rather than provided
  by a retained widget toolkit.
- A custom GPU renderer will integrate through `FrameRenderer` and `egui` paint
  callbacks rather than being coupled to the UI toolkit.
- Accessibility depends on `eframe`/`egui` support and requires deliberate work.

## Alternatives considered

- **Tauri + web UI** — strong UI ecosystem, but splits the stack across web
  technologies and native code; less aligned with an all-Rust goal.
- **Slint** — good native UI, but licensing and long-term open-source strategy
  were less attractive for this project.
- **iced** — capable pure-Rust toolkit; `egui` was chosen for its maturity,
  immediate-mode flexibility, and straightforward custom painting.
- **Qt bindings** — mature but heavy, with C++/binding and licensing complexity.
