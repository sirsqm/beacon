//! Timeline markers.

use beacon_core::{Frame, MarkerId};
use serde::{Deserialize, Serialize};

use crate::error::TimelineError;

/// A named point of interest on the timeline.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    id: MarkerId,
    frame: Frame,
    name: String,
    color: MarkerColor,
}

impl Marker {
    /// Creates a marker.
    pub fn new(
        frame: Frame,
        name: impl Into<String>,
        color: MarkerColor,
    ) -> Result<Self, TimelineError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(TimelineError::EmptyMarkerName);
        }
        Ok(Self {
            id: MarkerId::new(),
            frame,
            name,
            color,
        })
    }

    /// Returns the marker identifier.
    #[must_use]
    pub const fn id(&self) -> MarkerId {
        self.id
    }

    /// Returns the marker frame.
    #[must_use]
    pub const fn frame(&self) -> Frame {
        self.frame
    }

    /// Returns the marker name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the marker colour.
    #[must_use]
    pub const fn color(&self) -> MarkerColor {
        self.color
    }

    pub(crate) fn set_frame(&mut self, frame: Frame) {
        self.frame = frame;
    }

    pub(crate) fn set_name(&mut self, name: impl Into<String>) -> Result<(), TimelineError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(TimelineError::EmptyMarkerName);
        }
        self.name = name;
        Ok(())
    }

    pub(crate) fn set_color(&mut self, color: MarkerColor) {
        self.color = color;
    }
}

/// The display colour of a marker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkerColor {
    /// Blue marker.
    #[default]
    Blue,
    /// Green marker.
    Green,
    /// Yellow marker.
    Yellow,
    /// Orange marker.
    Orange,
    /// Red marker.
    Red,
    /// Purple marker.
    Purple,
    /// Grey marker.
    Grey,
}

impl MarkerColor {
    /// All marker colours, in palette order.
    pub const ALL: [Self; 7] = [
        Self::Blue,
        Self::Green,
        Self::Yellow,
        Self::Orange,
        Self::Red,
        Self::Purple,
        Self::Grey,
    ];

    /// Returns the next colour in palette order, wrapping around.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Blue => Self::Green,
            Self::Green => Self::Yellow,
            Self::Yellow => Self::Orange,
            Self::Orange => Self::Red,
            Self::Red => Self::Purple,
            Self::Purple => Self::Grey,
            Self::Grey => Self::Blue,
        }
    }

    /// Returns a human-readable label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Green => "Green",
            Self::Yellow => "Yellow",
            Self::Orange => "Orange",
            Self::Red => "Red",
            Self::Purple => "Purple",
            Self::Grey => "Grey",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_require_a_non_empty_name() {
        assert!(matches!(
            Marker::new(Frame::ZERO, "  ", MarkerColor::Blue),
            Err(TimelineError::EmptyMarkerName)
        ));
    }

    #[test]
    fn marker_colors_cycle_through_the_palette() {
        let mut color = MarkerColor::Blue;
        for _ in 0..MarkerColor::ALL.len() {
            color = color.next();
        }
        assert_eq!(color, MarkerColor::Blue);
    }

    #[test]
    fn marker_colors_round_trip_through_json() {
        for color in MarkerColor::ALL {
            let json = serde_json::to_string(&color).expect("serialize");
            let decoded: MarkerColor = serde_json::from_str(&json).expect("deserialize");
            assert_eq!(decoded, color);
        }
    }
}
