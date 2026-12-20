//! Timeline model and editing operations.
//!
//! The timeline is the canonical editing model. All structural edits go through
//! methods on [`Timeline`], which validate overlap, lock state, clip, and marker
//! invariants before mutating the model.

#![forbid(unsafe_code)]

mod clip;
mod error;
mod marker;
mod timeline;
mod track;
mod transition;

pub use clip::Clip;
pub use error::TimelineError;
pub use marker::{Marker, MarkerColor};
pub use timeline::Timeline;
pub use track::{Track, TrackKind};
pub use transition::{MIN_TRANSITION_FRAMES, Transition, TransitionKind};
