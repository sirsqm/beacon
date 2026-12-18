//! Clip model.

use beacon_core::{AssetId, ClipId, EffectId, Frame, TimeRange};
use beacon_effects::{EffectInstance, ParameterValue};
use serde::{Deserialize, Serialize};

use crate::error::TimelineError;

/// A segment of a media asset placed on a timeline track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    id: ClipId,
    asset_id: AssetId,
    name: String,
    range: TimeRange,
    source_start: Frame,
    enabled: bool,
    effects: Vec<EffectInstance>,
}

impl Clip {
    /// Creates a clip. The timeline range must be non-empty and the name must
    /// not be blank.
    pub fn new(
        asset_id: AssetId,
        name: impl Into<String>,
        range: TimeRange,
        source_start: Frame,
    ) -> Result<Self, TimelineError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(TimelineError::EmptyClipName);
        }
        if range.is_empty() {
            return Err(TimelineError::EmptyClip);
        }
        Ok(Self {
            id: ClipId::new(),
            asset_id,
            name,
            range,
            source_start,
            enabled: true,
            effects: Vec::new(),
        })
    }

    /// Returns the clip identifier.
    #[must_use]
    pub const fn id(&self) -> ClipId {
        self.id
    }

    /// Returns the source asset identifier.
    #[must_use]
    pub const fn asset_id(&self) -> AssetId {
        self.asset_id
    }

    /// Returns the display name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the timeline range occupied by the clip.
    #[must_use]
    pub const fn range(&self) -> TimeRange {
        self.range
    }

    /// Returns the first source frame used by the clip.
    #[must_use]
    pub const fn source_start(&self) -> Frame {
        self.source_start
    }

    /// Returns the source range used by the clip.
    #[must_use]
    pub fn source_range(&self) -> TimeRange {
        TimeRange::new(self.source_start, self.range.duration())
    }

    /// Returns whether the clip contributes to rendering and playback.
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    /// Returns the effect chain attached to the clip.
    #[must_use]
    pub fn effects(&self) -> &[EffectInstance] {
        &self.effects
    }

    /// Returns an effect instance by identifier.
    #[must_use]
    pub fn effect(&self, id: EffectId) -> Option<&EffectInstance> {
        self.effects.iter().find(|effect| effect.id() == id)
    }

    /// Renames the clip.
    pub fn set_name(&mut self, name: impl Into<String>) -> Result<(), TimelineError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(TimelineError::EmptyClipName);
        }
        self.name = name;
        Ok(())
    }

    /// Creates a copy of this clip at a new timeline start.
    ///
    /// The copy receives a new clip identifier and keeps the source range,
    /// enabled state, effects, and effect keyframes.
    pub fn duplicate_at(
        &self,
        new_start: Frame,
        name: impl Into<String>,
    ) -> Result<Self, TimelineError> {
        let mut duplicate = Self::new(
            self.asset_id,
            name,
            TimeRange::new(new_start, self.range.duration()),
            self.source_start,
        )?;
        duplicate.enabled = self.enabled;
        duplicate.effects = self.effects.clone();
        Ok(duplicate)
    }

    /// Enables or disables the clip.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Appends an effect instance.
    pub fn add_effect(&mut self, effect: EffectInstance) -> Result<(), TimelineError> {
        if self.effect(effect.id()).is_some() {
            return Err(TimelineError::DuplicateEffect(effect.id()));
        }
        self.effects.push(effect);
        Ok(())
    }

    /// Removes an effect instance.
    pub fn remove_effect(&mut self, id: EffectId) -> Result<EffectInstance, TimelineError> {
        let index = self
            .effects
            .iter()
            .position(|effect| effect.id() == id)
            .ok_or(TimelineError::EffectNotFound(id))?;
        Ok(self.effects.remove(index))
    }

    /// Returns a mutable effect instance.
    pub fn effect_mut(&mut self, id: EffectId) -> Option<&mut EffectInstance> {
        self.effects.iter_mut().find(|effect| effect.id() == id)
    }

    /// Replaces an existing effect instance with the same identifier.
    pub fn replace_effect(&mut self, effect: EffectInstance) -> Result<(), TimelineError> {
        let id = effect.id();
        let slot = self
            .effects
            .iter_mut()
            .find(|existing| existing.id() == id)
            .ok_or(TimelineError::EffectNotFound(id))?;
        *slot = effect;
        Ok(())
    }

    /// Sets a parameter on an effect instance.
    pub fn set_effect_parameter(
        &mut self,
        effect_id: EffectId,
        key: impl Into<String>,
        value: ParameterValue,
    ) -> Result<(), TimelineError> {
        let key = key.into();
        if key.trim().is_empty() {
            return Err(TimelineError::EmptyParameterKey);
        }
        let effect = self
            .effect_mut(effect_id)
            .ok_or(TimelineError::EffectNotFound(effect_id))?;
        effect.set_parameter(key, value);
        Ok(())
    }

    /// Returns the last source frame used by the clip, exclusive.
    #[must_use]
    pub fn source_end(&self) -> Frame {
        self.source_start.saturating_add(self.range.duration())
    }

    pub(crate) fn set_range(&mut self, range: TimeRange) {
        self.range = range;
    }

    pub(crate) fn set_source_start(&mut self, source_start: Frame) {
        self.source_start = source_start;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip() -> Clip {
        Clip::new(
            AssetId::new(),
            "clip",
            TimeRange::new(Frame::new(10), Frame::new(30)),
            Frame::new(100),
        )
        .expect("valid clip")
    }

    #[test]
    fn source_range_matches_timeline_duration() {
        let clip = clip();
        assert_eq!(
            clip.source_range(),
            TimeRange::new(Frame::new(100), Frame::new(30))
        );
        assert_eq!(clip.source_end(), Frame::new(130));
    }

    #[test]
    fn empty_clips_and_names_are_rejected() {
        assert!(matches!(
            Clip::new(
                AssetId::new(),
                "clip",
                TimeRange::new(Frame::new(0), Frame::ZERO),
                Frame::ZERO
            ),
            Err(TimelineError::EmptyClip)
        ));
        assert!(matches!(
            Clip::new(
                AssetId::new(),
                " ",
                TimeRange::new(Frame::ZERO, Frame::new(1)),
                Frame::ZERO
            ),
            Err(TimelineError::EmptyClipName)
        ));
    }

    #[test]
    fn effects_are_unique_per_clip() {
        let mut clip = clip();
        let effect = EffectInstance::from_definition(
            &beacon_effects::builtin_effects()
                .into_iter()
                .next()
                .expect("builtin"),
        );
        let id = effect.id();
        clip.add_effect(effect.clone()).expect("add effect");
        assert!(clip.effect(id).is_some());
        assert!(matches!(
            clip.add_effect(effect),
            Err(TimelineError::DuplicateEffect(duplicate)) if duplicate == id
        ));
    }
}
