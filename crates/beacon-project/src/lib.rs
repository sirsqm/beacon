//! Project document model, settings, and persistence.
//!
//! A project is a self-contained document: settings, media library, and
//! timeline. The on-disk format is versioned JSON so external tools and the
//! future MCP bridge can inspect and modify projects without a UI.

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};

use beacon_core::{FrameRate, Resolution, SampleRate};
use beacon_media::{MediaAsset, MediaError, MediaLibrary};
use beacon_timeline::{Timeline, TimelineError, TrackKind};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Current project file schema version.
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// Errors produced while creating, validating, or persisting projects.
#[derive(Debug, Error)]
pub enum ProjectError {
    /// A project name must not be empty.
    #[error("project name must not be empty")]
    InvalidName,
    /// A project file uses an unsupported schema version.
    #[error("unsupported project schema version {found}; this build supports up to {supported}")]
    UnsupportedSchemaVersion {
        /// Version found in the file.
        found: u32,
        /// Highest version supported by this build.
        supported: u32,
    },
    /// JSON serialization or deserialization failed.
    #[error("project JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// A filesystem operation failed.
    #[error("project I/O error for {path}: {source}")]
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },
    /// Timeline validation failed.
    #[error(transparent)]
    Timeline(#[from] TimelineError),
    /// Media library validation failed.
    #[error(transparent)]
    Media(#[from] MediaError),
    /// Settings validation failed.
    #[error("invalid project settings: {0}")]
    Settings(String),
}

/// Format and timing settings shared by every track.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSettings {
    frame_rate: FrameRate,
    resolution: Resolution,
    sample_rate: SampleRate,
}

impl ProjectSettings {
    /// Creates project settings.
    #[must_use]
    pub const fn new(
        frame_rate: FrameRate,
        resolution: Resolution,
        sample_rate: SampleRate,
    ) -> Self {
        Self {
            frame_rate,
            resolution,
            sample_rate,
        }
    }

    /// Returns the project frame rate.
    #[must_use]
    pub const fn frame_rate(self) -> FrameRate {
        self.frame_rate
    }

    /// Returns the project resolution.
    #[must_use]
    pub const fn resolution(self) -> Resolution {
        self.resolution
    }

    /// Returns the project audio sample rate.
    #[must_use]
    pub const fn sample_rate(self) -> SampleRate {
        self.sample_rate
    }

    /// Validates settings.
    pub fn validate(self) -> Result<(), ProjectError> {
        if self.resolution.width() == 0 || self.resolution.height() == 0 {
            return Err(ProjectError::Settings(
                "resolution must be non-zero".to_owned(),
            ));
        }
        Ok(())
    }
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self {
            frame_rate: FrameRate::fps_30(),
            resolution: Resolution::hd_1080p(),
            sample_rate: SampleRate::hz_48k(),
        }
    }
}

/// Resolves a path against the current working directory when it is relative.
fn absolute_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    std::env::current_dir()
        .map(|current| current.join(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// Returns the directory that owns a project file.
fn project_directory(project_path: &Path) -> PathBuf {
    match project_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => absolute_path(parent),
        _ => absolute_path(Path::new("")),
    }
}

/// A Beacon project document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    schema_version: u32,
    name: String,
    settings: ProjectSettings,
    timeline: Timeline,
    media: MediaLibrary,
}

impl Project {
    /// Creates a project with one video track and one audio track.
    pub fn new(name: impl Into<String>, settings: ProjectSettings) -> Result<Self, ProjectError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(ProjectError::InvalidName);
        }
        settings.validate()?;
        let mut timeline = Timeline::new();
        timeline.add_track("Video 1", TrackKind::Video)?;
        timeline.add_track("Audio 1", TrackKind::Audio)?;
        Ok(Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            name,
            settings,
            timeline,
            media: MediaLibrary::new(),
        })
    }

    /// Creates a project with an empty timeline.
    pub fn empty(name: impl Into<String>, settings: ProjectSettings) -> Result<Self, ProjectError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(ProjectError::InvalidName);
        }
        settings.validate()?;
        Ok(Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            name,
            settings,
            timeline: Timeline::new(),
            media: MediaLibrary::new(),
        })
    }

    /// Returns the project schema version.
    #[must_use]
    pub const fn schema_version(&self) -> u32 {
        self.schema_version
    }

    /// Returns the project name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the project settings.
    #[must_use]
    pub const fn settings(&self) -> ProjectSettings {
        self.settings
    }

    /// Returns the project timeline.
    #[must_use]
    pub const fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// Returns the project media library.
    #[must_use]
    pub const fn media(&self) -> &MediaLibrary {
        &self.media
    }

    /// Returns the media library mutably for import/remove operations.
    pub fn media_mut(&mut self) -> &mut MediaLibrary {
        &mut self.media
    }

    /// Returns the timeline mutably for editing operations.
    pub fn timeline_mut(&mut self) -> &mut Timeline {
        &mut self.timeline
    }

    /// Renames the project.
    pub fn rename(&mut self, name: impl Into<String>) -> Result<(), ProjectError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(ProjectError::InvalidName);
        }
        self.name = name;
        Ok(())
    }

    /// Replaces project settings.
    pub fn set_settings(&mut self, settings: ProjectSettings) -> Result<(), ProjectError> {
        settings.validate()?;
        self.settings = settings;
        Ok(())
    }

    /// Adds a media asset to the project library.
    pub fn add_asset(&mut self, asset: MediaAsset) -> Result<(), ProjectError> {
        self.media.add(asset)?;
        Ok(())
    }

    /// Removes a media asset from the project library.
    pub fn remove_asset(&mut self, id: beacon_core::AssetId) -> Result<MediaAsset, ProjectError> {
        Ok(self.media.remove(id)?)
    }

    /// Validates the project's structural invariants.
    pub fn validate(&self) -> Result<(), ProjectError> {
        if self.name.trim().is_empty() {
            return Err(ProjectError::InvalidName);
        }
        if self.schema_version != CURRENT_SCHEMA_VERSION {
            return Err(ProjectError::UnsupportedSchemaVersion {
                found: self.schema_version,
                supported: CURRENT_SCHEMA_VERSION,
            });
        }
        self.settings.validate()?;
        self.timeline.validate()?;
        Ok(())
    }

    /// Serializes the project to pretty-printed JSON.
    pub fn to_json(&self) -> Result<String, ProjectError> {
        self.validate()?;
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Deserializes and validates a project from JSON.
    pub fn from_json(json: &str) -> Result<Self, ProjectError> {
        let project: Self = serde_json::from_str(json)?;
        if project.schema_version > CURRENT_SCHEMA_VERSION {
            return Err(ProjectError::UnsupportedSchemaVersion {
                found: project.schema_version,
                supported: CURRENT_SCHEMA_VERSION,
            });
        }
        project.validate()?;
        Ok(project)
    }

    /// Saves the project to a JSON file.
    ///
    /// Media paths inside the project directory are written relative to the
    /// project file so the project and its media can be moved together. Media
    /// outside the project directory keeps its absolute path. The in-memory
    /// project is not modified.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ProjectError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|source| ProjectError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let mut portable = self.clone();
        portable.rebase_media_paths(&project_directory(path), true);
        let json = portable.to_json()?;
        fs::write(path, json).map_err(|source| ProjectError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Loads a project from a JSON file.
    ///
    /// Relative media paths are resolved against the project file's directory.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ProjectError> {
        let path = path.as_ref();
        let json = fs::read_to_string(path).map_err(|source| ProjectError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let mut project = Self::from_json(&json)?;
        project.rebase_media_paths(&project_directory(path), false);
        Ok(project)
    }

    fn rebase_media_paths(&mut self, project_dir: &Path, to_relative: bool) {
        for asset in self.media.iter_mut() {
            if to_relative {
                if asset.path().is_relative() {
                    continue;
                }
                let relative = asset
                    .path()
                    .strip_prefix(project_dir)
                    .ok()
                    .filter(|path| !path.as_os_str().is_empty())
                    .map(Path::to_path_buf);
                if let Some(relative) = relative {
                    asset.set_path(relative);
                }
            } else if asset.path().is_relative() {
                let resolved = project_dir.join(asset.path());
                asset.set_path(resolved);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beacon_core::{AssetId, Frame, TimeRange};
    use beacon_effects::{EffectInstance, EffectRegistry, EffectTypeId, Keyframe, ParameterValue};
    use beacon_media::MediaKind;
    use beacon_timeline::{Clip, Marker, MarkerColor, TransitionKind};

    fn project() -> Project {
        Project::new("Test Project", ProjectSettings::default()).expect("project")
    }

    #[test]
    fn new_project_has_default_tracks() {
        let project = project();
        assert_eq!(project.timeline().tracks().len(), 2);
        assert_eq!(project.timeline().tracks()[0].kind(), TrackKind::Video);
        assert_eq!(project.timeline().tracks()[1].kind(), TrackKind::Audio);
    }

    #[test]
    fn json_round_trip_preserves_document() {
        let mut project = project();
        let asset = MediaAsset::new(
            AssetId::new(),
            "sample.mp4",
            "media/sample.mp4",
            MediaKind::Video,
        )
        .expect("asset")
        .with_duration(Frame::new(300));
        project.add_asset(asset).expect("asset");
        let track = project.timeline().tracks()[0].id();
        let clip = Clip::new(
            project.media().iter().next().expect("asset").id(),
            "clip",
            TimeRange::new(Frame::ZERO, Frame::new(120)),
            Frame::ZERO,
        )
        .expect("clip");
        let clip_id = project.timeline_mut().add_clip(track, clip).expect("clip");
        let definition = EffectRegistry::with_builtins()
            .get(&EffectTypeId::new("opacity").expect("id"))
            .expect("opacity")
            .clone();
        let mut effect = EffectInstance::from_definition(&definition);
        effect
            .set_keyframe(
                &definition,
                "amount",
                Keyframe::new(Frame::ZERO, ParameterValue::Float(0.0)),
            )
            .expect("first keyframe");
        effect
            .set_keyframe(
                &definition,
                "amount",
                Keyframe::new(Frame::new(60), ParameterValue::Float(1.0)),
            )
            .expect("second keyframe");
        project
            .timeline_mut()
            .add_effect(track, clip_id, effect)
            .expect("effect");
        project
            .timeline_mut()
            .add_marker(Marker::new(Frame::new(45), "Intro", MarkerColor::Green).expect("marker"))
            .expect("marker");
        project
            .timeline_mut()
            .set_in_point(Frame::new(12))
            .expect("in point");
        project
            .timeline_mut()
            .set_out_point(Frame::new(72))
            .expect("out point");
        let json = project.to_json().expect("serialize");
        let decoded = Project::from_json(&json).expect("deserialize");
        assert_eq!(project, decoded);
    }

    #[test]
    fn json_round_trip_preserves_audio_transitions() {
        let mut project = project();
        let asset = MediaAsset::new(
            AssetId::new(),
            "music.wav",
            "media/music.wav",
            MediaKind::Audio,
        )
        .expect("asset")
        .with_duration(Frame::new(300));
        let asset_id = asset.id();
        project.add_asset(asset).expect("asset");
        let track = project.timeline().tracks()[1].id();
        let left = Clip::new(
            asset_id,
            "left",
            TimeRange::new(Frame::ZERO, Frame::new(60)),
            Frame::ZERO,
        )
        .expect("left clip");
        let right = Clip::new(
            asset_id,
            "right",
            TimeRange::new(Frame::new(60), Frame::new(60)),
            Frame::new(20),
        )
        .expect("right clip");
        let left_id = project.timeline_mut().add_clip(track, left).expect("left");
        let right_id = project
            .timeline_mut()
            .add_clip(track, right)
            .expect("right");
        project
            .timeline_mut()
            .add_transition(
                track,
                left_id,
                right_id,
                Frame::new(12),
                TransitionKind::AudioCrossfade,
            )
            .expect("transition");
        let json = project.to_json().expect("serialize");
        assert!(json.contains("\"kind\": \"audio_crossfade\""));
        let decoded = Project::from_json(&json).expect("deserialize");
        assert_eq!(project, decoded);
        decoded.timeline().validate().expect("valid timeline");
    }

    #[test]
    fn documents_without_markers_load_with_an_empty_marker_list() {
        let json = r#"{
            "schema_version": 1,
            "name": "legacy",
            "settings": {
                "frame_rate": {"numerator": 30, "denominator": 1},
                "resolution": {"width": 1920, "height": 1080},
                "sample_rate": 48000
            },
            "timeline": {"tracks": []},
            "media": {"assets": []}
        }"#;
        let project = Project::from_json(json).expect("legacy project");
        assert!(project.timeline().markers().is_empty());
        assert!(project.timeline().work_range().is_none());
    }

    #[test]
    fn unsupported_schema_versions_are_rejected() {
        let json = r#"{
            "schema_version": 999,
            "name": "future",
            "settings": {
                "frame_rate": {"numerator": 30, "denominator": 1},
                "resolution": {"width": 1920, "height": 1080},
                "sample_rate": 48000
            },
            "timeline": {"tracks": []},
            "media": {"assets": []}
        }"#;
        assert!(matches!(
            Project::from_json(json),
            Err(ProjectError::UnsupportedSchemaVersion { found: 999, .. })
        ));
    }

    #[test]
    fn empty_names_are_rejected() {
        assert!(matches!(
            Project::new("  ", ProjectSettings::default()),
            Err(ProjectError::InvalidName)
        ));
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("beacon-test-{}", uuid::Uuid::new_v4()));
        let path = dir.join("project.json");
        let project = project();
        project.save(&path).expect("save");
        let loaded = Project::load(&path).expect("load");
        assert_eq!(project, loaded);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn save_writes_relative_media_paths_and_load_resolves_them() {
        let dir = std::env::temp_dir().join(format!("beacon-test-{}", uuid::Uuid::new_v4()));
        let media_path = dir.join("media").join("clip.mp4");
        fs::create_dir_all(media_path.parent().expect("media parent")).expect("media directory");
        fs::write(&media_path, b"placeholder").expect("media placeholder");
        let project_path = dir.join("project.json");

        let mut project = project();
        let asset =
            MediaAsset::new(AssetId::new(), "clip", &media_path, MediaKind::Video).expect("asset");
        let asset_id = asset.id();
        project.add_asset(asset).expect("asset");
        project.save(&project_path).expect("save");

        let stored: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&project_path).expect("read project"))
                .expect("parse project");
        let expected = Path::new("media").join("clip.mp4");
        let expected = expected.to_string_lossy();
        assert_eq!(
            stored["media"]["assets"][0]["path"].as_str(),
            Some(expected.as_ref())
        );
        assert_eq!(
            project.media().get(asset_id).expect("asset").path(),
            media_path
        );

        let loaded = Project::load(&project_path).expect("load");
        assert_eq!(
            loaded.media().get(asset_id).expect("asset").path(),
            media_path
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn save_preserves_media_paths_outside_the_project_directory() {
        let project_dir =
            std::env::temp_dir().join(format!("beacon-project-{}", uuid::Uuid::new_v4()));
        let media_dir = std::env::temp_dir().join(format!("beacon-media-{}", uuid::Uuid::new_v4()));
        let media_path = media_dir.join("clip.mp4");
        fs::create_dir_all(&media_dir).expect("media directory");
        fs::write(&media_path, b"placeholder").expect("media placeholder");
        let project_path = project_dir.join("project.json");

        let mut project = project();
        let asset = MediaAsset::new(AssetId::new(), "external", &media_path, MediaKind::Video)
            .expect("asset");
        let asset_id = asset.id();
        project.add_asset(asset).expect("asset");
        project.save(&project_path).expect("save");

        let stored: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&project_path).expect("read project"))
                .expect("parse project");
        let expected = media_path.to_string_lossy();
        assert_eq!(
            stored["media"]["assets"][0]["path"].as_str(),
            Some(expected.as_ref())
        );

        let loaded = Project::load(&project_path).expect("load");
        assert_eq!(
            loaded.media().get(asset_id).expect("asset").path(),
            media_path
        );
        let _ = fs::remove_dir_all(project_dir);
        let _ = fs::remove_dir_all(media_dir);
    }
}
