use std::sync::Arc;
use zipzi_core::document::MotionCurve;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::{
    Canvas, Parameter, Part, Vec2,
    document::{
        CdiParameterEntry, CdiParameterGroup, MotionClipView, MotionEvent, MotionKey, MotionPoint,
        MotionSegment, MotionTrack, MotionTrackTarget,
    },
};
use zipzi_editor_core::*;

pub(super) fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}

pub(super) fn fixture(
    duplicate: bool,
    opaque: bool,
) -> anyhow::Result<(Editor, tempfile::TempDir)> {
    let temp = tempfile::tempdir()?;
    let mut s =
        crate::support::fixture_session(&id(1), Canvas::new(100., 100., Vec2::default(), 1.))?;
    crate::support::publish_fixture(&mut s, "Fixture", |edit| {
        for (n, runtime, name, default_value) in [(2, "ParamX", "X", 0.), (3, "ParamY", "Y", 0.3)] {
            edit.create_parameter(Parameter {
                id: id(n),
                runtime_id: runtime.into(),
                name: name.into(),
                minimum: -2.,
                maximum: 2.,
                default_value,
                ..Default::default()
            })?;
        }
        crate::support::insert_fixture_part(
            edit,
            Part {
                id: id(7),
                runtime_id: "Part0".into(),
                name: "Part".into(),
                ..Default::default()
            },
        )?;
        let mut info = edit.read_document()?.display_info().clone();
        info.parameter_groups = Some(vec![
            CdiParameterGroup {
                id: id(5),
                runtime_id: "Root".into(),
                name: "Root".into(),
                parent_id: None,
                extensions: Default::default(),
            },
            CdiParameterGroup {
                id: id(6),
                runtime_id: "Child".into(),
                name: "Child".into(),
                parent_id: Some(id(5)),
                extensions: Default::default(),
            },
        ]);
        info.parameters = Some(vec![
            CdiParameterEntry::Resolved {
                parameter_id: id(3),
                group_id: Some(id(5)),
                extensions: Default::default(),
            },
            CdiParameterEntry::Resolved {
                parameter_id: id(2),
                group_id: Some(id(6)),
                extensions: Default::default(),
            },
        ]);
        edit.replace_display_info(info)?;
        let track = MotionTrack {
            before_first: zipzi_contract::function::BeforeFirst::Evaluate,
            id: id(8),
            target: MotionTrackTarget::Property {
                key: zipzi_core::function::PropertyKey::Parameter { parameter: id(2) },
            },
            initial: MotionKey {
                id: id(10),
                time: 0.1137,
                value: -0.8,
            },
            segments: Arc::new(vec![
                MotionSegment::new(
                    MotionKey {
                        id: id(11),
                        time: 0.6,
                        value: 0.5,
                    },
                    MotionCurve::Bezier {
                        control1: MotionPoint {
                            time: 0.2,
                            value: 1.2,
                        },
                        control2: MotionPoint {
                            time: 0.45,
                            value: -0.2,
                        },
                        preset: None,
                    },
                ),
                MotionSegment::new(
                    MotionKey {
                        id: id(12),
                        time: 1.5,
                        value: 0.8,
                    },
                    MotionCurve::Linear {},
                ),
            ]),
            fade_in: None,
            fade_out: None,
            extensions: Default::default(),
        };
        let mut tracks = vec![track.clone()];
        if duplicate {
            let mut second = track;
            second.id = id(9);
            second.initial.id = id(30);
            for (i, segment) in Arc::make_mut(&mut second.segments).iter_mut().enumerate() {
                segment.end_mut().id = id(31 + i as u32);
            }
            tracks.push(second);
        }
        tracks.push(MotionTrack {
            before_first: zipzi_contract::function::BeforeFirst::Evaluate,
            id: id(50),
            target: MotionTrackTarget::Property {
                key: StateProperty::ModelOpacity,
            },
            initial: MotionKey {
                id: id(51),
                time: 0.5,
                value: 0.4,
            },
            segments: Arc::new(vec![]),
            fade_in: None,
            fade_out: None,
            extensions: Default::default(),
        });
        edit.create_motion(MotionClipView {
            execution_order: Vec::new(),
            track_order: Vec::new(),
            id: id(4),
            name: "Fixture".into(),
            duration: 2.,
            fps: 30.,
            looping: true,
            restricted_beziers: false,
            fade_in: Some(1.),
            fade_out: Some(1.),
            tracks: tracks.into(),
            events: vec![
                MotionEvent {
                    id: id(40),
                    time: 0.5,
                    value: "B".into(),
                    extensions: Default::default(),
                    skeletal: None,
                },
                MotionEvent {
                    id: id(41),
                    time: 0.5,
                    value: "A".into(),
                    extensions: Default::default(),
                    skeletal: None,
                },
            ]
            .into(),
            extensions: if opaque {
                [("Future".into(), serde_json::json!(true))].into()
            } else {
                Default::default()
            },
            meta_extensions: Default::default(),
            opaque_source_ids: None,
            opaque_source_content_hash: None,
            skeletal: None,
        })?;
        edit.edit_motion(zipzi_core::document::MotionEdit::SetTrackTarget {
            id: id(50),
            target: MotionTrackTarget::Unresolved {
                category: "Parameter".into(),
                runtime_id: "Missing".into(),
            },
        })
    })?;
    let receipt = crate::support::save_fixture(&mut s, &temp.path().join("fixture.zipzi"))?;
    let mut editor = crate::support::function_editor_from_document(Document::open(&receipt.path)?);
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 256.,
        height: 256.,
        scale_factor: 1.,
    });
    let document = editor.active_id().unwrap();
    // Timeline authoring checks inspect raw clip values rather than Full Effect.
    editor.set_animation_preview_mode(document, AnimationPreviewMode::Editing)?;
    editor.select_motion(
        document,
        MotionSelection {
            clip_id: id(4),
            entry: None,
        },
    )?;
    editor.update_timeline_view(document, |view| view.snap = false)?;
    Ok((editor, temp))
}

pub(super) fn key(n: u32) -> TimelineKeyRef {
    TimelineKeyRef {
        clip_id: id(4),
        track_id: if n >= 30 { id(9) } else { id(8) },
        key_id: id(n),
    }
}

pub(super) fn write(channel: u32, track_id: Option<String>, value: f32) -> TimelineCommand {
    TimelineCommand::WriteValue {
        channel: TimelineChannelId::Property(StateProperty::Parameter {
            parameter: id(channel),
        }),
        track_id,
        selected_key: None,
        value,
    }
}

pub(super) fn evaluate(
    editor: &mut Editor,
    evaluator: &mut AnimationEvaluator,
) -> anyhow::Result<AnimationEvaluated> {
    evaluator.evaluate(&editor.animation_request().unwrap(), |_, _| true)
}
