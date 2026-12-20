//! Export settings, presets, job state management, and the FFmpeg-backed runner.
//!
//! This crate defines the stable configuration and job lifecycle shared by the
//! UI, the reference runner, and future AI tools. Encoding is delegated to an
//! external FFmpeg process so the core stays free of codec libraries.

#![forbid(unsafe_code)]

use std::fmt;
use std::path::PathBuf;

use beacon_core::{FrameRate, Resolution, SampleRate};
use beacon_project::{Project, ProjectSettings};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

mod queue;
mod runner;

pub use queue::ExportQueue;
pub use runner::{ExportReport, ExportRunError, export_project};

/// Container format for an export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Container {
    /// MPEG-4 container.
    Mp4,
    /// Matroska container.
    Mkv,
    /// WebM container.
    Webm,
    /// QuickTime container.
    Mov,
}

impl Container {
    /// Returns `true` when the container accepts the video codec.
    #[must_use]
    pub const fn supports_video(self, codec: VideoCodec) -> bool {
        match self {
            Self::Mp4 => matches!(codec, VideoCodec::H264 | VideoCodec::H265 | VideoCodec::Av1),
            Self::Mkv => true,
            Self::Webm => matches!(codec, VideoCodec::Vp9 | VideoCodec::Av1),
            Self::Mov => matches!(
                codec,
                VideoCodec::H264 | VideoCodec::H265 | VideoCodec::ProRes
            ),
        }
    }

    /// Returns `true` when the container accepts the audio codec.
    #[must_use]
    pub const fn supports_audio(self, codec: AudioCodec) -> bool {
        match self {
            Self::Mp4 | Self::Mkv | Self::Mov => true,
            Self::Webm => matches!(codec, AudioCodec::Opus),
        }
    }

    /// Returns the conventional file extension.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Webm => "webm",
            Self::Mov => "mov",
        }
    }
}

/// Video codec identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    /// H.264 / AVC.
    H264,
    /// H.265 / HEVC.
    H265,
    /// AV1.
    Av1,
    /// VP9.
    Vp9,
    /// Apple ProRes.
    ProRes,
}

/// Audio codec identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioCodec {
    /// AAC.
    Aac,
    /// Opus.
    Opus,
    /// FLAC.
    Flac,
    /// Signed 16-bit little-endian PCM.
    PcmS16Le,
}

/// Video stream settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoSettings {
    /// Video codec.
    pub codec: VideoCodec,
    /// Output resolution.
    pub resolution: Resolution,
    /// Output frame rate.
    pub frame_rate: FrameRate,
    /// Target bitrate in kilobits per second.
    pub bitrate_kbps: u32,
    /// Optional constant-rate-factor quality control.
    pub crf: Option<u8>,
}

impl VideoSettings {
    /// Creates and validates video settings.
    pub fn new(
        codec: VideoCodec,
        resolution: Resolution,
        frame_rate: FrameRate,
        bitrate_kbps: u32,
        crf: Option<u8>,
    ) -> Result<Self, ExportError> {
        if bitrate_kbps == 0 {
            return Err(ExportError::InvalidSettings(
                "video bitrate must be greater than zero".to_owned(),
            ));
        }
        Ok(Self {
            codec,
            resolution,
            frame_rate,
            bitrate_kbps,
            crf,
        })
    }
}

/// Audio stream settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioSettings {
    /// Audio codec.
    pub codec: AudioCodec,
    /// Sample rate.
    pub sample_rate: SampleRate,
    /// Channel count.
    pub channels: u16,
    /// Target bitrate in kilobits per second.
    pub bitrate_kbps: u32,
}

impl AudioSettings {
    /// Creates and validates audio settings.
    pub fn new(
        codec: AudioCodec,
        sample_rate: SampleRate,
        channels: u16,
        bitrate_kbps: u32,
    ) -> Result<Self, ExportError> {
        if !(1..=32).contains(&channels) {
            return Err(ExportError::InvalidSettings(format!(
                "audio channel count {channels} is outside 1..=32"
            )));
        }
        if bitrate_kbps == 0 {
            return Err(ExportError::InvalidSettings(
                "audio bitrate must be greater than zero".to_owned(),
            ));
        }
        Ok(Self {
            codec,
            sample_rate,
            channels,
            bitrate_kbps,
        })
    }
}

/// Complete export configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportSettings {
    /// Container format.
    pub container: Container,
    /// Video stream, or `None` for audio-only exports.
    pub video: Option<VideoSettings>,
    /// Audio stream, or `None` for video-only exports.
    pub audio: Option<AudioSettings>,
}

impl ExportSettings {
    /// Validates stream presence and container compatibility.
    pub fn validate(&self) -> Result<(), ExportError> {
        if self.video.is_none() && self.audio.is_none() {
            return Err(ExportError::InvalidSettings(
                "export must contain a video or audio stream".to_owned(),
            ));
        }
        if let Some(video) = self.video
            && !self.container.supports_video(video.codec)
        {
            return Err(ExportError::InvalidSettings(format!(
                "container {:?} does not support video codec {:?}",
                self.container, video.codec
            )));
        }
        if let Some(audio) = self.audio
            && !self.container.supports_audio(audio.codec)
        {
            return Err(ExportError::InvalidSettings(format!(
                "container {:?} does not support audio codec {:?}",
                self.container, audio.codec
            )));
        }
        Ok(())
    }
}

/// A named, reusable export configuration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportPreset {
    /// Preset name shown in the UI.
    pub name: String,
    /// Export settings.
    pub settings: ExportSettings,
}

impl ExportPreset {
    /// 1080p H.264/AAC preset matching the project frame rate.
    pub fn h264_1080p(project: &Project) -> Result<Self, ExportError> {
        Self::h264_with_resolution(project, Resolution::hd_1080p(), "1080p H.264")
    }

    /// H.264/AAC preset using the project resolution.
    pub fn h264_source(project: &Project) -> Result<Self, ExportError> {
        Self::h264_with_resolution(project, project.settings().resolution(), "Source H.264")
    }

    /// Audio-only AAC preset.
    pub fn audio_only(project: &Project) -> Result<Self, ExportError> {
        let settings = ExportSettings {
            container: Container::Mp4,
            video: None,
            audio: Some(audio_aac(project.settings())),
        };
        settings.validate()?;
        Ok(Self {
            name: "Audio only".to_owned(),
            settings,
        })
    }

    fn h264_with_resolution(
        project: &Project,
        resolution: Resolution,
        name: &str,
    ) -> Result<Self, ExportError> {
        let settings = ExportSettings {
            container: Container::Mp4,
            video: Some(VideoSettings::new(
                VideoCodec::H264,
                resolution,
                project.settings().frame_rate(),
                12_000,
                Some(20),
            )?),
            audio: Some(audio_aac(project.settings())),
        };
        settings.validate()?;
        Ok(Self {
            name: name.to_owned(),
            settings,
        })
    }
}

fn audio_aac(settings: ProjectSettings) -> AudioSettings {
    AudioSettings {
        codec: AudioCodec::Aac,
        sample_rate: settings.sample_rate(),
        channels: 2,
        bitrate_kbps: 192,
    }
}

/// Stable identifier for an export job.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExportJobId(Uuid);

impl ExportJobId {
    /// Creates a new random job identifier.
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for ExportJobId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for ExportJobId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// Lifecycle state of an export job.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ExportState {
    /// Waiting to start.
    Queued,
    /// Encoding in progress.
    Running {
        /// Progress in the range 0.0..=1.0.
        progress: f32,
    },
    /// Finished successfully.
    Completed {
        /// Output file path.
        output: PathBuf,
    },
    /// Failed with a message.
    Failed {
        /// Failure description.
        message: String,
    },
    /// Cancelled by the user or caller.
    Cancelled,
}

impl ExportState {
    /// Returns `true` when the job has reached a terminal state.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        matches!(
            self,
            Self::Completed { .. } | Self::Failed { .. } | Self::Cancelled
        )
    }

    /// Returns the current progress in the range 0.0..=1.0.
    #[must_use]
    pub const fn progress(&self) -> f32 {
        match self {
            Self::Queued => 0.0,
            Self::Running { progress } => *progress,
            Self::Completed { .. } => 1.0,
            Self::Failed { .. } | Self::Cancelled => 0.0,
        }
    }
}

impl fmt::Display for ExportState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Queued => formatter.write_str("queued"),
            Self::Running { .. } => formatter.write_str("running"),
            Self::Completed { .. } => formatter.write_str("completed"),
            Self::Failed { .. } => formatter.write_str("failed"),
            Self::Cancelled => formatter.write_str("cancelled"),
        }
    }
}

/// A single export operation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportJob {
    id: ExportJobId,
    output: PathBuf,
    settings: ExportSettings,
    state: ExportState,
}

impl ExportJob {
    /// Creates a queued export job.
    pub fn new(output: impl Into<PathBuf>, settings: ExportSettings) -> Result<Self, ExportError> {
        settings.validate()?;
        let output = output.into();
        if output.as_os_str().is_empty() {
            return Err(ExportError::InvalidSettings(
                "output path must not be empty".to_owned(),
            ));
        }
        Ok(Self {
            id: ExportJobId::new(),
            output,
            settings,
            state: ExportState::Queued,
        })
    }

    /// Returns the job identifier.
    #[must_use]
    pub const fn id(&self) -> ExportJobId {
        self.id
    }

    /// Returns the output path.
    #[must_use]
    pub fn output(&self) -> &std::path::Path {
        &self.output
    }

    /// Returns the export settings.
    #[must_use]
    pub const fn settings(&self) -> ExportSettings {
        self.settings
    }

    /// Returns the current state.
    #[must_use]
    pub const fn state(&self) -> &ExportState {
        &self.state
    }

    /// Starts a queued job.
    pub fn start(&mut self) -> Result<(), ExportError> {
        self.transition_from_queued(ExportState::Running { progress: 0.0 })
    }

    /// Updates progress on a running job.
    pub fn set_progress(&mut self, progress: f32) -> Result<(), ExportError> {
        if !progress.is_finite() || !(0.0..=1.0).contains(&progress) {
            return Err(ExportError::InvalidProgress(progress));
        }
        match &mut self.state {
            ExportState::Running { progress: current } => {
                *current = progress;
                Ok(())
            },
            other => Err(ExportError::InvalidTransition {
                from: other.to_string(),
                action: "set progress".to_owned(),
            }),
        }
    }

    /// Marks a running job as complete.
    pub fn complete(&mut self) -> Result<(), ExportError> {
        match &self.state {
            ExportState::Running { .. } => {
                self.state = ExportState::Completed {
                    output: self.output.clone(),
                };
                Ok(())
            },
            other => Err(ExportError::InvalidTransition {
                from: other.to_string(),
                action: "complete".to_owned(),
            }),
        }
    }

    /// Marks a job as failed.
    pub fn fail(&mut self, message: impl Into<String>) -> Result<(), ExportError> {
        if self.state.is_finished() {
            return Err(ExportError::InvalidTransition {
                from: self.state.to_string(),
                action: "fail".to_owned(),
            });
        }
        self.state = ExportState::Failed {
            message: message.into(),
        };
        Ok(())
    }

    /// Cancels a queued or running job.
    pub fn cancel(&mut self) -> Result<(), ExportError> {
        if self.state.is_finished() {
            return Err(ExportError::InvalidTransition {
                from: self.state.to_string(),
                action: "cancel".to_owned(),
            });
        }
        self.state = ExportState::Cancelled;
        Ok(())
    }

    /// Returns a failed or cancelled job to the queue.
    pub fn retry(&mut self) -> Result<(), ExportError> {
        match self.state {
            ExportState::Failed { .. } | ExportState::Cancelled => {
                self.state = ExportState::Queued;
                Ok(())
            },
            _ => Err(ExportError::InvalidTransition {
                from: self.state.to_string(),
                action: "retry".to_owned(),
            }),
        }
    }

    fn transition_from_queued(&mut self, next: ExportState) -> Result<(), ExportError> {
        if matches!(self.state, ExportState::Queued) {
            self.state = next;
            Ok(())
        } else {
            Err(ExportError::InvalidTransition {
                from: self.state.to_string(),
                action: "start".to_owned(),
            })
        }
    }
}

/// Errors produced by export configuration and job state transitions.
#[derive(Debug, Error, Clone, PartialEq)]
#[allow(clippy::enum_variant_names)] // Every variant describes invalid export state.
pub enum ExportError {
    /// Export settings are invalid.
    #[error("invalid export settings: {0}")]
    InvalidSettings(String),
    /// Progress must be finite and in the range 0.0..=1.0.
    #[error("invalid export progress {0}")]
    InvalidProgress(f32),
    /// The requested transition is not valid from the current state.
    #[error("cannot {action} an export job in state {from}")]
    InvalidTransition {
        /// Current state.
        from: String,
        /// Requested action.
        action: String,
    },
    /// The job identifier is not present in the queue.
    #[error("export job {0} was not found")]
    JobNotFound(ExportJobId),
    /// Another export job is already active.
    #[error("export job {0} is already active")]
    JobActive(ExportJobId),
}

#[cfg(test)]
mod tests {
    use super::*;
    use beacon_project::ProjectSettings;

    fn project() -> Project {
        Project::new("Export", ProjectSettings::default()).expect("project")
    }

    fn settings() -> ExportSettings {
        ExportPreset::h264_1080p(&project())
            .expect("preset")
            .settings
    }

    #[test]
    fn presets_match_project_settings() {
        let project = project();
        let preset = ExportPreset::h264_1080p(&project).expect("preset");
        assert_eq!(
            preset.settings.video.expect("video").frame_rate,
            project.settings().frame_rate()
        );
        assert_eq!(
            preset.settings.audio.expect("audio").sample_rate,
            project.settings().sample_rate()
        );
    }

    #[test]
    fn incompatible_container_is_rejected() {
        let settings = ExportSettings {
            container: Container::Webm,
            video: Some(
                VideoSettings::new(
                    VideoCodec::H264,
                    Resolution::hd_1080p(),
                    FrameRate::fps_30(),
                    5_000,
                    None,
                )
                .expect("video"),
            ),
            audio: Some(
                AudioSettings::new(AudioCodec::Aac, SampleRate::hz_48k(), 2, 192).expect("audio"),
            ),
        };
        assert!(matches!(
            settings.validate(),
            Err(ExportError::InvalidSettings(_))
        ));
    }

    #[test]
    fn job_progresses_through_lifecycle() {
        let mut job = ExportJob::new("out.mp4", settings()).expect("job");
        assert_eq!(job.state(), &ExportState::Queued);
        job.start().expect("start");
        job.set_progress(0.5).expect("progress");
        assert!((job.state().progress() - 0.5).abs() < f32::EPSILON);
        job.complete().expect("complete");
        assert!(job.state().is_finished());
        assert!(matches!(
            job.state(),
            ExportState::Completed { output } if output == std::path::Path::new("out.mp4")
        ));
    }

    #[test]
    fn invalid_transitions_are_rejected() {
        let mut job = ExportJob::new("out.mp4", settings()).expect("job");
        assert!(job.complete().is_err());
        job.start().expect("start");
        assert!(job.start().is_err());
        assert!(job.set_progress(1.5).is_err());
        job.cancel().expect("cancel");
        assert!(job.cancel().is_err());
    }
}
