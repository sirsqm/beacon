//! Demo project used by the application skeleton.
//!
//! The media paths are metadata only; the demo never reads the files. It exists
//! so the UI can exercise real project, timeline, effect, and command paths on
//! first launch.

use beacon_core::{Frame, Resolution, TimeRange};
use beacon_effects::{EffectInstance, builtin_effects};
use beacon_media::{AudioProperties, MediaAsset, MediaKind};
use beacon_project::{Project, ProjectSettings};
use beacon_timeline::{Clip, TransitionKind};

/// Builds the demo project shown on first launch.
pub(crate) fn demo_project() -> Project {
    let mut project =
        Project::new("Beacon Demo", ProjectSettings::default()).expect("valid demo project");
    let video_track = project.timeline().tracks()[0].id();
    let audio_track = project.timeline().tracks()[1].id();

    let aurora = MediaAsset::new(
        beacon_core::AssetId::new(),
        "Aurora.mp4",
        "media/aurora.mp4",
        MediaKind::Video,
    )
    .expect("valid asset")
    .with_duration(Frame::new(300))
    .with_resolution(Resolution::hd_1080p());
    let city = MediaAsset::new(
        beacon_core::AssetId::new(),
        "City.mp4",
        "media/city.mp4",
        MediaKind::Video,
    )
    .expect("valid asset")
    .with_duration(Frame::new(300))
    .with_resolution(Resolution::uhd_4k());
    let music = MediaAsset::new(
        beacon_core::AssetId::new(),
        "Music.wav",
        "media/music.wav",
        MediaKind::Audio,
    )
    .expect("valid asset")
    .with_duration(Frame::new(600))
    .with_audio(AudioProperties::new(beacon_core::SampleRate::hz_48k(), 2).expect("valid audio"));

    let aurora_id = aurora.id();
    let city_id = city.id();
    let music_id = music.id();
    project.add_asset(aurora).expect("add aurora");
    project.add_asset(city).expect("add city");
    project.add_asset(music).expect("add music");

    let aurora_clip = Clip::new(
        aurora_id,
        "Aurora",
        TimeRange::new(Frame::ZERO, Frame::new(150)),
        Frame::ZERO,
    )
    .expect("valid clip");
    let city_clip = Clip::new(
        city_id,
        "City",
        TimeRange::new(Frame::new(150), Frame::new(150)),
        Frame::new(20),
    )
    .expect("valid clip");
    let music_clip = Clip::new(
        music_id,
        "Music bed",
        TimeRange::new(Frame::ZERO, Frame::new(600)),
        Frame::ZERO,
    )
    .expect("valid clip");

    let aurora_clip_id = project
        .timeline_mut()
        .add_clip(video_track, aurora_clip)
        .expect("add aurora clip");
    let city_clip_id = project
        .timeline_mut()
        .add_clip(video_track, city_clip)
        .expect("add city clip");
    let music_clip_id = project
        .timeline_mut()
        .add_clip(audio_track, music_clip)
        .expect("add music clip");
    let (_, music_second_id) = project
        .timeline_mut()
        .split_clip(audio_track, music_clip_id, Frame::new(300))
        .expect("split music clip");
    project
        .timeline_mut()
        .add_transition(
            video_track,
            aurora_clip_id,
            city_clip_id,
            Frame::new(12),
            TransitionKind::CrossDissolve,
        )
        .expect("add video transition");
    project
        .timeline_mut()
        .add_transition(
            audio_track,
            music_clip_id,
            music_second_id,
            Frame::new(12),
            TransitionKind::AudioCrossfade,
        )
        .expect("add audio transition");

    let effects = builtin_effects();
    let opacity = effects
        .iter()
        .find(|definition| definition.id.as_str() == "opacity")
        .expect("opacity effect");
    let brightness = effects
        .iter()
        .find(|definition| definition.id.as_str() == "brightness")
        .expect("brightness effect");
    project
        .timeline_mut()
        .add_effect(
            video_track,
            aurora_clip_id,
            EffectInstance::from_definition(opacity),
        )
        .expect("add opacity");
    project
        .timeline_mut()
        .add_effect(
            video_track,
            city_clip_id,
            EffectInstance::from_definition(brightness),
        )
        .expect("add brightness");

    project
}
