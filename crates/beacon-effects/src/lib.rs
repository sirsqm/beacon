//! Extensible effect definitions, parameter metadata, and a registry.
//!
//! Beacon separates an effect *definition* (metadata and parameter schema)
//! from an effect *instance* (a configured node attached to a clip). Render and
//! audio backends consume instances through the definitions in this crate.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

use beacon_core::EffectId;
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

/// A configured effect attached to a clip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectInstance {
    id: EffectId,
    effect: EffectTypeId,
    enabled: bool,
    parameters: BTreeMap<String, ParameterValue>,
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
        Ok(())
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
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_are_valid_and_unique() {
        let registry = EffectRegistry::with_builtins();
        assert_eq!(registry.len(), 4);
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
