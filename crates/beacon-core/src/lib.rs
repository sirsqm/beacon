//! Foundational types shared by every Beacon crate.
//!
//! This crate deliberately contains no editing, media, or UI logic. It defines
//! the identifiers, time primitives, and error types that form the common
//! vocabulary between subsystems.

#![forbid(unsafe_code)]

pub mod error;
pub mod ids;
pub mod time;

pub use error::{CoreError, Result};
pub use ids::{AssetId, ClipId, EffectId, MarkerId, TrackId, TransitionId};
pub use time::{Frame, FrameRate, Resolution, SampleRate, TimeRange, Timecode};
