//! Timeline model and editing operations.
//!
//! The timeline is the canonical editing model. All structural edits go through
//! methods on [`Timeline`], which validate overlap, lock state, and clip
//! invariants before mutating the model.

#![forbid(unsafe_code)]

mod clip;
mod error;
mod timeline;
mod track;

pub use clip::Clip;
pub use error::TimelineError;
pub use timeline::Timeline;
pub use track::{Track, TrackKind};
