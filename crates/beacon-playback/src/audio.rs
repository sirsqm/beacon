//! Audio device playback.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use beacon_audio::{AudioFormat, MediaAudioSource, mix_timeline, sample_position};
use beacon_core::{AssetId, Frame};
use beacon_media::MediaBackend;
use beacon_project::Project;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use thiserror::Error;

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

/// A live audio output stream fed by a pre-mixed timeline range.
pub struct AudioOutput {
    stream: cpal::Stream,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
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
        let format = AudioFormat::new(settings.sample_rate(), 2)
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
        let start_index = sample_position(
            playback_start,
            settings.frame_rate(),
            settings.sample_rate(),
        )
        .saturating_sub(sample_position(
            range_start,
            settings.frame_rate(),
            settings.sample_rate(),
        )) as usize
            * channels;
        let start_index = start_index.min(samples.len());

        let (producer, consumer) = rtrb::RingBuffer::<f32>::new(
            (format.sample_rate().get() as usize * 2 * channels).max(4096),
        );
        let stop = Arc::new(AtomicBool::new(false));
        let stream = match sample_format {
            SampleFormat::I8 => build_stream::<i8>(&device, config, consumer, Arc::clone(&stop)),
            SampleFormat::I16 => build_stream::<i16>(&device, config, consumer, Arc::clone(&stop)),
            SampleFormat::I32 => build_stream::<i32>(&device, config, consumer, Arc::clone(&stop)),
            SampleFormat::I64 => build_stream::<i64>(&device, config, consumer, Arc::clone(&stop)),
            SampleFormat::U8 => build_stream::<u8>(&device, config, consumer, Arc::clone(&stop)),
            SampleFormat::U16 => build_stream::<u16>(&device, config, consumer, Arc::clone(&stop)),
            SampleFormat::U32 => build_stream::<u32>(&device, config, consumer, Arc::clone(&stop)),
            SampleFormat::U64 => build_stream::<u64>(&device, config, consumer, Arc::clone(&stop)),
            SampleFormat::F32 => build_stream::<f32>(&device, config, consumer, Arc::clone(&stop)),
            SampleFormat::F64 => build_stream::<f64>(&device, config, consumer, Arc::clone(&stop)),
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
        })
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
) -> Result<cpal::Stream, AudioOutputError>
where
    T: SizedSample + FromSample<f32>,
{
    device
        .build_output_stream(
            config,
            move |output: &mut [T], _| {
                if stop.load(Ordering::Relaxed) {
                    output.fill(T::from_sample(0.0));
                    return;
                }
                for sample in output {
                    let value = consumer.pop().unwrap_or(0.0);
                    *sample = T::from_sample(value);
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
        thread::sleep(std::time::Duration::from_millis(5));
    }
}
