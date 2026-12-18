//! End-to-end export through real FFmpeg decode and the CPU compositor.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use beacon_audio::MediaAudioSource;
use beacon_core::{AssetId, Frame, FrameRate, Resolution, SampleRate, TimeRange};
use beacon_export::{ExportPreset, export_project};
use beacon_media::{FfmpegSidecar, MediaBackend, MediaProbe};
use beacon_project::{Project, ProjectSettings};
use beacon_render::MediaFrameSource;
use beacon_timeline::{Clip, TrackKind};

struct Fixture {
    directory: PathBuf,
    path: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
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
        "beacon-export-real-{}-{unique}-{sequence}",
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

fn project_with_fixture(
    backend: &FfmpegSidecar,
    path: &Path,
) -> (Project, HashMap<AssetId, PathBuf>) {
    let settings = ProjectSettings::new(
        FrameRate::fps_30(),
        Resolution::new(160, 90).expect("resolution"),
        SampleRate::hz_48k(),
    );
    let info = backend.probe(path).expect("probe fixture");
    let asset = info
        .to_asset(AssetId::new(), "Fixture", path, settings.frame_rate())
        .expect("asset");
    let asset_id = asset.id();
    let mut project = Project::new("Export", settings).expect("project");
    project.add_asset(asset).expect("asset");

    let video_track = project
        .timeline_mut()
        .add_track("Video 1", TrackKind::Video)
        .expect("video track");
    let video_clip = Clip::new(
        asset_id,
        "video",
        TimeRange::new(Frame::ZERO, Frame::new(30)),
        Frame::ZERO,
    )
    .expect("video clip");
    project
        .timeline_mut()
        .add_clip(video_track, video_clip)
        .expect("video clip");

    let audio_track = project
        .timeline_mut()
        .add_track("Audio 1", TrackKind::Audio)
        .expect("audio track");
    let audio_clip = Clip::new(
        asset_id,
        "audio",
        TimeRange::new(Frame::ZERO, Frame::new(30)),
        Frame::ZERO,
    )
    .expect("audio clip");
    project
        .timeline_mut()
        .add_clip(audio_track, audio_clip)
        .expect("audio clip");

    let mut paths = HashMap::new();
    paths.insert(asset_id, path.to_path_buf());
    (project, paths)
}

#[test]
fn exports_real_media_with_video_and_audio() {
    let Some(fixture) = fixture() else {
        eprintln!("skipping real export test: fixture generation failed");
        return;
    };
    let Ok(backend) = FfmpegSidecar::discover() else {
        eprintln!("skipping real export test: ffmpeg is unavailable");
        return;
    };
    let (project, paths) = project_with_fixture(&backend, &fixture.path);
    let preset = ExportPreset::h264_source(&project).expect("preset");
    let output = fixture.directory.join("export.mp4");
    let backend: Arc<dyn MediaBackend> = Arc::new(backend);

    let report = export_project(
        &project,
        &preset.settings,
        &output,
        MediaFrameSource::new(Arc::clone(&backend), paths.clone()),
        MediaAudioSource::new(backend, paths),
        &mut |_| {},
        &AtomicBool::new(false),
    )
    .expect("export");

    assert_eq!(report.frames, 30);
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
    }
}
