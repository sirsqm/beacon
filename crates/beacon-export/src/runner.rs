//! FFmpeg-backed export execution.

use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use beacon_audio::{AudioFormat, AudioSource, mix_timeline};
use beacon_core::{Frame, FrameRate, TimeRange};
use beacon_media::ffmpeg_binary;
use beacon_project::Project;
use beacon_render::{CpuCompositor, FrameSource, PreviewQuality, RenderRequest, plan_frame};
use thiserror::Error;
use uuid::Uuid;

use crate::{AudioCodec, Container, ExportSettings, VideoCodec};

/// A completed export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportReport {
    /// Output path.
    pub output: PathBuf,
    /// Number of video frames rendered.
    pub frames: u64,
    /// Timeline range exported.
    pub range: TimeRange,
}

/// Errors produced while executing an export.
#[derive(Debug, Error)]
pub enum ExportRunError {
    /// Export settings are invalid.
    #[error("invalid export settings: {0}")]
    InvalidSettings(String),
    /// The project has no frames in the export range.
    #[error("the export range is empty")]
    EmptyRange,
    /// A filesystem operation failed.
    #[error("failed to access {path}: {source}")]
    Io {
        /// Path involved in the failure.
        path: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },
    /// A video frame could not be composited.
    #[error("failed to render frame {frame}: {message}")]
    Render {
        /// Timeline frame.
        frame: Frame,
        /// Failure description.
        message: String,
    },
    /// The audio mixdown failed.
    #[error("failed to mix audio: {0}")]
    Audio(String),
    /// FFmpeg failed.
    #[error("ffmpeg export failed: {0}")]
    Ffmpeg(String),
    /// The caller cancelled the export.
    #[error("export cancelled")]
    Cancelled,
}

/// Renders a project range and encodes it with FFmpeg.
///
/// Video frames are composited on the CPU and streamed to FFmpeg as RGBA. Audio
/// is mixed to interleaved f32 PCM and supplied as a second input. The callback
/// receives progress in the range `0.0..=1.0`.
pub fn export_project<F, A>(
    project: &Project,
    settings: &ExportSettings,
    output: &Path,
    frame_source: F,
    audio_source: A,
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<ExportReport, ExportRunError>
where
    F: FrameSource,
    A: AudioSource,
{
    settings
        .validate()
        .map_err(|error| ExportRunError::InvalidSettings(error.to_string()))?;
    let duration = project.timeline().duration();
    let requested = project
        .timeline()
        .work_range()
        .filter(|range| !range.is_empty())
        .unwrap_or_else(|| TimeRange::new(Frame::ZERO, duration));
    let start = requested.start().min(duration);
    let end = requested.end().min(duration);
    let range = TimeRange::new(start, end.saturating_sub(start));
    if range.is_empty() {
        return Err(ExportRunError::EmptyRange);
    }
    if let Some(video) = settings.video
        && video.frame_rate != project.settings().frame_rate()
    {
        return Err(ExportRunError::InvalidSettings(
            "the export frame rate must match the project frame rate".to_owned(),
        ));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(ExportRunError::Cancelled);
    }
    progress(0.0);

    let mut audio_file = None;
    if let Some(audio) = settings.audio {
        let format = AudioFormat::new(audio.sample_rate, audio.channels)
            .map_err(|error| ExportRunError::InvalidSettings(error.to_string()))?;
        let mut source = audio_source;
        let mixed = mix_timeline(
            project,
            format,
            range.start(),
            range.duration().get(),
            &mut source,
        )
        .map_err(|error| ExportRunError::Audio(error.to_string()))?;
        audio_file = Some(TempPcm::write(mixed.samples())?);
    }

    if cancel.load(Ordering::Relaxed) {
        return Err(ExportRunError::Cancelled);
    }
    let temp_output = TempOutput::new(output);
    let args = build_ffmpeg_args(
        settings,
        temp_output.path(),
        audio_file.as_ref().map(TempPcm::path),
        range,
        project.settings().frame_rate(),
    );
    let mut child = Command::new(ffmpeg_binary())
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| ExportRunError::Io {
            path: ffmpeg_binary(),
            source: error,
        })?;

    let stderr_handle = child.stderr.take().map(|mut stderr| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stderr.read_to_end(&mut bytes);
            bytes
        })
    });

    let mut frames = 0_u64;
    if let Some(video) = settings.video {
        let mut compositor = CpuCompositor::new(frame_source);
        let Some(mut stdin) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ExportRunError::Ffmpeg(
                "ffmpeg did not expose its standard input".to_owned(),
            ));
        };
        for frame in range.start().get()..range.end().get() {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ExportRunError::Cancelled);
            }
            let frame = Frame::new(frame);
            let plan = plan_frame(project, frame);
            let request = RenderRequest {
                frame,
                output: video.resolution,
                quality: PreviewQuality::Full,
                frame_rate: video.frame_rate,
            };
            let composited = match compositor.render(&request, &plan) {
                Ok(frame) => frame,
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ExportRunError::Render {
                        frame,
                        message: error.to_string(),
                    });
                },
            };
            if let Err(error) = stdin.write_all(composited.rgba()) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ExportRunError::Io {
                    path: output.to_owned(),
                    source: error,
                });
            }
            frames += 1;
            let done = frames as f32 / range.duration().get() as f32;
            progress(done.clamp(0.0, 1.0));
        }
        drop(stdin);
    } else {
        drop(child.stdin.take());
    }

    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(handle) = stderr_handle {
                let _ = handle.join();
            }
            return Err(ExportRunError::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(25)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(handle) = stderr_handle {
                    let _ = handle.join();
                }
                return Err(ExportRunError::Io {
                    path: ffmpeg_binary(),
                    source: error,
                });
            },
        }
    };
    let stderr = stderr_handle
        .map(|handle| handle.join().unwrap_or_default())
        .unwrap_or_default();
    if !status.success() {
        let message = String::from_utf8_lossy(&stderr).trim().to_owned();
        return Err(ExportRunError::Ffmpeg(if message.is_empty() {
            format!("ffmpeg exited with {status}")
        } else {
            message
        }));
    }
    temp_output.commit(output)?;
    progress(1.0);
    Ok(ExportReport {
        output: output.to_owned(),
        frames,
        range,
    })
}

fn build_ffmpeg_args(
    settings: &ExportSettings,
    output: &Path,
    audio_path: Option<&Path>,
    range: TimeRange,
    timeline_frame_rate: FrameRate,
) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("-y"),
        OsString::from("-v"),
        OsString::from("error"),
    ];
    if let Some(video) = settings.video {
        args.extend([
            OsString::from("-f"),
            OsString::from("rawvideo"),
            OsString::from("-pix_fmt"),
            OsString::from("rgba"),
            OsString::from("-s"),
            OsString::from(format!(
                "{}x{}",
                video.resolution.width(),
                video.resolution.height()
            )),
            OsString::from("-r"),
            OsString::from(format!(
                "{}/{}",
                video.frame_rate.numerator(),
                video.frame_rate.denominator()
            )),
            OsString::from("-i"),
            OsString::from("pipe:0"),
        ]);
    }
    if let (Some(audio), Some(path)) = (settings.audio, audio_path) {
        args.extend([
            OsString::from("-f"),
            OsString::from("f32le"),
            OsString::from("-ar"),
            OsString::from(audio.sample_rate.get().to_string()),
            OsString::from("-ac"),
            OsString::from(audio.channels.to_string()),
            OsString::from("-i"),
            path.as_os_str().to_owned(),
        ]);
    }

    match (settings.video, settings.audio) {
        (Some(_), Some(_)) => args.extend([
            OsString::from("-map"),
            OsString::from("0:v:0"),
            OsString::from("-map"),
            OsString::from("1:a:0"),
        ]),
        (Some(_), None) => args.extend([OsString::from("-map"), OsString::from("0:v:0")]),
        (None, Some(_)) => args.extend([OsString::from("-map"), OsString::from("0:a:0")]),
        (None, None) => {},
    }

    if let Some(video) = settings.video {
        args.extend([
            OsString::from("-c:v"),
            OsString::from(video_codec(video.codec)),
        ]);
        if matches!(video.codec, VideoCodec::H264 | VideoCodec::H265) {
            args.extend([OsString::from("-preset"), OsString::from("medium")]);
        }
        if let Some(crf) = video.crf {
            args.extend([OsString::from("-crf"), OsString::from(crf.to_string())]);
        } else {
            args.extend([
                OsString::from("-b:v"),
                OsString::from(format!("{}k", video.bitrate_kbps)),
            ]);
        }
        match video.codec {
            VideoCodec::ProRes => {
                args.extend([OsString::from("-pix_fmt"), OsString::from("yuv422p10le")]);
            },
            _ => {
                args.extend([OsString::from("-pix_fmt"), OsString::from("yuv420p")]);
                if video.resolution.width() % 2 != 0 || video.resolution.height() % 2 != 0 {
                    args.extend([
                        OsString::from("-vf"),
                        OsString::from("scale=trunc(iw/2)*2:trunc(ih/2)*2"),
                    ]);
                }
            },
        }
    }
    if let Some(audio) = settings.audio {
        args.extend([
            OsString::from("-c:a"),
            OsString::from(audio_codec(audio.codec)),
        ]);
        if matches!(audio.codec, AudioCodec::Aac | AudioCodec::Opus) {
            args.extend([
                OsString::from("-b:a"),
                OsString::from(format!("{}k", audio.bitrate_kbps)),
            ]);
        }
    }
    if matches!(settings.container, Container::Mp4 | Container::Mov) {
        args.extend([OsString::from("-movflags"), OsString::from("+faststart")]);
    }
    args.push(OsString::from("-t"));
    args.push(OsString::from(format!(
        "{:.6}",
        range.duration().as_seconds(timeline_frame_rate)
    )));
    args.push(OsString::from("-f"));
    args.push(OsString::from(container_muxer(settings.container)));
    args.push(output.as_os_str().to_owned());
    args
}

fn container_muxer(container: Container) -> &'static str {
    match container {
        Container::Mp4 => "mp4",
        Container::Mkv => "matroska",
        Container::Webm => "webm",
        Container::Mov => "mov",
    }
}

fn video_codec(codec: VideoCodec) -> &'static str {
    match codec {
        VideoCodec::H264 => "libx264",
        VideoCodec::H265 => "libx265",
        VideoCodec::Av1 => "libaom-av1",
        VideoCodec::Vp9 => "libvpx-vp9",
        VideoCodec::ProRes => "prores_ks",
    }
}

fn audio_codec(codec: AudioCodec) -> &'static str {
    match codec {
        AudioCodec::Aac => "aac",
        AudioCodec::Opus => "libopus",
        AudioCodec::Flac => "flac",
        AudioCodec::PcmS16Le => "pcm_s16le",
    }
}

struct TempOutput {
    path: PathBuf,
    keep: bool,
}

impl TempOutput {
    fn new(output: &Path) -> Self {
        let name = output
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("beacon-export");
        let extension = output
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("");
        let temporary = if extension.is_empty() {
            format!(".{name}.beacon-{}.tmp", Uuid::new_v4())
        } else {
            format!(".{name}.beacon-{}.{extension}", Uuid::new_v4())
        };
        Self {
            path: output.with_file_name(temporary),
            keep: false,
        }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn commit(mut self, output: &Path) -> Result<(), ExportRunError> {
        match fs::remove_file(output) {
            Ok(()) => {},
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {},
            Err(source) => {
                return Err(ExportRunError::Io {
                    path: output.to_owned(),
                    source,
                });
            },
        }
        fs::rename(&self.path, output).map_err(|source| ExportRunError::Io {
            path: output.to_owned(),
            source,
        })?;
        self.keep = true;
        Ok(())
    }
}

impl Drop for TempOutput {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

struct TempPcm {
    path: PathBuf,
}

impl TempPcm {
    fn write(samples: &[f32]) -> Result<Self, ExportRunError> {
        let path = std::env::temp_dir().join(format!("beacon-export-{}.pcm", Uuid::new_v4()));
        let mut bytes = Vec::with_capacity(samples.len() * 4);
        for sample in samples {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        if let Err(source) = fs::write(&path, bytes) {
            let _ = fs::remove_file(&path);
            return Err(ExportRunError::Io {
                path: path.clone(),
                source,
            });
        }
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempPcm {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beacon_core::{AssetId, FrameRate, Resolution, SampleRate};
    use beacon_media::{DecodedFrame, MediaAsset, MediaError, MediaKind};
    use beacon_project::ProjectSettings;
    use beacon_timeline::{Clip, TrackKind};

    struct SolidSource;

    impl FrameSource for SolidSource {
        type Error = MediaError;

        fn frame(
            &mut self,
            _asset_id: AssetId,
            _source_frame: Frame,
            output: Resolution,
            _frame_rate: FrameRate,
        ) -> Result<DecodedFrame, Self::Error> {
            let mut rgba = Vec::with_capacity(output.pixel_count() as usize * 4);
            for _ in 0..output.pixel_count() {
                rgba.extend_from_slice(&[30, 60, 120, 255]);
            }
            DecodedFrame::new(Frame::ZERO, output, rgba)
        }
    }

    struct SilentAudio;

    impl AudioSource for SilentAudio {
        type Error = MediaError;

        fn decode(
            &mut self,
            _asset_id: AssetId,
            _start_seconds: f64,
            duration_seconds: f64,
            format: AudioFormat,
        ) -> Result<beacon_audio::AudioBuffer, Self::Error> {
            let frames = (duration_seconds * f64::from(format.sample_rate().get()))
                .round()
                .max(1.0) as usize;
            Ok(beacon_audio::AudioBuffer::silent(format, frames))
        }
    }

    fn project() -> Project {
        let mut project = Project::new("Export", ProjectSettings::default()).expect("project");
        let asset = MediaAsset::new(
            AssetId::new(),
            "clip.mp4",
            "media/clip.mp4",
            MediaKind::Video,
        )
        .expect("asset")
        .with_duration(Frame::new(30))
        .with_resolution(Resolution::new(16, 16).expect("resolution"));
        let asset_id = asset.id();
        project.add_asset(asset).expect("asset");
        let track = project
            .timeline_mut()
            .add_track("Video 2", TrackKind::Video)
            .expect("track");
        let clip = Clip::new(
            asset_id,
            "clip",
            TimeRange::new(Frame::ZERO, Frame::new(3)),
            Frame::ZERO,
        )
        .expect("clip");
        project.timeline_mut().add_clip(track, clip).expect("clip");
        let audio_track = project
            .timeline_mut()
            .add_track("Audio 2", TrackKind::Audio)
            .expect("audio track");
        let audio_clip = Clip::new(
            asset_id,
            "audio",
            TimeRange::new(Frame::ZERO, Frame::new(3)),
            Frame::ZERO,
        )
        .expect("audio clip");
        project
            .timeline_mut()
            .add_clip(audio_track, audio_clip)
            .expect("audio clip");
        project
    }

    fn settings() -> ExportSettings {
        ExportSettings {
            container: Container::Mp4,
            video: Some(
                crate::VideoSettings::new(
                    VideoCodec::H264,
                    Resolution::new(16, 16).expect("resolution"),
                    FrameRate::fps_30(),
                    1_000,
                    Some(28),
                )
                .expect("video"),
            ),
            audio: None,
        }
    }

    #[test]
    fn args_include_inputs_maps_and_output() {
        let args = build_ffmpeg_args(
            &settings(),
            Path::new("out.mp4"),
            None,
            TimeRange::new(Frame::ZERO, Frame::new(3)),
            FrameRate::fps_30(),
        );
        let args = args
            .iter()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>();
        assert!(args.contains(&"rawvideo".into()));
        assert!(args.contains(&"pipe:0".into()));
        assert!(args.contains(&"libx264".into()));
        assert!(args.contains(&"out.mp4".into()));
    }

    #[test]
    fn exports_a_short_video_when_ffmpeg_is_available() {
        if Command::new(ffmpeg_binary())
            .arg("-version")
            .output()
            .is_err()
        {
            return;
        }
        let project = project();
        let output = std::env::temp_dir().join(format!("beacon-export-{}.mp4", Uuid::new_v4()));
        let mut progress = Vec::new();
        let report = export_project(
            &project,
            &settings(),
            &output,
            SolidSource,
            SilentAudio,
            &mut |value| progress.push(value),
            &AtomicBool::new(false),
        )
        .expect("export");
        assert_eq!(report.frames, 3);
        assert!(fs::metadata(&output).expect("output").len() > 0);
        assert_eq!(progress.last().copied(), Some(1.0));
        fs::remove_file(output).ok();
    }

    fn settings_with_audio() -> ExportSettings {
        let mut settings = settings();
        settings.audio = Some(
            crate::AudioSettings::new(AudioCodec::Aac, SampleRate::hz_48k(), 2, 128)
                .expect("audio"),
        );
        settings
    }

    #[test]
    fn exports_video_and_audio_when_ffmpeg_is_available() {
        if Command::new(ffmpeg_binary())
            .arg("-version")
            .output()
            .is_err()
        {
            return;
        }
        let project = project();
        let output = std::env::temp_dir().join(format!("beacon-export-{}.mp4", Uuid::new_v4()));
        let report = export_project(
            &project,
            &settings_with_audio(),
            &output,
            SolidSource,
            SilentAudio,
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .expect("export");
        assert_eq!(report.frames, 3);
        assert!(fs::metadata(&output).expect("output").len() > 0);
        if Command::new("ffprobe").arg("-version").output().is_ok() {
            let probe = Command::new("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-show_entries",
                    "stream=codec_type",
                    "-of",
                    "csv=p=0",
                ])
                .arg(&output)
                .output()
                .expect("ffprobe");
            let streams = String::from_utf8_lossy(&probe.stdout);
            assert!(streams.contains("video"));
            assert!(streams.contains("audio"));
            let duration = Command::new("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-show_entries",
                    "format=duration",
                    "-of",
                    "csv=p=0",
                ])
                .arg(&output)
                .output()
                .expect("ffprobe duration");
            let duration: f64 = String::from_utf8_lossy(&duration.stdout)
                .trim()
                .parse()
                .expect("duration");
            assert!(duration >= 0.05, "unexpected export duration: {duration}");
        }
        fs::remove_file(output).ok();
    }

    #[test]
    fn mismatched_frame_rates_are_rejected() {
        let project = project();
        let mut settings = settings();
        settings.video.as_mut().expect("video").frame_rate = FrameRate::fps_60();
        let output =
            std::env::temp_dir().join(format!("beacon-export-mismatch-{}.mp4", Uuid::new_v4()));
        let result = export_project(
            &project,
            &settings,
            &output,
            SolidSource,
            SilentAudio,
            &mut |_| {},
            &AtomicBool::new(false),
        );
        assert!(matches!(result, Err(ExportRunError::InvalidSettings(_))));
        assert!(!output.exists());
    }

    #[test]
    fn cancellation_is_reported_before_rendering() {
        let project = project();
        let output =
            std::env::temp_dir().join(format!("beacon-export-cancelled-{}.mp4", Uuid::new_v4()));
        let result = export_project(
            &project,
            &settings(),
            &output,
            SolidSource,
            SilentAudio,
            &mut |_| {},
            &AtomicBool::new(true),
        );
        assert!(matches!(result, Err(ExportRunError::Cancelled)));
        assert!(!output.exists());
    }

    #[test]
    fn empty_projects_are_rejected() {
        let project = Project::new("Empty", ProjectSettings::default()).expect("project");
        let output = std::env::temp_dir().join("beacon-empty.mp4");
        let error = export_project(
            &project,
            &settings(),
            &output,
            SolidSource,
            SilentAudio,
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .expect_err("empty project");
        assert!(matches!(error, ExportRunError::EmptyRange));
    }
}
