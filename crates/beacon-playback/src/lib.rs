//! Real-time playback primitives.
//!
//! This crate owns the playback clock, asynchronous preview compositor, and
//! audio device output. It depends on the domain crates but never on the UI.

#![forbid(unsafe_code)]

mod audio;
mod clock;
mod render;

pub use audio::{AudioLevels, AudioOutput, AudioOutputError};
pub use clock::{PlaybackClock, PlaybackPosition};
pub use render::{RenderJob, RenderWorker, RenderWorkerError, RenderedFrame};
