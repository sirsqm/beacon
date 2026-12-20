//! FFmpeg sidecar backend.
//!
//! The backend invokes `ffprobe` and `ffmpeg` as child processes. This keeps the
//! Rust crates free of C build dependencies and unsafe FFI while providing broad
//! codec coverage for import, thumbnails, and waveform analysis. Sequential
//! video frames use a long-lived child process. Lower-latency playback will
//! eventually use FFmpeg bindings behind the same traits.

use std::ffi::OsString;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Output, Stdio};

use beacon_core::{Frame, FrameRate, Resolution, SampleRate, TimeRange};
use serde::Deserialize;

use crate::{
    AudioBlock, AudioDecoder, AudioProperties, DecodedFrame, MediaBackend, MediaError, MediaInfo,
    MediaKind, MediaProbe, StreamingVideoDecoder, Thumbnail, VideoDecoder, WaveformPeaks,
};

const WAVEFORM_SAMPLE_RATE: u32 = 8_000;
const FALLBACK_FRAME_RATE: FrameRate = FrameRate::fps_30();

/// FFmpeg-backed media backend using external `ffmpeg` and `ffprobe` binaries.
#[derive(Clone, Debug)]
pub struct FfmpegSidecar {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

impl FfmpegSidecar {
    /// Creates a backend with explicit binary paths.
    #[must_use]
    pub fn new(ffmpeg: impl Into<PathBuf>, ffprobe: impl Into<PathBuf>) -> Self {
        Self {
            ffmpeg: ffmpeg.into(),
            ffprobe: ffprobe.into(),
        }
    }

    /// Discovers `ffmpeg` and `ffprobe` from environment overrides or `PATH`.
    ///
    /// # Errors
    ///
    /// Returns [`MediaError::BackendUnavailable`] when either binary cannot be
    /// executed.
    pub fn discover() -> Result<Self, MediaError> {
        Ok(Self {
            ffmpeg: resolve_binary("ffmpeg", "BEACON_FFMPEG")?,
            ffprobe: resolve_binary("ffprobe", "BEACON_FFPROBE")?,
        })
    }

    fn probe_json(&self, path: &Path) -> Result<FfprobeOutput, MediaError> {
        let output = Command::new(&self.ffprobe)
            .args([
                "-v",
                "error",
                "-print_format",
                "json",
                "-show_format",
                "-show_streams",
            ])
            .arg(path)
            .output()
            .map_err(|source| MediaError::BackendUnavailable {
                binary: "ffprobe".to_owned(),
                source,
            })?;
        ensure_success("ffprobe", &output)?;
        serde_json::from_slice(&output.stdout)
            .map_err(|error| MediaError::Probe(format!("invalid ffprobe JSON: {error}")))
    }

    fn decode_rgba(
        &self,
        path: &Path,
        seconds: f64,
        resolution: Resolution,
    ) -> Result<Vec<u8>, MediaError> {
        let args = vec![
            OsString::from("-v"),
            OsString::from("error"),
            OsString::from("-i"),
            path.as_os_str().to_owned(),
            OsString::from("-ss"),
            OsString::from(format!("{:.6}", seconds.max(0.0))),
            OsString::from("-frames:v"),
            OsString::from("1"),
            OsString::from("-an"),
            OsString::from("-sn"),
            OsString::from("-vf"),
            OsString::from(format!(
                "scale={}:{}:flags=lanczos",
                resolution.width(),
                resolution.height()
            )),
            OsString::from("-f"),
            OsString::from("rawvideo"),
            OsString::from("-pix_fmt"),
            OsString::from("rgba"),
            OsString::from("-"),
        ];
        let output = self.run_ffmpeg(&args)?;
        let expected = resolution
            .pixel_count()
            .checked_mul(4)
            .ok_or_else(|| MediaError::InvalidMedia("RGBA buffer size overflow".to_owned()))?;
        if output.stdout.len() as u64 != expected {
            return Err(MediaError::InvalidMedia(format!(
                "decoded {} RGBA bytes, expected {expected}",
                output.stdout.len()
            )));
        }
        Ok(output.stdout)
    }

    fn decode_rgba_fit(
        &self,
        path: &Path,
        seconds: f64,
        resolution: Resolution,
    ) -> Result<Vec<u8>, MediaError> {
        let args = vec![
            OsString::from("-v"),
            OsString::from("error"),
            OsString::from("-i"),
            path.as_os_str().to_owned(),
            OsString::from("-ss"),
            OsString::from(format!("{:.6}", seconds.max(0.0))),
            OsString::from("-frames:v"),
            OsString::from("1"),
            OsString::from("-an"),
            OsString::from("-sn"),
            OsString::from("-vf"),
            OsString::from(format!(
                "scale={}:{}:force_original_aspect_ratio=decrease:flags=lanczos,pad={}:{}:(ow-iw)/2:(oh-ih)/2:color=black",
                resolution.width(),
                resolution.height(),
                resolution.width(),
                resolution.height()
            )),
            OsString::from("-f"),
            OsString::from("rawvideo"),
            OsString::from("-pix_fmt"),
            OsString::from("rgba"),
            OsString::from("-"),
        ];
        let output = self.run_ffmpeg(&args)?;
        let expected = resolution
            .pixel_count()
            .checked_mul(4)
            .ok_or_else(|| MediaError::InvalidMedia("RGBA buffer size overflow".to_owned()))?;
        if output.stdout.len() as u64 != expected {
            return Err(MediaError::InvalidMedia(format!(
                "decoded {} RGBA bytes, expected {expected}",
                output.stdout.len()
            )));
        }
        Ok(output.stdout)
    }

    fn run_ffmpeg(&self, args: &[OsString]) -> Result<Output, MediaError> {
        let output = Command::new(&self.ffmpeg)
            .args(args)
            .output()
            .map_err(|source| MediaError::BackendUnavailable {
                binary: "ffmpeg".to_owned(),
                source,
            })?;
        ensure_success("ffmpeg", &output)?;
        Ok(output)
    }

    fn stream_waveform(
        &self,
        path: &Path,
        buckets: usize,
        duration_seconds: f64,
    ) -> Result<Vec<f32>, MediaError> {
        let expected_samples = (duration_seconds.max(0.0) * f64::from(WAVEFORM_SAMPLE_RATE))
            .round()
            .max(1.0) as usize;
        let mut child = Command::new(&self.ffmpeg)
            .args(waveform_args(path))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|source| MediaError::BackendUnavailable {
                binary: "ffmpeg".to_owned(),
                source,
            })?;
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            return Err(MediaError::InvalidMedia(
                "ffmpeg did not expose a waveform stream".to_owned(),
            ));
        };
        let result = stream_peaks(BufReader::new(stdout), buckets, expected_samples);
        let output = child
            .wait_with_output()
            .map_err(|source| MediaError::BackendUnavailable {
                binary: "ffmpeg".to_owned(),
                source,
            })?;
        ensure_success("ffmpeg", &output)?;
        let (peaks, samples) = result?;
        if samples == 0 {
            return Err(MediaError::InvalidMedia(
                "audio stream produced no samples".to_owned(),
            ));
        }
        Ok(peaks)
    }
}

impl MediaProbe for FfmpegSidecar {
    fn probe(&self, path: &Path) -> Result<MediaInfo, MediaError> {
        let probed = self.probe_json(path)?;
        let format = probed.format.unwrap_or_default();
        let format_name = format.format_name.as_deref().unwrap_or_default();
        let video = probed.streams.iter().find(|stream| {
            stream.codec_type.as_deref() == Some("video")
                && stream
                    .disposition
                    .as_ref()
                    .and_then(|disposition| disposition.attached_pic)
                    != Some(1)
        });
        let audio = probed
            .streams
            .iter()
            .find(|stream| stream.codec_type.as_deref() == Some("audio"));

        let kind = if let Some(video) = video {
            let image_codec = matches!(
                video.codec_name.as_deref(),
                Some("png" | "mjpeg" | "bmp" | "gif" | "webp" | "tiff")
            );
            let image_format = format_name.contains("image2")
                || format_name.contains("_pipe")
                || format_name.contains("image");
            if image_codec && image_format {
                MediaKind::Image
            } else {
                MediaKind::Video
            }
        } else if audio.is_some() {
            MediaKind::Audio
        } else {
            MediaKind::Other
        };

        let frame_rate = video.and_then(|stream| {
            stream
                .avg_frame_rate
                .as_deref()
                .and_then(parse_frame_rate)
                .or_else(|| stream.r_frame_rate.as_deref().and_then(parse_frame_rate))
        });
        let resolution = video.and_then(|stream| match (stream.width, stream.height) {
            (Some(width), Some(height)) if width > 0 && height > 0 => {
                Resolution::new(width, height).ok()
            },
            _ => None,
        });
        let audio_properties = audio.and_then(|stream| {
            let sample_rate = stream
                .sample_rate
                .as_deref()
                .and_then(|value| value.parse::<u32>().ok())
                .and_then(|value| SampleRate::new(value).ok())?;
            let channels = stream.channels?;
            AudioProperties::new(sample_rate, channels).ok()
        });
        let duration_seconds = format
            .duration
            .as_deref()
            .and_then(parse_seconds)
            .or_else(|| {
                video
                    .and_then(|stream| stream.duration.as_deref())
                    .and_then(parse_seconds)
            })
            .or_else(|| {
                audio
                    .and_then(|stream| stream.duration.as_deref())
                    .and_then(parse_seconds)
            })
            .filter(|seconds| *seconds > 0.0);
        let duration = duration_seconds
            .zip(frame_rate)
            .map(|(seconds, frame_rate)| Frame::from_seconds(seconds, frame_rate));

        Ok(MediaInfo {
            kind,
            duration,
            duration_seconds,
            frame_rate,
            resolution,
            audio: audio_properties,
            video_codec: video.and_then(|stream| stream.codec_name.clone()),
            audio_codec: audio.and_then(|stream| stream.codec_name.clone()),
        })
    }
}

impl MediaBackend for FfmpegSidecar {
    fn thumbnail(
        &self,
        path: &Path,
        at_seconds: f64,
        max_width: u32,
    ) -> Result<Thumbnail, MediaError> {
        let info = self.probe(path)?;
        let source = info.resolution.ok_or(MediaError::NoVideoStream)?;
        let width = max_width.max(1).min(source.width());
        let height = ((u64::from(source.height()) * u64::from(width))
            .div_ceil(u64::from(source.width())))
        .max(1) as u32;
        let resolution = Resolution::new(width, height)
            .map_err(|error| MediaError::InvalidMedia(error.to_string()))?;
        let seconds = info.duration_seconds.map_or_else(
            || at_seconds.max(0.0),
            |duration| at_seconds.clamp(0.0, duration),
        );
        let rgba = self.decode_rgba(path, seconds, resolution)?;
        Thumbnail::new(resolution, rgba)
    }

    fn waveform(&self, path: &Path, buckets: usize) -> Result<WaveformPeaks, MediaError> {
        let info = self.probe(path)?;
        if info.audio.is_none() {
            return Err(MediaError::NoAudioStream);
        }
        let buckets = buckets.max(1);
        if let Some(duration) = info.duration_seconds {
            let peaks = self.stream_waveform(path, buckets, duration)?;
            return WaveformPeaks::new(peaks, Some(duration));
        }

        let output = self.run_ffmpeg(&waveform_args(path))?;
        let samples = decode_f32le(&output.stdout)?;
        let peaks = peaks_from_samples(&samples, buckets)?;
        WaveformPeaks::new(peaks, info.duration_seconds)
    }

    fn decode_frame(
        &self,
        path: &Path,
        at_seconds: f64,
        resolution: Resolution,
    ) -> Result<DecodedFrame, MediaError> {
        let rgba = self.decode_rgba_fit(path, at_seconds, resolution)?;
        DecodedFrame::new(Frame::ZERO, resolution, rgba)
    }

    fn decode_audio(
        &self,
        path: &Path,
        start_seconds: f64,
        duration_seconds: f64,
        format: AudioProperties,
    ) -> Result<AudioBlock, MediaError> {
        let args = vec![
            OsString::from("-v"),
            OsString::from("error"),
            OsString::from("-i"),
            path.as_os_str().to_owned(),
            OsString::from("-ss"),
            OsString::from(format!("{:.6}", start_seconds.max(0.0))),
            OsString::from("-t"),
            OsString::from(format!("{:.6}", duration_seconds.max(0.0))),
            OsString::from("-vn"),
            OsString::from("-ac"),
            OsString::from(format.channels().to_string()),
            OsString::from("-ar"),
            OsString::from(format.sample_rate().get().to_string()),
            OsString::from("-f"),
            OsString::from("f32le"),
            OsString::from("-"),
        ];
        let output = self.run_ffmpeg(&args)?;
        let samples = decode_f32le(&output.stdout)?;
        AudioBlock::new(format, samples)
    }

    fn open_video(&self, path: &Path) -> Result<Box<dyn VideoDecoder>, MediaError> {
        let info = self.probe(path)?;
        let resolution = info.resolution.ok_or(MediaError::NoVideoStream)?;
        Ok(Box::new(SidecarVideoDecoder {
            backend: self.clone(),
            path: path.to_owned(),
            frame_rate: info.frame_rate.unwrap_or(FALLBACK_FRAME_RATE),
            resolution,
        }))
    }

    fn open_video_stream(
        &self,
        path: &Path,
        resolution: Resolution,
        frame_rate: FrameRate,
        start_frame: Frame,
    ) -> Result<Box<dyn StreamingVideoDecoder>, MediaError> {
        let info = self.probe(path)?;
        if info.kind == MediaKind::Image {
            return Err(MediaError::StreamingUnavailable);
        }
        if info.resolution.is_none() {
            return Err(MediaError::NoVideoStream);
        }
        Ok(Box::new(FfmpegVideoStream::new(
            self.clone(),
            path.to_owned(),
            resolution,
            frame_rate,
            start_frame,
        )?))
    }

    fn open_audio(&self, path: &Path) -> Result<Box<dyn AudioDecoder>, MediaError> {
        let info = self.probe(path)?;
        let properties = info.audio.ok_or(MediaError::NoAudioStream)?;
        Ok(Box::new(SidecarAudioDecoder {
            backend: self.clone(),
            path: path.to_owned(),
            properties,
        }))
    }
}

struct SidecarVideoDecoder {
    backend: FfmpegSidecar,
    path: PathBuf,
    frame_rate: FrameRate,
    resolution: Resolution,
}

impl VideoDecoder for SidecarVideoDecoder {
    fn frame_rate(&self) -> FrameRate {
        self.frame_rate
    }

    fn resolution(&self) -> Resolution {
        self.resolution
    }

    fn decode_frame(&mut self, frame: Frame) -> Result<DecodedFrame, MediaError> {
        let seconds = frame.as_seconds(self.frame_rate);
        let rgba = self
            .backend
            .decode_rgba(&self.path, seconds, self.resolution)?;
        DecodedFrame::new(frame, self.resolution, rgba)
    }
}

struct FfmpegVideoStream {
    backend: FfmpegSidecar,
    path: PathBuf,
    resolution: Resolution,
    frame_rate: FrameRate,
    next_frame: Frame,
    process: Option<FfmpegProcess>,
}

impl FfmpegVideoStream {
    fn new(
        backend: FfmpegSidecar,
        path: PathBuf,
        resolution: Resolution,
        frame_rate: FrameRate,
        start_frame: Frame,
    ) -> Result<Self, MediaError> {
        let mut stream = Self {
            backend,
            path,
            resolution,
            frame_rate,
            next_frame: start_frame,
            process: None,
        };
        stream.start(start_frame)?;
        Ok(stream)
    }

    fn start(&mut self, frame: Frame) -> Result<(), MediaError> {
        self.process = None;
        self.next_frame = frame;
        self.process = Some(FfmpegProcess::spawn(
            &self.backend.ffmpeg,
            &self.path,
            self.resolution,
            self.frame_rate,
            frame,
        )?);
        Ok(())
    }
}

impl StreamingVideoDecoder for FfmpegVideoStream {
    fn next_frame(&self) -> Frame {
        self.next_frame
    }

    fn decode_next(&mut self) -> Result<DecodedFrame, MediaError> {
        let Some(process) = &mut self.process else {
            return Err(MediaError::InvalidMedia(
                "video stream is not open".to_owned(),
            ));
        };
        let frame_size = self
            .resolution
            .pixel_count()
            .checked_mul(4)
            .and_then(|bytes| usize::try_from(bytes).ok())
            .ok_or_else(|| MediaError::InvalidMedia("RGBA buffer size overflow".to_owned()))?;
        let mut rgba = vec![0; frame_size];
        process.stdout.read_exact(&mut rgba).map_err(|error| {
            MediaError::InvalidMedia(format!(
                "streaming decode failed at frame {}: {error}",
                self.next_frame
            ))
        })?;
        let frame = self.next_frame;
        self.next_frame = self.next_frame.saturating_add(Frame::new(1));
        DecodedFrame::new(frame, self.resolution, rgba)
    }

    fn seek(&mut self, frame: Frame) -> Result<(), MediaError> {
        if self.process.is_some() && self.next_frame == frame {
            return Ok(());
        }
        self.start(frame)
    }
}

struct FfmpegProcess {
    child: Child,
    stdout: BufReader<ChildStdout>,
}

impl FfmpegProcess {
    fn spawn(
        ffmpeg: &Path,
        path: &Path,
        resolution: Resolution,
        frame_rate: FrameRate,
        start_frame: Frame,
    ) -> Result<Self, MediaError> {
        let seconds = start_frame.as_seconds(frame_rate);
        let filter = format!(
            "scale={w}:{h}:force_original_aspect_ratio=decrease:flags=lanczos,\
             pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black,\
             fps={}/{}",
            frame_rate.numerator(),
            frame_rate.denominator(),
            w = resolution.width(),
            h = resolution.height()
        );
        let mut child = Command::new(ffmpeg)
            .arg("-nostdin")
            .arg("-v")
            .arg("error")
            .arg("-ss")
            .arg(format!("{seconds:.6}"))
            .arg("-i")
            .arg(path)
            .arg("-an")
            .arg("-sn")
            .arg("-vf")
            .arg(filter)
            .arg("-f")
            .arg("rawvideo")
            .arg("-pix_fmt")
            .arg("rgba")
            .arg("-")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|source| MediaError::BackendUnavailable {
                binary: "ffmpeg".to_owned(),
                source,
            })?;
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(MediaError::InvalidMedia(
                "ffmpeg did not expose a video stream".to_owned(),
            ));
        };
        Ok(Self {
            child,
            stdout: BufReader::new(stdout),
        })
    }
}

impl Drop for FfmpegProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct SidecarAudioDecoder {
    backend: FfmpegSidecar,
    path: PathBuf,
    properties: AudioProperties,
}

impl AudioDecoder for SidecarAudioDecoder {
    fn properties(&self) -> AudioProperties {
        self.properties
    }

    fn decode_range(
        &mut self,
        range: TimeRange,
        timeline_frame_rate: FrameRate,
    ) -> Result<AudioBlock, MediaError> {
        let start = range.start().as_seconds(timeline_frame_rate);
        let duration = range.duration().as_seconds(timeline_frame_rate);
        let args = vec![
            OsString::from("-v"),
            OsString::from("error"),
            OsString::from("-i"),
            self.path.as_os_str().to_owned(),
            OsString::from("-ss"),
            OsString::from(format!("{start:.6}")),
            OsString::from("-t"),
            OsString::from(format!("{duration:.6}")),
            OsString::from("-vn"),
            OsString::from("-ac"),
            OsString::from(self.properties.channels().to_string()),
            OsString::from("-ar"),
            OsString::from(self.properties.sample_rate().get().to_string()),
            OsString::from("-f"),
            OsString::from("f32le"),
            OsString::from("-"),
        ];
        let output = self.backend.run_ffmpeg(&args)?;
        let samples = decode_f32le(&output.stdout)?;
        AudioBlock::new(self.properties, samples)
    }
}

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    format: Option<FfprobeFormat>,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    duration: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u16>,
    disposition: Option<FfprobeDisposition>,
}

#[derive(Debug, Deserialize)]
struct FfprobeDisposition {
    attached_pic: Option<u8>,
}

#[derive(Debug, Default, Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
    format_name: Option<String>,
}

fn resolve_binary(binary: &str, env_var: &str) -> Result<PathBuf, MediaError> {
    let candidate = std::env::var_os(env_var)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(binary));
    let output = Command::new(&candidate)
        .arg("-version")
        .output()
        .map_err(|source| MediaError::BackendUnavailable {
            binary: binary.to_owned(),
            source,
        })?;
    if !output.status.success() {
        return Err(MediaError::BackendUnavailable {
            binary: binary.to_owned(),
            source: std::io::Error::other(format!(
                "`{binary} -version` exited with {}",
                output.status
            )),
        });
    }
    Ok(candidate)
}

fn ensure_success(program: &str, output: &Output) -> Result<(), MediaError> {
    if output.status.success() {
        return Ok(());
    }
    Err(MediaError::ToolFailed {
        program: program.to_owned(),
        status: output.status.code(),
        stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
    })
}

fn parse_frame_rate(value: &str) -> Option<FrameRate> {
    let (numerator, denominator) = value.split_once('/')?;
    let numerator = numerator.parse::<u32>().ok()?;
    let denominator = denominator.parse::<u32>().ok()?;
    FrameRate::new(numerator, denominator).ok()
}

fn parse_seconds(value: &str) -> Option<f64> {
    value
        .parse::<f64>()
        .ok()
        .filter(|seconds| seconds.is_finite())
}

fn waveform_args(path: &Path) -> Vec<OsString> {
    vec![
        OsString::from("-v"),
        OsString::from("error"),
        OsString::from("-i"),
        path.as_os_str().to_owned(),
        OsString::from("-vn"),
        OsString::from("-ac"),
        OsString::from("1"),
        OsString::from("-ar"),
        OsString::from(WAVEFORM_SAMPLE_RATE.to_string()),
        OsString::from("-f"),
        OsString::from("f32le"),
        OsString::from("-"),
    ]
}

fn decode_f32le(bytes: &[u8]) -> Result<Vec<f32>, MediaError> {
    if !bytes.len().is_multiple_of(4) {
        return Err(MediaError::InvalidMedia(format!(
            "audio byte length {} is not a multiple of 4",
            bytes.len()
        )));
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect())
}

fn stream_peaks<R: Read>(
    mut reader: R,
    buckets: usize,
    expected_samples: usize,
) -> Result<(Vec<f32>, usize), MediaError> {
    let buckets = buckets.max(1);
    let per_bucket = expected_samples.div_ceil(buckets).max(1);
    let mut peaks = vec![0.0_f32; buckets];
    let mut maximum = 0.0_f32;
    let mut index = 0_usize;
    let mut carry = [0_u8; 4];
    let mut carry_len = 0_usize;
    let mut buffer = [0_u8; 64 * 1024];

    loop {
        let read = reader.read(&mut buffer).map_err(|error| {
            MediaError::InvalidMedia(format!("failed to read ffmpeg audio output: {error}"))
        })?;
        if read == 0 {
            break;
        }
        let mut offset = 0;
        if carry_len > 0 {
            let take = (4 - carry_len).min(read);
            carry[carry_len..carry_len + take].copy_from_slice(&buffer[..take]);
            carry_len += take;
            offset = take;
            if carry_len == 4 {
                let magnitude = f32::from_le_bytes(carry).abs();
                let bucket = (index / per_bucket).min(buckets - 1);
                peaks[bucket] = peaks[bucket].max(magnitude);
                maximum = maximum.max(magnitude);
                index += 1;
                carry_len = 0;
            }
        }

        let remaining = &buffer[offset..read];
        let complete_len = remaining.len() - remaining.len() % 4;
        for chunk in remaining[..complete_len].as_chunks::<4>().0 {
            let magnitude = f32::from_le_bytes(*chunk).abs();
            let bucket = (index / per_bucket).min(buckets - 1);
            peaks[bucket] = peaks[bucket].max(magnitude);
            maximum = maximum.max(magnitude);
            index += 1;
        }
        let leftover = &remaining[complete_len..];
        if !leftover.is_empty() {
            carry[..leftover.len()].copy_from_slice(leftover);
            carry_len = leftover.len();
        }
    }

    if carry_len != 0 {
        return Err(MediaError::InvalidMedia(
            "ffmpeg audio output ended mid-sample".to_owned(),
        ));
    }
    let scale = if maximum > f32::EPSILON {
        1.0 / maximum
    } else {
        0.0
    };
    for peak in &mut peaks {
        *peak = (*peak * scale).clamp(0.0, 1.0);
    }
    Ok((peaks, index))
}

fn peaks_from_samples(samples: &[f32], buckets: usize) -> Result<Vec<f32>, MediaError> {
    if samples.is_empty() {
        return Err(MediaError::InvalidMedia(
            "audio stream produced no samples".to_owned(),
        ));
    }
    let mut peaks = vec![0.0_f32; buckets];
    let per_bucket = samples.len().div_ceil(buckets).max(1);
    let mut maximum = 0.0_f32;
    for (index, chunk) in samples.chunks(per_bucket).enumerate().take(buckets) {
        let peak = chunk
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        peaks[index] = peak;
        maximum = maximum.max(peak);
    }
    if maximum > 0.0 {
        for peak in &mut peaks {
            *peak = (*peak / maximum).clamp(0.0, 1.0);
        }
    }
    Ok(peaks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ffprobe_frame_rates() {
        assert_eq!(parse_frame_rate("30/1"), Some(FrameRate::fps_30()));
        assert_eq!(parse_frame_rate("30000/1001"), Some(FrameRate::fps_29_97()));
        assert_eq!(parse_frame_rate("0/0"), None);
        assert_eq!(parse_frame_rate("not-a-rate"), None);
    }

    #[test]
    fn computes_normalized_peaks() {
        let peaks = peaks_from_samples(&[0.0, 0.5, -1.0, 0.25], 2).expect("peaks");
        assert_eq!(peaks, vec![0.5, 1.0]);
    }

    #[test]
    fn streamed_peaks_handle_split_samples() {
        struct Chunked<'a> {
            data: &'a [u8],
            chunk: usize,
        }

        impl Read for Chunked<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                let length = buffer.len().min(self.data.len()).min(self.chunk);
                buffer[..length].copy_from_slice(&self.data[..length]);
                self.data = &self.data[length..];
                Ok(length)
            }
        }

        let bytes = [0.0_f32, 0.5, -1.0, 0.25]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>();
        let (peaks, samples) = stream_peaks(
            Chunked {
                data: &bytes,
                chunk: 3,
            },
            2,
            4,
        )
        .expect("streamed peaks");
        assert_eq!(samples, 4);
        assert_eq!(peaks, vec![0.5, 1.0]);
    }
}
