//! FFmpeg sidecar integration tests.
#![cfg(feature = "ffmpeg-sidecar")]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use beacon_core::{AssetId, Frame, FrameRate, Resolution};
use beacon_media::{
    AudioProperties, FfmpegSidecar, MediaBackend, MediaEvent, MediaJob, MediaKind, MediaProbe,
    MediaWorker, PreviewFrameRequest,
};

struct Fixture {
    directory: PathBuf,
    path: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn backend() -> Option<FfmpegSidecar> {
    match FfmpegSidecar::discover() {
        Ok(backend) => Some(backend),
        Err(error) => {
            eprintln!("skipping FFmpeg test: {error}");
            None
        },
    }
}

fn fixture() -> Option<Fixture> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "beacon-media-{}-{unique}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).ok()?;
    let path = directory.join("fixture.mp4");
    let ffmpeg = std::env::var_os("BEACON_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
    let status = match Command::new(ffmpeg)
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x90:rate=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000",
            "-t",
            "1",
            "-c:v",
            "mpeg4",
            "-q:v",
            "5",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&path)
        .status()
    {
        Ok(status) => status,
        Err(_) => {
            let _ = fs::remove_dir_all(&directory);
            return None;
        },
    };
    if !status.success() {
        let _ = fs::remove_dir_all(&directory);
        return None;
    }
    Some(Fixture { directory, path })
}

#[test]
fn probes_real_media_metadata() {
    let Some(backend) = backend() else {
        return;
    };
    let Some(fixture) = fixture() else {
        eprintln!("skipping FFmpeg test: fixture generation failed");
        return;
    };
    let info = backend.probe(&fixture.path).expect("probe fixture");
    assert_eq!(info.kind, MediaKind::Video);
    assert_eq!(
        info.resolution,
        Some(Resolution::new(160, 90).expect("resolution"))
    );
    assert_eq!(info.frame_rate, Some(FrameRate::fps_30()));
    let audio = info.audio.expect("audio properties");
    assert_eq!(audio.sample_rate().get(), 48_000);
    assert_eq!(audio.channels(), 2);
    assert!(info.duration_seconds.is_some_and(|seconds| seconds > 0.8));
    assert_eq!(info.video_codec.as_deref(), Some("mpeg4"));
    assert_eq!(info.audio_codec.as_deref(), Some("aac"));
}

#[test]
fn generates_thumbnail_and_waveform() {
    let Some(backend) = backend() else {
        return;
    };
    let Some(fixture) = fixture() else {
        eprintln!("skipping FFmpeg test: fixture generation failed");
        return;
    };
    let thumbnail = backend
        .thumbnail(&fixture.path, 0.25, 80)
        .expect("thumbnail");
    assert_eq!(
        thumbnail.resolution(),
        Resolution::new(80, 45).expect("thumbnail resolution")
    );
    assert_eq!(thumbnail.rgba().len(), 80 * 45 * 4);

    let waveform = backend.waveform(&fixture.path, 16).expect("waveform");
    assert_eq!(waveform.peaks().len(), 16);
    assert!(waveform.peaks().iter().any(|peak| *peak > 0.0));
    assert!(
        waveform
            .peaks()
            .iter()
            .all(|peak| (0.0..=1.0).contains(peak))
    );
}

#[test]
fn builds_an_asset_from_probed_metadata() {
    let Some(backend) = backend() else {
        return;
    };
    let Some(fixture) = fixture() else {
        eprintln!("skipping FFmpeg test: fixture generation failed");
        return;
    };
    let info = backend.probe(&fixture.path).expect("probe fixture");
    let asset = info
        .to_asset(
            AssetId::new(),
            "Fixture",
            &fixture.path,
            FrameRate::fps_30(),
        )
        .expect("asset");
    assert_eq!(asset.kind(), MediaKind::Video);
    assert!(
        asset
            .duration()
            .is_some_and(|duration| duration.get() >= 29)
    );
    assert_eq!(asset.source_frame_rate(), Some(FrameRate::fps_30()));
}

#[test]
fn rejects_corrupt_media() {
    let Some(backend) = backend() else {
        return;
    };
    let Some(fixture) = fixture() else {
        eprintln!("skipping FFmpeg test: fixture generation failed");
        return;
    };
    let corrupt = fixture.path.with_file_name("corrupt.mp4");
    fs::write(&corrupt, b"this is not a media file").expect("write corrupt fixture");
    assert!(backend.probe(&corrupt).is_err());
}

#[test]
fn worker_probes_in_the_background() {
    let Some(backend) = backend() else {
        return;
    };
    let Some(fixture) = fixture() else {
        eprintln!("skipping FFmpeg test: fixture generation failed");
        return;
    };
    let backend: Arc<dyn MediaBackend> = Arc::new(backend);
    let worker = MediaWorker::new(backend, 2, 8);
    let asset_id = AssetId::new();
    worker
        .submit(MediaJob::Probe {
            asset_id,
            path: fixture.path.clone(),
        })
        .expect("submit probe");

    let mut probed = None;
    for _ in 0..100 {
        match worker.try_recv() {
            Some(MediaEvent::Probed {
                asset_id: id,
                result,
            }) if id == asset_id => {
                probed = Some(result);
                break;
            },
            Some(_) => {},
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let result = probed.expect("worker result").expect("probe result");
    assert_eq!(result.kind, MediaKind::Video);
}

#[test]
fn worker_decodes_preview_frames() {
    let Some(backend) = backend() else {
        return;
    };
    let Some(fixture) = fixture() else {
        eprintln!("skipping FFmpeg test: fixture generation failed");
        return;
    };
    let backend: Arc<dyn MediaBackend> = Arc::new(backend);
    let worker = MediaWorker::new(backend, 1, 4);
    let request = PreviewFrameRequest {
        asset_id: AssetId::new(),
        source_frame: Frame::new(15),
        max_width: 64,
    };
    worker
        .submit(MediaJob::PreviewFrame {
            request,
            path: fixture.path.clone(),
            at_seconds: 0.5,
        })
        .expect("submit preview frame");

    let mut decoded = None;
    for _ in 0..100 {
        match worker.try_recv() {
            Some(MediaEvent::PreviewFrameReady {
                request: ready,
                result,
            }) if ready == request => {
                decoded = Some(result);
                break;
            },
            Some(_) => {},
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let thumbnail = decoded.expect("preview result").expect("preview frame");
    assert_eq!(thumbnail.resolution().width(), 64);
    assert_eq!(thumbnail.rgba().len(), 64 * 36 * 4);
}

#[test]
fn decodes_scaled_frames_and_audio_ranges() {
    let Some(backend) = backend() else {
        return;
    };
    let Some(fixture) = fixture() else {
        eprintln!("skipping FFmpeg test: fixture generation failed");
        return;
    };
    let resolution = Resolution::new(80, 45).expect("resolution");
    let frame = backend
        .decode_frame(&fixture.path, 0.25, resolution)
        .expect("frame");
    assert_eq!(frame.resolution(), resolution);
    assert_eq!(frame.rgba().len(), 80 * 45 * 4);
    assert!(
        frame
            .rgba()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[0] > 0)
    );

    let properties = AudioProperties::new(beacon_core::SampleRate::hz_48k(), 2).expect("audio");
    let audio = backend
        .decode_audio(&fixture.path, 0.0, 0.25, properties)
        .expect("audio");
    assert_eq!(audio.properties(), properties);
    assert!(audio.samples().len() >= 20_000);
}
