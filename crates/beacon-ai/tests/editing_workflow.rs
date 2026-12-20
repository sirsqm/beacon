//! End-to-end editing flow across the command, project, render, and AI layers.

use beacon_ai::project_snapshot;
use beacon_command::{Command, Editor, EntityRef};
use beacon_core::{AssetId, Frame};
use beacon_media::{MediaAsset, MediaKind};
use beacon_project::{Project, ProjectSettings};
use beacon_render::plan_frame;
use beacon_timeline::TransitionKind;

#[test]
fn edit_plan_snapshot_and_reload() {
    let mut project = Project::new("Integration", ProjectSettings::default()).expect("project");
    let asset = MediaAsset::new(
        AssetId::new(),
        "shot.mp4",
        "media/shot.mp4",
        MediaKind::Video,
    )
    .expect("asset")
    .with_duration(Frame::new(300));
    let asset_id = asset.id();
    project.add_asset(asset).expect("add asset");
    let track_id = project.timeline().tracks()[0].id();

    let mut editor = Editor::new(project);
    let result = editor
        .execute(&Command::AddClip {
            track_id,
            asset_id,
            name: "Opening".to_owned(),
            start: Frame::ZERO,
            duration: Frame::new(120),
            source_start: Frame::ZERO,
        })
        .expect("add clip");
    let EntityRef::Clip(clip_id) = result.created[0] else {
        panic!("expected a created clip");
    };

    let plan = plan_frame(editor.project(), Frame::new(30));
    assert_eq!(plan.video_layers.len(), 1);
    assert_eq!(plan.video_layers[0].source_frame, Frame::new(30));

    editor
        .execute(&Command::SplitClip {
            track_id,
            clip_id,
            at: Frame::new(60),
        })
        .expect("split");
    let clip_ids = editor
        .project()
        .timeline()
        .track(track_id)
        .expect("track")
        .clips()
        .iter()
        .map(beacon_timeline::Clip::id)
        .collect::<Vec<_>>();
    assert_eq!(clip_ids.len(), 2);
    let transition = editor
        .execute(&Command::AddTransition {
            track_id,
            left_clip_id: clip_ids[0],
            right_clip_id: clip_ids[1],
            duration: Frame::new(10),
            kind: TransitionKind::CrossDissolve,
        })
        .expect("add transition");
    let EntityRef::Transition(transition_id) = transition.created[0] else {
        panic!("expected a created transition");
    };
    let transition_plan = plan_frame(editor.project(), Frame::new(55));
    assert_eq!(transition_plan.video_layers.len(), 2);

    let json = editor.project().to_json().expect("serialize");
    let loaded = Project::from_json(&json).expect("reload");
    assert_eq!(loaded.timeline().duration(), Frame::new(120));
    assert_eq!(plan_frame(&loaded, Frame::new(90)).video_layers.len(), 1);
    assert_eq!(plan_frame(&loaded, Frame::new(55)).video_layers.len(), 2);
    assert_eq!(
        loaded
            .timeline()
            .transition(track_id, transition_id)
            .expect("transition")
            .duration(),
        Frame::new(10)
    );

    let snapshot = project_snapshot(&loaded);
    assert_eq!(snapshot["name"].as_str(), Some("Integration"));
    assert_eq!(
        snapshot["tracks"][0]["clips"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(
        snapshot["tracks"][0]["transitions"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
}

#[test]
fn commands_round_trip_through_json() {
    let command = Command::AddClip {
        track_id: beacon_core::TrackId::new(),
        asset_id: AssetId::new(),
        name: "Round trip".to_owned(),
        start: Frame::new(10),
        duration: Frame::new(20),
        source_start: Frame::ZERO,
    };
    let json = serde_json::to_string(&command).expect("serialize");
    let decoded: Command = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(decoded, command);
}
