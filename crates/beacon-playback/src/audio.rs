//! Audio device playback.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use beacon_audio::{AudioFormat, MediaAudioSource, mix_timeline, sample_position};
use beacon_core::{AssetId, Frame, FrameRate, SampleRate};
use beacon_media::MediaBackend;
use beacon_project::Project;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use thiserror::Error;

use crate::PlaybackPosition;

/// Errors produced by the audio output backend.
#[derive(Debug, Error)]
pub enum AudioOutputError {
    /// No output device is available.
    #[error("no audio output device is available")]
    NoDevice,
    /// The device does not expose a usable output configuration.
    #[error("audio output configuration is unavailable: {0}")]
    Config(String),
    /// The device only supports a sample format this build cannot feed.
    #[error("unsupported audio sample format: {0:?}")]
    UnsupportedFormat(SampleFormat),
    /// Audio mixing failed.
    #[error("audio mixdown failed: {0}")]
    Mix(String),
    /// The audio stream could not be created.
    #[error("audio stream failed: {0}")]
    Stream(String),
}

/// Peak and RMS levels for the most recent audio callback block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AudioLevels {
    /// Absolute peak sample level in the range 0.0..=1.0.
    pub peak: f32,
    /// Root-mean-square level in the range 0.0..=1.0.
    pub rms: f32,
}

/// A live audio output stream fed by a pre-mixed timeline range.
pub struct AudioOutput {
    stream: cpal::Stream,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    clock: AudioClock,
}

#[derive(Clone, Debug)]
struct AudioClock {
    started_at: Instant,
    sample_rate: SampleRate,
    frame_rate: FrameRate,
    range_start: Frame,
    start_sample: u64,
    range_samples: u64,
    looping: bool,
    state: Arc<AudioClockState>,
}

#[derive(Debug, Default)]
struct AudioClockState {
    consumed_before: AtomicU64,
    consumed_after: AtomicU64,
    latency_nanos: AtomicU64,
    callback_elapsed_nanos: AtomicU64,
    peak_bits: AtomicU32,
    rms_bits: AtomicU32,
}

impl AudioClock {
    fn new(
        started_at: Instant,
        sample_rate: SampleRate,
        frame_rate: FrameRate,
        range_start: Frame,
        start_sample: u64,
        range_samples: u64,
        looping: bool,
    ) -> Self {
        Self {
            started_at,
            sample_rate,
            frame_rate,
            range_start,
            start_sample: start_sample.min(range_samples),
            range_samples,
            looping,
            state: Arc::new(AudioClockState::default()),
        }
    }

    fn record_callback(&self, now: Instant, latency: Duration, frames: usize) {
        let before = self.state.consumed_after.load(Ordering::Relaxed);
        let after = before.saturating_add(frames as u64);
        self.state.consumed_before.store(before, Ordering::Relaxed);
        self.state.consumed_after.store(after, Ordering::Relaxed);
        self.state
            .latency_nanos
            .store(duration_nanos(latency), Ordering::Relaxed);
        let elapsed = duration_nanos(now.saturating_duration_since(self.started_at));
        self.state
            .callback_elapsed_nanos
            .store(elapsed, Ordering::Relaxed);
    }

    fn record_levels(&self, peak: f32, rms: f32) {
        self.state
            .peak_bits
            .store(peak.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        self.state
            .rms_bits
            .store(rms.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    fn levels(&self) -> AudioLevels {
        AudioLevels {
            peak: f32::from_bits(self.state.peak_bits.load(Ordering::Relaxed)),
            rms: f32::from_bits(self.state.rms_bits.load(Ordering::Relaxed)),
        }
    }

    fn position(&self, now: Instant) -> PlaybackPosition {
        let elapsed = duration_nanos(now.saturating_duration_since(self.started_at));
        let callback_elapsed = self.state.callback_elapsed_nanos.load(Ordering::Relaxed);
        let since_callback = elapsed.saturating_sub(callback_elapsed);
        let consumed_before = self.state.consumed_before.load(Ordering::Relaxed);
        let consumed_after = self.state.consumed_after.load(Ordering::Relaxed);
        let latency = self.state.latency_nanos.load(Ordering::Relaxed);
        let played = consumed_before
            .saturating_add(nanos_to_frames(since_callback, self.sample_rate))
            .saturating_sub(nanos_to_frames(latency, self.sample_rate))
            .min(consumed_after);
        let offset = self.start_sample.saturating_add(played);
        let (offset, playing) = if self.looping && self.range_samples > 0 {
            (offset % self.range_samples, true)
        } else if offset >= self.range_samples {
            (self.range_samples, false)
        } else {
            (offset, true)
        };
        let seconds = offset as f64 / f64::from(self.sample_rate.get());
        let frame = self
            .range_start
            .saturating_add(Frame::new((seconds * self.frame_rate.fps()).floor() as u64));
        PlaybackPosition { frame, playing }
    }
}

fn duration_nanos(duration: Duration) -> u64 {
    duration
        .as_nanos()
        .min(u128::from(u64::MAX))
        .try_into()
        .unwrap_or(u64::MAX)
}

fn nanos_to_frames(nanos: u64, sample_rate: SampleRate) -> u64 {
    (u128::from(nanos) * u128::from(sample_rate.get()) / 1_000_000_000)
        .try_into()
        .unwrap_or(u64::MAX)
}

impl AudioOutput {
    /// Mixes the work range and prepares playback at `playback_start`.
    ///
    /// Audio is mixed once before the stream starts. This keeps the real-time
    /// callback allocation-free and is suitable for preview-sized ranges. The
    /// full work range is mixed so looping and starting mid-range stay aligned
    /// with the playback clock. The stream remains paused until [`Self::play`].
    pub fn start(
        project: &Project,
        backend: Arc<dyn MediaBackend>,
        paths: HashMap<AssetId, PathBuf>,
        range_start: Frame,
        range_end: Frame,
        playback_start: Frame,
        looping: bool,
    ) -> Result<Self, AudioOutputError> {
        if range_end <= range_start {
            return Err(AudioOutputError::Config(
                "audio playback range is empty".to_owned(),
            ));
        }
        let settings = project.settings();
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or(AudioOutputError::NoDevice)?;
        let supported = device
            .default_output_config()
            .map_err(|error| AudioOutputError::Config(error.to_string()))?;
        let sample_format = supported.sample_format();
        let sample_rate = SampleRate::new(supported.sample_rate())
            .map_err(|error| AudioOutputError::Config(error.to_string()))?;
        let format = AudioFormat::new(sample_rate, supported.channels())
            .map_err(|error| AudioOutputError::Config(error.to_string()))?;
        let config = cpal::StreamConfig {
            channels: format.channels(),
            sample_rate: format.sample_rate().get(),
            buffer_size: cpal::BufferSize::Default,
        };
        let mut source = MediaAudioSource::new(backend, paths);
        let frame_count = range_end.get().saturating_sub(range_start.get());
        let mixed = mix_timeline(project, format, range_start, frame_count, &mut source)
            .map_err(|error| AudioOutputError::Mix(error.to_string()))?;
        let samples = mixed.samples().to_vec();
        let channels = usize::from(format.channels());
        let range_samples = mixed.frame_count() as u64;
        let start_sample =
            sample_position(playback_start, settings.frame_rate(), format.sample_rate())
                .saturating_sub(sample_position(
                    range_start,
                    settings.frame_rate(),
                    format.sample_rate(),
                ))
                .min(range_samples);
        let start_index = (start_sample as usize)
            .saturating_mul(channels)
            .min(samples.len());
        let clock = AudioClock::new(
            Instant::now(),
            format.sample_rate(),
            settings.frame_rate(),
            range_start,
            start_sample,
            range_samples,
            looping,
        );

        let (producer, consumer) = rtrb::RingBuffer::<f32>::new(
            (format.sample_rate().get() as usize * 2 * channels).max(4096),
        );
        let stop = Arc::new(AtomicBool::new(false));
        let stream = match sample_format {
            SampleFormat::I8 => build_stream::<i8>(
                &device,
                config,
                consumer,
                Arc::clone(&stop),
                clock.clone(),
                channels,
            ),
            SampleFormat::I16 => build_stream::<i16>(
                &device,
                config,
                consumer,
                Arc::clone(&stop),
                clock.clone(),
                channels,
            ),
            SampleFormat::I32 => build_stream::<i32>(
                &device,
                config,
                consumer,
                Arc::clone(&stop),
                clock.clone(),
                channels,
            ),
            SampleFormat::I64 => build_stream::<i64>(
                &device,
                config,
                consumer,
                Arc::clone(&stop),
                clock.clone(),
                channels,
            ),
            SampleFormat::U8 => build_stream::<u8>(
                &device,
                config,
                consumer,
                Arc::clone(&stop),
                clock.clone(),
                channels,
            ),
            SampleFormat::U16 => build_stream::<u16>(
                &device,
                config,
                consumer,
                Arc::clone(&stop),
                clock.clone(),
                channels,
            ),
            SampleFormat::U32 => build_stream::<u32>(
                &device,
                config,
                consumer,
                Arc::clone(&stop),
                clock.clone(),
                channels,
            ),
            SampleFormat::U64 => build_stream::<u64>(
                &device,
                config,
                consumer,
                Arc::clone(&stop),
                clock.clone(),
                channels,
            ),
            SampleFormat::F32 => build_stream::<f32>(
                &device,
                config,
                consumer,
                Arc::clone(&stop),
                clock.clone(),
                channels,
            ),
            SampleFormat::F64 => build_stream::<f64>(
                &device,
                config,
                consumer,
                Arc::clone(&stop),
                clock.clone(),
                channels,
            ),
            other => Err(AudioOutputError::UnsupportedFormat(other)),
        }?;

        let feed_stop = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("beacon-audio-feed".to_owned())
            .spawn(move || feed(producer, samples, start_index, looping, feed_stop))
            .map_err(|error| AudioOutputError::Stream(error.to_string()))?;

        Ok(Self {
            stream,
            stop,
            handle: Some(handle),
            clock,
        })
    }

    /// Returns the latency-compensated timeline position derived from the
    /// device callback stream.
    #[must_use]
    pub fn position(&self, now: Instant) -> PlaybackPosition {
        self.clock.position(now)
    }

    /// Returns the peak and RMS levels of the latest callback block.
    #[must_use]
    pub fn levels(&self) -> AudioLevels {
        self.clock.levels()
    }

    /// Starts the paused device stream.
    pub fn play(&self) -> Result<(), AudioOutputError> {
        self.stream
            .play()
            .map_err(|error| AudioOutputError::Stream(error.to_string()))
    }

    /// Stops playback and releases the device stream.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.stream.pause().ok();
        if let Some(handle) = self.handle.take() {
            handle.join().ok();
        }
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        self.stop();
    }
}

fn build_stream<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut consumer: rtrb::Consumer<f32>,
    stop: Arc<AtomicBool>,
    clock: AudioClock,
    channels: usize,
) -> Result<cpal::Stream, AudioOutputError>
where
    T: SizedSample + FromSample<f32>,
{
    device
        .build_output_stream(
            config,
            move |output: &mut [T], info: &cpal::OutputCallbackInfo| {
                if stop.load(Ordering::Relaxed) {
                    output.fill(T::from_sample(0.0));
                    return;
                }
                let timestamp = info.timestamp();
                let latency = timestamp
                    .playback
                    .saturating_duration_since(timestamp.callback);
                clock.record_callback(Instant::now(), latency, output.len() / channels);
                let mut peak = 0.0_f32;
                let mut sum_squares = 0.0_f32;
                let mut count = 0_usize;
                for sample in output {
                    let value = consumer.pop().unwrap_or(0.0);
                    peak = peak.max(value.abs());
                    sum_squares += value * value;
                    count += 1;
                    *sample = T::from_sample(value);
                }
                if count > 0 {
                    clock.record_levels(peak, (sum_squares / count as f32).sqrt());
                }
            },
            |error| eprintln!("beacon audio stream error: {error}"),
            None,
        )
        .map_err(|error| AudioOutputError::Stream(error.to_string()))
}

fn feed(
    mut producer: rtrb::Producer<f32>,
    samples: Vec<f32>,
    start_index: usize,
    looping: bool,
    stop: Arc<AtomicBool>,
) {
    if samples.is_empty() {
        return;
    }
    let mut index = start_index.min(samples.len());
    while !stop.load(Ordering::Relaxed) {
        while producer.slots() > 0 {
            if index >= samples.len() {
                if looping {
                    index = 0;
                } else {
                    return;
                }
            }
            let sample = samples[index];
            if producer.push(sample).is_err() {
                return;
            }
            index += 1;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(looping: bool, start_sample: u64) -> AudioClock {
        AudioClock::new(
            Instant::now(),
            SampleRate::hz_48k(),
            FrameRate::fps_30(),
            Frame::new(100),
            start_sample,
            4_800,
            looping,
        )
    }

    #[test]
    fn audio_clock_compensates_latency_and_stops_at_the_range_end() {
        let start = Instant::now();
        let clock = AudioClock::new(
            start,
            SampleRate::hz_48k(),
            FrameRate::fps_30(),
            Frame::new(100),
            0,
            4_800,
            false,
        );
        clock.record_callback(start, Duration::from_millis(20), 4_800);
        assert_eq!(clock.position(start).frame, Frame::new(100));
        let at_100ms = clock.position(start + Duration::from_millis(100));
        assert_eq!(at_100ms.frame, Frame::new(102));
        assert!(at_100ms.playing);
        let at_120ms = clock.position(start + Duration::from_millis(120));
        assert_eq!(at_120ms.frame, Frame::new(103));
        assert!(!at_120ms.playing);
    }

    #[test]
    fn audio_clock_starts_mid_range_and_loops() {
        let start = Instant::now();
        let clock = AudioClock::new(
            start,
            SampleRate::hz_48k(),
            FrameRate::fps_30(),
            Frame::new(100),
            2_400,
            4_800,
            true,
        );
        clock.record_callback(start, Duration::ZERO, 4_800);
        assert_eq!(clock.position(start).frame, Frame::new(101));
        let looped = clock.position(start + Duration::from_millis(50));
        assert_eq!(looped.frame, Frame::new(100));
        assert!(looped.playing);
    }

    #[test]
    fn audio_clock_records_meter_levels() {
        let clock = clock(false, 0);
        clock.record_levels(0.75, 0.5);
        assert_eq!(
            clock.levels(),
            AudioLevels {
                peak: 0.75,
                rms: 0.5
            }
        );
    }

    #[test]
    fn audio_clock_uses_the_last_callback_as_its_anchor() {
        let start = Instant::now();
        let clock = clock(false, 0);
        clock.record_callback(start, Duration::ZERO, 480);
        clock.record_callback(start + Duration::from_millis(10), Duration::ZERO, 480);
        assert_eq!(
            clock.position(start + Duration::from_millis(20)).frame,
            Frame::new(100)
        );
    }
}
