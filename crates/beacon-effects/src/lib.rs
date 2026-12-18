//! Extensible effect definitions, parameter metadata, and a registry.
//!
//! Beacon separates an effect *definition* (metadata and parameter schema)
//! from an effect *instance* (a configured node attached to a clip). Render and
//! audio backends consume instances through the definitions in this crate.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

use beacon_core::{EffectId, Frame};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors produced while defining or configuring effects.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum EffectError {
    /// Effect type identifiers must be non-empty and use lowercase ASCII,
    /// digits, `.`, `_`, or `-`.
    #[error("invalid effect type identifier: {0:?}")]
    InvalidId(String),
    /// An effect with this identifier is already registered.
    #[error("effect {0} is already registered")]
    DuplicateEffect(String),
    /// No effect with this identifier is registered.
    #[error("unknown effect {0}")]
    UnknownEffect(String),
    /// A definition is malformed.
    #[error("invalid effect definition: {0}")]
    InvalidDefinition(String),
    /// A parameter is unknown to the effect definition.
    #[error("effect {effect} has no parameter {parameter:?}")]
    UnknownParameter {
        /// Effect type identifier.
        effect: String,
        /// Parameter key.
        parameter: String,
    },
    /// A parameter value has the wrong type.
    #[error("parameter {parameter:?} has the wrong value type")]
    ParameterTypeMismatch {
        /// Parameter key.
        parameter: String,
    },
    /// A numeric parameter is outside its declared range.
    #[error("parameter {parameter:?} is outside its declared range")]
    ParameterOutOfRange {
        /// Parameter key.
        parameter: String,
    },
    /// No keyframe exists at the requested frame.
    #[error("no keyframe at frame {frame} for parameter {parameter:?}")]
    KeyframeNotFound {
        /// Parameter key.
        parameter: String,
        /// Source-relative keyframe frame.
        frame: Frame,
    },
    /// Keyframe frames must be unique and stored in order.
    #[error("keyframes for parameter {parameter:?} are not stored in strict frame order")]
    UnsortedKeyframes {
        /// Parameter key.
        parameter: String,
    },
    /// A keyframe list must contain at least one keyframe.
    #[error("keyframe list for parameter {parameter:?} must not be empty")]
    EmptyKeyframes {
        /// Parameter key.
        parameter: String,
    },
}

/// A validated effect type identifier.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EffectTypeId(String);

impl EffectTypeId {
    /// Creates and validates an effect type identifier.
    pub fn new(value: impl Into<String>) -> Result<Self, EffectError> {
        let value = value.into();
        let valid = !value.is_empty()
            && value.chars().all(|character| {
                character.is_ascii_lowercase()
                    || character.is_ascii_digit()
                    || matches!(character, '.' | '_' | '-')
            });
        if valid {
            Ok(Self(value))
        } else {
            Err(EffectError::InvalidId(value))
        }
    }

    /// Returns the identifier as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for EffectTypeId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// The schema and default value for an effect parameter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ParameterKind {
    /// A floating-point parameter.
    Float {
        /// Minimum accepted value.
        min: f64,
        /// Maximum accepted value.
        max: f64,
        /// Default value.
        default: f64,
    },
    /// An integer parameter.
    Integer {
        /// Minimum accepted value.
        min: i64,
        /// Maximum accepted value.
        max: i64,
        /// Default value.
        default: i64,
    },
    /// A boolean parameter.
    Boolean {
        /// Default value.
        default: bool,
    },
    /// One of a fixed set of text options.
    Choice {
        /// Accepted options.
        options: Vec<String>,
        /// Default option.
        default: String,
    },
}

impl ParameterKind {
    /// Returns the default value for this parameter kind.
    #[must_use]
    pub fn default_value(&self) -> ParameterValue {
        match self {
            Self::Float { default, .. } => ParameterValue::Float(*default),
            Self::Integer { default, .. } => ParameterValue::Integer(*default),
            Self::Boolean { default } => ParameterValue::Boolean(*default),
            Self::Choice { default, .. } => ParameterValue::Text(default.clone()),
        }
    }

    /// Returns `true` when the value conforms to this parameter kind.
    #[must_use]
    pub fn accepts(&self, value: &ParameterValue) -> bool {
        match (self, value) {
            (Self::Float { min, max, .. }, ParameterValue::Float(value)) => {
                value.is_finite() && value >= min && value <= max
            },
            (Self::Integer { min, max, .. }, ParameterValue::Integer(value)) => {
                value >= min && value <= max
            },
            (Self::Boolean { .. }, ParameterValue::Boolean(_)) => true,
            (Self::Choice { options, .. }, ParameterValue::Text(value)) => {
                options.iter().any(|option| option == value)
            },
            _ => false,
        }
    }
}

/// Metadata describing one configurable parameter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParameterDefinition {
    /// Stable parameter key used by commands and project files.
    pub key: String,
    /// Human-readable label.
    pub label: String,
    /// Longer description shown by the UI.
    pub description: String,
    /// Value schema and default.
    pub kind: ParameterKind,
}

/// Metadata describing an effect type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectDefinition {
    /// Stable effect type identifier.
    pub id: EffectTypeId,
    /// Human-readable name.
    pub name: String,
    /// Description of what the effect does.
    pub description: String,
    /// Configurable parameters.
    pub parameters: Vec<ParameterDefinition>,
}

impl EffectDefinition {
    /// Validates names, identifiers, and parameter definitions.
    pub fn validate(&self) -> Result<(), EffectError> {
        if self.name.trim().is_empty() {
            return Err(EffectError::InvalidDefinition(
                "effect name must not be empty".to_owned(),
            ));
        }
        let mut keys = BTreeMap::new();
        for parameter in &self.parameters {
            if parameter.key.trim().is_empty() {
                return Err(EffectError::InvalidDefinition(
                    "parameter key must not be empty".to_owned(),
                ));
            }
            if keys.insert(parameter.key.clone(), ()).is_some() {
                return Err(EffectError::InvalidDefinition(format!(
                    "duplicate parameter key {:?}",
                    parameter.key
                )));
            }
            match &parameter.kind {
                ParameterKind::Float { min, max, default } => {
                    if !min.is_finite()
                        || !max.is_finite()
                        || min > max
                        || default < min
                        || default > max
                    {
                        return Err(EffectError::InvalidDefinition(format!(
                            "invalid float range for {:?}",
                            parameter.key
                        )));
                    }
                },
                ParameterKind::Integer { min, max, default } => {
                    if min > max || default < min || default > max {
                        return Err(EffectError::InvalidDefinition(format!(
                            "invalid integer range for {:?}",
                            parameter.key
                        )));
                    }
                },
                ParameterKind::Choice { options, default } => {
                    if options.is_empty() || !options.iter().any(|option| option == default) {
                        return Err(EffectError::InvalidDefinition(format!(
                            "invalid choice list for {:?}",
                            parameter.key
                        )));
                    }
                },
                ParameterKind::Boolean { .. } => {},
            }
        }
        Ok(())
    }

    /// Returns a parameter definition by key.
    #[must_use]
    pub fn parameter(&self, key: &str) -> Option<&ParameterDefinition> {
        self.parameters
            .iter()
            .find(|parameter| parameter.key == key)
    }
}

/// A typed effect parameter value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum ParameterValue {
    /// Floating-point value.
    Float(f64),
    /// Integer value.
    Integer(i64),
    /// Boolean value.
    Boolean(bool),
    /// Text or choice value.
    Text(String),
}

/// How a keyframe segment is interpolated toward the next keyframe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyframeInterpolation {
    /// Linear interpolation.
    #[default]
    Linear,
    /// Hold the value until the next keyframe.
    Hold,
    /// Smoothstep interpolation for a softer transition.
    Ease,
}

/// One animated parameter value at a source-relative frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    frame: Frame,
    value: ParameterValue,
    #[serde(default)]
    interpolation: KeyframeInterpolation,
}

impl Keyframe {
    /// Creates a linear keyframe.
    #[must_use]
    pub fn new(frame: Frame, value: ParameterValue) -> Self {
        Self {
            frame,
            value,
            interpolation: KeyframeInterpolation::Linear,
        }
    }

    /// Sets the interpolation used from this keyframe to the next one.
    #[must_use]
    pub fn with_interpolation(mut self, interpolation: KeyframeInterpolation) -> Self {
        self.interpolation = interpolation;
        self
    }

    /// Returns the source-relative frame.
    #[must_use]
    pub const fn frame(&self) -> Frame {
        self.frame
    }

    /// Returns the keyframe value.
    #[must_use]
    pub const fn value(&self) -> &ParameterValue {
        &self.value
    }

    /// Returns the interpolation mode.
    #[must_use]
    pub const fn interpolation(&self) -> KeyframeInterpolation {
        self.interpolation
    }

    /// Changes the interpolation mode.
    pub fn set_interpolation(&mut self, interpolation: KeyframeInterpolation) {
        self.interpolation = interpolation;
    }
}

/// A configured effect attached to a clip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectInstance {
    id: EffectId,
    effect: EffectTypeId,
    enabled: bool,
    parameters: BTreeMap<String, ParameterValue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    keyframes: BTreeMap<String, Vec<Keyframe>>,
}

impl EffectInstance {
    /// Creates an instance with the definition's default parameter values.
    #[must_use]
    pub fn from_definition(definition: &EffectDefinition) -> Self {
        let parameters = definition
            .parameters
            .iter()
            .map(|parameter| (parameter.key.clone(), parameter.kind.default_value()))
            .collect();
        Self {
            id: EffectId::new(),
            effect: definition.id.clone(),
            enabled: true,
            parameters,
            keyframes: BTreeMap::new(),
        }
    }

    /// Returns the instance identifier.
    #[must_use]
    pub const fn id(&self) -> EffectId {
        self.id
    }

    /// Returns the effect type identifier.
    #[must_use]
    pub fn effect_type(&self) -> &EffectTypeId {
        &self.effect
    }

    /// Returns whether the effect is enabled.
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    /// Enables or disables the effect.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Returns the configured parameters.
    #[must_use]
    pub fn parameters(&self) -> &BTreeMap<String, ParameterValue> {
        &self.parameters
    }

    /// Returns a parameter value by key.
    #[must_use]
    pub fn parameter(&self, key: &str) -> Option<&ParameterValue> {
        self.parameters.get(key)
    }

    /// Sets a parameter value. Use [`Self::validate_against`] to check it
    /// against a definition before committing it to a project.
    pub fn set_parameter(&mut self, key: impl Into<String>, value: ParameterValue) {
        self.parameters.insert(key.into(), value);
    }

    /// Returns all keyframe tracks keyed by parameter name.
    #[must_use]
    pub fn keyframes(&self) -> &BTreeMap<String, Vec<Keyframe>> {
        &self.keyframes
    }

    /// Returns the keyframes for one parameter.
    #[must_use]
    pub fn keyframes_for(&self, parameter: &str) -> &[Keyframe] {
        self.keyframes.get(parameter).map_or(&[], Vec::as_slice)
    }

    /// Returns the keyframe exactly at a source-relative frame.
    #[must_use]
    pub fn keyframe_at(&self, parameter: &str, frame: Frame) -> Option<&Keyframe> {
        let keyframes = self.keyframes.get(parameter)?;
        keyframes
            .binary_search_by_key(&frame, Keyframe::frame)
            .ok()
            .map(|index| &keyframes[index])
    }

    /// Inserts or replaces a keyframe after validating it against a definition.
    pub fn set_keyframe(
        &mut self,
        definition: &EffectDefinition,
        parameter: &str,
        keyframe: Keyframe,
    ) -> Result<(), EffectError> {
        if self.effect != definition.id {
            return Err(EffectError::UnknownEffect(self.effect.to_string()));
        }
        let parameter_definition =
            definition
                .parameter(parameter)
                .ok_or_else(|| EffectError::UnknownParameter {
                    effect: definition.id.to_string(),
                    parameter: parameter.to_owned(),
                })?;
        if !parameter_definition.kind.accepts(keyframe.value()) {
            let error = match keyframe.value() {
                ParameterValue::Float(_) | ParameterValue::Integer(_) => {
                    EffectError::ParameterOutOfRange {
                        parameter: parameter.to_owned(),
                    }
                },
                _ => EffectError::ParameterTypeMismatch {
                    parameter: parameter.to_owned(),
                },
            };
            return Err(error);
        }
        let keyframes = self.keyframes.entry(parameter.to_owned()).or_default();
        match keyframes.binary_search_by_key(&keyframe.frame(), Keyframe::frame) {
            Ok(index) => keyframes[index] = keyframe,
            Err(index) => keyframes.insert(index, keyframe),
        }
        Ok(())
    }

    /// Removes a keyframe from a parameter track.
    pub fn remove_keyframe(
        &mut self,
        parameter: &str,
        frame: Frame,
    ) -> Result<Keyframe, EffectError> {
        let keyframes =
            self.keyframes
                .get_mut(parameter)
                .ok_or_else(|| EffectError::KeyframeNotFound {
                    parameter: parameter.to_owned(),
                    frame,
                })?;
        let index = keyframes
            .binary_search_by_key(&frame, Keyframe::frame)
            .map_err(|_| EffectError::KeyframeNotFound {
                parameter: parameter.to_owned(),
                frame,
            })?;
        let keyframe = keyframes.remove(index);
        let empty = keyframes.is_empty();
        if empty {
            self.keyframes.remove(parameter);
        }
        Ok(keyframe)
    }

    /// Removes every keyframe for one parameter and returns whether any existed.
    pub fn clear_keyframes(&mut self, parameter: &str) -> bool {
        self.keyframes.remove(parameter).is_some()
    }

    /// Evaluates a parameter at a source-relative frame.
    ///
    /// Parameters without keyframes return their static value. Before the first
    /// keyframe and after the last one, the nearest keyframe value is held.
    #[must_use]
    pub fn value_at(&self, parameter: &str, frame: Frame) -> Option<ParameterValue> {
        let static_value = self.parameters.get(parameter)?;
        let Some(keyframes) = self.keyframes.get(parameter) else {
            return Some(static_value.clone());
        };
        if keyframes.is_empty() {
            return Some(static_value.clone());
        }
        if frame <= keyframes[0].frame() {
            return Some(keyframes[0].value().clone());
        }
        if let Some(last) = keyframes.last()
            && frame >= last.frame()
        {
            return Some(last.value().clone());
        }
        let right = keyframes.partition_point(|keyframe| keyframe.frame() <= frame);
        let left = &keyframes[right - 1];
        let right = &keyframes[right];
        if left.interpolation() == KeyframeInterpolation::Hold {
            return Some(left.value().clone());
        }
        let span = right.frame().get().saturating_sub(left.frame().get());
        if span == 0 {
            return Some(left.value().clone());
        }
        let offset = frame.get().saturating_sub(left.frame().get());
        let mut t = offset as f64 / span as f64;
        if left.interpolation() == KeyframeInterpolation::Ease {
            t = t * t * (3.0 - 2.0 * t);
        }
        Some(interpolate(left.value(), right.value(), t))
    }

    /// Evaluates every parameter at a source-relative frame.
    #[must_use]
    pub fn evaluated_parameters(&self, frame: Frame) -> BTreeMap<String, ParameterValue> {
        self.parameters
            .keys()
            .filter_map(|parameter| {
                self.value_at(parameter, frame)
                    .map(|value| (parameter.clone(), value))
            })
            .collect()
    }

    /// Validates this instance against its definition.
    pub fn validate_against(&self, definition: &EffectDefinition) -> Result<(), EffectError> {
        if self.effect != definition.id {
            return Err(EffectError::UnknownEffect(self.effect.to_string()));
        }
        for (key, value) in &self.parameters {
            let Some(parameter) = definition.parameter(key) else {
                return Err(EffectError::UnknownParameter {
                    effect: definition.id.to_string(),
                    parameter: key.clone(),
                });
            };
            if !parameter.kind.accepts(value) {
                let error = match value {
                    ParameterValue::Float(_) | ParameterValue::Integer(_) => {
                        EffectError::ParameterOutOfRange {
                            parameter: key.clone(),
                        }
                    },
                    _ => EffectError::ParameterTypeMismatch {
                        parameter: key.clone(),
                    },
                };
                return Err(error);
            }
        }
        for parameter in &definition.parameters {
            if !self.parameters.contains_key(&parameter.key) {
                return Err(EffectError::UnknownParameter {
                    effect: definition.id.to_string(),
                    parameter: parameter.key.clone(),
                });
            }
        }
        for (key, keyframes) in &self.keyframes {
            let parameter =
                definition
                    .parameter(key)
                    .ok_or_else(|| EffectError::UnknownParameter {
                        effect: definition.id.to_string(),
                        parameter: key.clone(),
                    })?;
            if keyframes.is_empty() {
                return Err(EffectError::EmptyKeyframes {
                    parameter: key.clone(),
                });
            }
            let mut previous = None;
            for keyframe in keyframes {
                if previous.is_some_and(|frame| keyframe.frame() <= frame) {
                    return Err(EffectError::UnsortedKeyframes {
                        parameter: key.clone(),
                    });
                }
                previous = Some(keyframe.frame());
                if !parameter.kind.accepts(keyframe.value()) {
                    let error = match keyframe.value() {
                        ParameterValue::Float(_) | ParameterValue::Integer(_) => {
                            EffectError::ParameterOutOfRange {
                                parameter: key.clone(),
                            }
                        },
                        _ => EffectError::ParameterTypeMismatch {
                            parameter: key.clone(),
                        },
                    };
                    return Err(error);
                }
            }
        }
        Ok(())
    }
}

fn interpolate(left: &ParameterValue, right: &ParameterValue, t: f64) -> ParameterValue {
    match (left, right) {
        (ParameterValue::Float(left), ParameterValue::Float(right)) => {
            ParameterValue::Float(left + (right - left) * t)
        },
        (ParameterValue::Integer(left), ParameterValue::Integer(right)) => {
            let value = *left as f64 + (*right - *left) as f64 * t;
            ParameterValue::Integer(value.round() as i64)
        },
        _ => left.clone(),
    }
}

/// A registry of available effect definitions.
#[derive(Debug, Default, Clone)]
pub struct EffectRegistry {
    effects: BTreeMap<EffectTypeId, EffectDefinition>,
}

impl EffectRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a registry containing Beacon's built-in effects.
    #[must_use]
    pub fn with_builtins() -> Self {
        let mut registry = Self::new();
        for definition in builtin_effects() {
            registry
                .register(definition)
                .expect("built-in effect definitions are valid and unique");
        }
        registry
    }

    /// Registers an effect definition.
    pub fn register(&mut self, definition: EffectDefinition) -> Result<(), EffectError> {
        definition.validate()?;
        if self.effects.contains_key(&definition.id) {
            return Err(EffectError::DuplicateEffect(definition.id.to_string()));
        }
        self.effects.insert(definition.id.clone(), definition);
        Ok(())
    }

    /// Returns a definition by identifier.
    #[must_use]
    pub fn get(&self, id: &EffectTypeId) -> Option<&EffectDefinition> {
        self.effects.get(id)
    }

    /// Iterates over registered definitions in identifier order.
    pub fn iter(&self) -> impl Iterator<Item = &EffectDefinition> {
        self.effects.values()
    }

    /// Returns the number of registered effects.
    #[must_use]
    pub fn len(&self) -> usize {
        self.effects.len()
    }

    /// Returns `true` when no effects are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.effects.is_empty()
    }
}

fn float_parameter(
    key: &str,
    label: &str,
    min: f64,
    max: f64,
    default: f64,
) -> ParameterDefinition {
    ParameterDefinition {
        key: key.to_owned(),
        label: label.to_owned(),
        description: format!("{label} value."),
        kind: ParameterKind::Float { min, max, default },
    }
}

/// Returns the built-in effect definitions shipped with Beacon.
#[must_use]
pub fn builtin_effects() -> Vec<EffectDefinition> {
    vec![
        EffectDefinition {
            id: EffectTypeId::new("opacity").expect("valid built-in id"),
            name: "Opacity".to_owned(),
            description: "Blends a clip against the layers below it.".to_owned(),
            parameters: vec![float_parameter("amount", "Amount", 0.0, 1.0, 1.0)],
        },
        EffectDefinition {
            id: EffectTypeId::new("brightness").expect("valid built-in id"),
            name: "Brightness".to_owned(),
            description: "Adjusts luminance without changing chroma.".to_owned(),
            parameters: vec![float_parameter("amount", "Amount", -1.0, 1.0, 0.0)],
        },
        EffectDefinition {
            id: EffectTypeId::new("saturation").expect("valid built-in id"),
            name: "Saturation".to_owned(),
            description: "Adjusts colour intensity.".to_owned(),
            parameters: vec![float_parameter("amount", "Amount", 0.0, 2.0, 1.0)],
        },
        EffectDefinition {
            id: EffectTypeId::new("audio-gain").expect("valid built-in id"),
            name: "Audio Gain".to_owned(),
            description: "Applies gain to an audio clip.".to_owned(),
            parameters: vec![float_parameter("decibels", "Decibels", -60.0, 12.0, 0.0)],
        },
        EffectDefinition {
            id: EffectTypeId::new("transform").expect("valid built-in id"),
            name: "Transform".to_owned(),
            description: "Moves, scales, and rotates a visual layer around its centre.".to_owned(),
            parameters: vec![
                float_parameter("x", "X", -1.0, 1.0, 0.0),
                float_parameter("y", "Y", -1.0, 1.0, 0.0),
                float_parameter("scale", "Scale", 0.1, 4.0, 1.0),
                float_parameter("rotation", "Rotation", -180.0, 180.0, 0.0),
            ],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_are_valid_and_unique() {
        let registry = EffectRegistry::with_builtins();
        assert_eq!(registry.len(), 5);
        assert!(!registry.is_empty());
        for definition in registry.iter() {
            definition.validate().expect("valid built-in");
        }
    }

    #[test]
    fn instance_uses_defaults_and_validates() {
        let registry = EffectRegistry::with_builtins();
        let opacity = registry
            .get(&EffectTypeId::new("opacity").expect("id"))
            .expect("opacity");
        let instance = EffectInstance::from_definition(opacity);
        assert_eq!(
            instance.parameter("amount"),
            Some(&ParameterValue::Float(1.0))
        );
        instance.validate_against(opacity).expect("valid instance");
    }

    #[test]
    fn validation_rejects_out_of_range_values() {
        let registry = EffectRegistry::with_builtins();
        let opacity = registry
            .get(&EffectTypeId::new("opacity").expect("id"))
            .expect("opacity");
        let mut instance = EffectInstance::from_definition(opacity);
        instance.set_parameter("amount", ParameterValue::Float(2.0));
        assert!(matches!(
            instance.validate_against(opacity),
            Err(EffectError::ParameterOutOfRange { .. })
        ));
    }

    fn opacity() -> EffectDefinition {
        EffectRegistry::with_builtins()
            .get(&EffectTypeId::new("opacity").expect("id"))
            .expect("opacity")
            .clone()
    }

    #[test]
    fn keyframes_validate_and_evaluate_with_interpolation() {
        let definition = opacity();
        let mut instance = EffectInstance::from_definition(&definition);
        instance
            .set_keyframe(
                &definition,
                "amount",
                Keyframe::new(Frame::ZERO, ParameterValue::Float(0.0)),
            )
            .expect("first keyframe");
        instance
            .set_keyframe(
                &definition,
                "amount",
                Keyframe::new(Frame::new(10), ParameterValue::Float(1.0)),
            )
            .expect("second keyframe");
        assert_eq!(
            instance.value_at("amount", Frame::new(5)),
            Some(ParameterValue::Float(0.5))
        );
        assert_eq!(
            instance.value_at("amount", Frame::ZERO),
            Some(ParameterValue::Float(0.0))
        );
        assert_eq!(
            instance.value_at("amount", Frame::new(50)),
            Some(ParameterValue::Float(1.0))
        );
        assert_eq!(
            instance.evaluated_parameters(Frame::new(5)).get("amount"),
            Some(&ParameterValue::Float(0.5))
        );

        instance
            .set_keyframe(
                &definition,
                "amount",
                Keyframe::new(Frame::ZERO, ParameterValue::Float(0.0))
                    .with_interpolation(KeyframeInterpolation::Hold),
            )
            .expect("hold keyframe");
        assert_eq!(
            instance.value_at("amount", Frame::new(5)),
            Some(ParameterValue::Float(0.0))
        );

        instance
            .set_keyframe(
                &definition,
                "amount",
                Keyframe::new(Frame::ZERO, ParameterValue::Float(0.0))
                    .with_interpolation(KeyframeInterpolation::Ease),
            )
            .expect("ease keyframe");
        let Some(ParameterValue::Float(value)) = instance.value_at("amount", Frame::new(2)) else {
            panic!("expected a float");
        };
        assert!((value - 0.104).abs() < 1e-9);
        instance.validate_against(&definition).expect("valid");
    }

    #[test]
    fn keyframes_round_trip_through_json_and_remove_cleanly() {
        let definition = opacity();
        let mut instance = EffectInstance::from_definition(&definition);
        instance
            .set_keyframe(
                &definition,
                "amount",
                Keyframe::new(Frame::new(4), ParameterValue::Float(0.25)),
            )
            .expect("keyframe");
        let json = serde_json::to_string(&instance).expect("serialize");
        let decoded: EffectInstance = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(instance, decoded);
        assert_eq!(decoded.keyframes_for("amount").len(), 1);

        let removed = decoded
            .clone()
            .remove_keyframe("amount", Frame::new(4))
            .expect("remove");
        assert_eq!(removed.frame(), Frame::new(4));
        assert!(instance.keyframe_at("amount", Frame::new(4)).is_some());
        assert!(instance.keyframe_at("amount", Frame::new(5)).is_none());
        assert!(matches!(
            instance.remove_keyframe("amount", Frame::new(5)),
            Err(EffectError::KeyframeNotFound { .. })
        ));
        assert!(instance.clear_keyframes("amount"));
        assert!(instance.keyframes_for("amount").is_empty());
    }

    #[test]
    fn keyframe_validation_rejects_unsorted_and_invalid_values() {
        let definition = opacity();
        let mut instance = EffectInstance::from_definition(&definition);
        instance
            .set_keyframe(
                &definition,
                "amount",
                Keyframe::new(Frame::new(10), ParameterValue::Float(0.5)),
            )
            .expect("first keyframe");
        instance
            .keyframes
            .get_mut("amount")
            .expect("keyframes")
            .insert(0, Keyframe::new(Frame::new(20), ParameterValue::Float(0.8)));
        assert!(matches!(
            instance.validate_against(&definition),
            Err(EffectError::UnsortedKeyframes { .. })
        ));

        let mut instance = EffectInstance::from_definition(&definition);
        assert!(matches!(
            instance.set_keyframe(
                &definition,
                "amount",
                Keyframe::new(Frame::ZERO, ParameterValue::Float(2.0)),
            ),
            Err(EffectError::ParameterOutOfRange { .. })
        ));
        assert!(matches!(
            instance.set_keyframe(
                &definition,
                "missing",
                Keyframe::new(Frame::ZERO, ParameterValue::Float(0.5)),
            ),
            Err(EffectError::UnknownParameter { .. })
        ));
    }

    #[test]
    fn duplicate_registration_is_rejected() {
        let registry = EffectRegistry::with_builtins();
        let definition = registry.iter().next().expect("builtin").clone();
        let mut registry = registry;
        assert!(matches!(
            registry.register(definition),
            Err(EffectError::DuplicateEffect(_))
        ));
    }

    #[test]
    fn invalid_ids_are_rejected() {
        assert!(EffectTypeId::new("").is_err());
        assert!(EffectTypeId::new("Bad Id").is_err());
        assert!(EffectTypeId::new("valid-id_1.0").is_ok());
    }
}
