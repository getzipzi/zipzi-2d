//! Regression checks against the full preview, canonical replay and stable model identity.
use std::sync::Arc;
use zipzi_animation::{MotionEditingPreview, MotionPreview};
use zipzi_core::{
    state::{AssetContent, AssetRecord, DocumentState, OwnedDocument, PropertyHost},
    Canvas, Mesh, Parameter, Part, Vec2,
};
use zipzi_project::import_motion3;
use zipzi_rust::{Activation, GameModel, MixMode, Model};
use zipzi_sdk::{AuthoringSession, ResourceStore, ResourceView, Snapshot};

#[test]
fn character_drives_bone_and_slider_inputs_in_snapshot_and_package() {
    use zipzi_core::evaluation::EvaluatedRigPose;
    let tmp = tempfile::tempdir().unwrap();
    for name in ["properties/turn", "scalar/slider"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../fixtures/function/{name}-v53.zipzi"))
            .canonicalize()
            .unwrap();
        let source = Model::open(&path, tmp.path()).unwrap();
        let doc = source.document();
        let snap = Snapshot::new(doc.clone(), source.resources().clone()).unwrap();
        let direct = snap.compile_playback().unwrap();
        let game = GameModel::from_bytes(&source.bake(&Default::default()).unwrap().bytes).unwrap();
        let mut actors = [direct.instance(), game.model.instance()];
        for value in [0.5, 0., 0.75] {
            let mut preview = MotionPreview::new(doc);
            let mut pose = EvaluatedRigPose::default();
            let slider = name == "scalar/slider";
            if slider {
                preview
                    .set_base_parameter(&doc.parameter_order()[0], value)
                    .unwrap();
            }
            preview.advance(0.).unwrap();
            preview.evaluate_drawables_with_pose(&mut pose).unwrap();
            if slider {
                assert!((pose.worlds[1].origin[0] - 10. - 10. * f64::from(value)).abs() < 1e-5);
            } else {
                assert_eq!(pose.locals[1].rotation, 15.);
            }
            for actor in &mut actors {
                if slider {
                    actor
                        .set_parameter(&doc.parameter_order()[0], Some(value))
                        .unwrap();
                }
                actor.sample(0.).unwrap();
                if !slider {
                    let amount = &doc.parameter_by_runtime_id("Amount").unwrap().id;
                    assert_eq!(actor.parameter(amount), Some(0.5));
                }
                assert_eq!(actor.worlds(), pose.worlds, "{name}, input {value}");
            }
        }
    }
}

fn bind_child(doc: &DocumentState, parent: &str, child: &str, time: f32) -> DocumentState {
    use zipzi_core::function::*;
    let mut edit = doc.builder();
    let owner = &doc.motion_source(parent).unwrap().function_id;
    edit.edit_function_batch(vec![
        FunctionEdit::AddCall {
            owner: owner.clone(),
            id: "child".into(),
            function: doc.motion_source(child).unwrap().function_id.clone(),
            arguments: vec![FunctionArgument {
                port: "time".into(),
                value: FunctionValue::Constant {
                    unit: Unit::Seconds,
                    value: time,
                },
            }],
        },
        FunctionEdit::ApplyPreset {
            owner: owner.clone(),
            call: "child".into(),
            source_instance: Some(child.into()),
            presets: None,
        },
    ])
    .unwrap();
    edit.freeze().unwrap().state
}

#[test]
fn nested_source_offsets_and_sequences_are_bound_in_snapshot_and_package() {
    let tmp = tempfile::tempdir().unwrap();
    for sequence in [false, true] {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let source = if sequence {
            Model::import_spine(&root.join("spine_compat/dating/sequence.json")).unwrap()
        } else {
            let input = tmp.path().join("weighted.json");
            std::fs::copy(root.join("playback/weighted.json"), &input).unwrap();
            std::fs::copy(
                root.join("spine_compat/dating/dating.atlas"),
                input.with_extension("atlas"),
            )
            .unwrap();
            std::fs::copy(
                root.join("spine_compat/dating/tile.png"),
                tmp.path().join("tile.png"),
            )
            .unwrap();
            Model::import_spine(&input).unwrap()
        };
        let original = source.document();
        let (parent, child) = if sequence {
            ("hide", "seq")
        } else {
            ("idle", "motion")
        };
        let parent = &original.skeletal_motion_by_name(parent).unwrap().id;
        let child = &original.skeletal_motion_by_name(child).unwrap().id;
        let mut baseline = MotionEditingPreview::new(original);
        baseline.sample(Some(parent), 0.).unwrap();
        let before = baseline.evaluate_drawables().unwrap();
        let doc = bind_child(original, parent, child, 0.5);
        let snapshot = Snapshot::new(doc.clone(), source.resources().clone()).unwrap();
        let focused = snapshot.compile_motion_playback(parent).unwrap();
        let cached = snapshot.compile_motion_playback(parent).unwrap();
        let selected = focused.motion(parent).unwrap();
        assert_eq!(focused.motions().count(), 1);
        assert!(focused.motion(child).is_err());
        assert!(cached.plan(selected).is_ok());
        let child_only = snapshot.compile_motion_playback(child).unwrap();
        assert!(child_only.plan(selected).is_err());
        assert!(focused.shares_topology(&child_only));
        assert!(focused.shares_geometry(&child_only));
        let direct = snapshot.compile_playback().unwrap();
        assert!(direct.motion(child).is_ok());
        assert!(direct.plan(selected).is_err());
        let game = GameModel::from_bytes(
            &Model::from_snapshot(&snapshot)
                .bake(&Default::default())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let mut preview = MotionEditingPreview::new(&doc);
        for model in [&focused, &direct, &game.model] {
            let mut actor = model.instance();
            let motion = model.motion(parent).unwrap();
            actor.select(motion).unwrap();
            for t in [0., 0.25, 0.5, 0.] {
                preview.sample(Some(parent), t).unwrap();
                let expected = preview.evaluate_drawables().unwrap();
                let frame = actor.sample(t).unwrap();
                let mut draws = frame.draws();
                if sequence && t >= 0.5 {
                    assert!(draws.next().is_none());
                    continue;
                }
                let draw = draws.next().unwrap();
                let d = &expected.drawables[0];
                if t == 0. {
                    let base = &before.drawables[0];
                    if sequence {
                        assert!(base.uvs != d.uvs || base.texture_asset_id != d.texture_asset_id);
                    } else {
                        assert_ne!(base.positions, d.positions);
                    }
                }
                assert_eq!(draw.positions, &*d.positions);
                assert_eq!(draw.uvs, &*d.uvs);
                assert_eq!(draw.texture_id, d.texture_asset_id);
            }
            let layer = |weight| zipzi_rust::Layer {
                motion,
                weight,
                time: 0.,
                mode: MixMode::Override,
            };
            let frame = actor.sample_layers(&[layer(0.5)]).unwrap();
            let draw = frame.draws().next().unwrap();
            preview.sample(Some(parent), 0.).unwrap();
            let expected = preview.evaluate_drawables().unwrap();
            if sequence {
                assert_eq!(draw.uvs, &*expected.drawables[0].uvs);
                assert_eq!(draw.texture_id, expected.drawables[0].texture_asset_id);
            } else {
                for ((got, base), end) in draw
                    .positions
                    .iter()
                    .zip(before.drawables[0].positions.iter())
                    .zip(expected.drawables[0].positions.iter())
                {
                    assert_eq!(
                        *got,
                        Vec2::new((base.x + end.x) * 0.5, (base.y + end.y) * 0.5)
                    );
                }
            }
        }
    }
}

#[test]
fn adding_unrelated_motion_keeps_existing_registration_id() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("weighted.json");
    std::fs::write(
        path.with_extension("atlas"),
        include_bytes!("../../../fixtures/spine_compat/dating/dating.atlas"),
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("tile.png"),
        include_bytes!("../../../fixtures/spine_compat/dating/tile.png"),
    )
    .unwrap();
    let original = include_str!("../../../fixtures/playback/weighted.json");
    let mut edited: serde_json::Value = serde_json::from_str(original).unwrap();
    let mut animations = serde_json::Map::new();
    animations.insert("abc".into(), serde_json::json!({}));
    animations.append(edited["animations"].as_object_mut().unwrap());
    edited["animations"] = animations.into();
    let edited = edited.to_string();
    assert!(edited.find("\"abc\"").unwrap() < edited.find("\"idle\"").unwrap());
    let idle_id = |s: &str| {
        std::fs::write(&path, s).unwrap();
        let source = Model::import_spine(&path).unwrap();
        let m = source.compile(&Default::default()).unwrap();
        m.registrations()
            .iter()
            .find(|(_, r)| r.clip_id.ends_with("/idle"))
            .unwrap()
            .1
            .id
            .clone()
    };
    assert_eq!(idle_id(original), idle_id(&edited));
}

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}
fn document() -> DocumentState {
    let document =
        DocumentState::new(id(1), Canvas::new(100., 100., Vec2::default(), 1.).into()).unwrap();
    let mut document = document.builder();
    for (n, runtime, default_value) in [(2, "ParamX", 0.), (3, "ParamY", 0.25)] {
        document
            .create_parameter(Parameter {
                id: id(n),
                runtime_id: runtime.into(),
                minimum: 0.,
                maximum: 1.,
                default_value,
                ..Default::default()
            })
            .unwrap();
    }
    document.freeze().unwrap().state
}

fn track_document(looping: bool, fade: f32, mode: MixMode, duration: f32) -> DocumentState {
    let source = serde_json::json!({
        "Version":3,
        "Meta":{"Duration":duration,"Fps":30,"Loop":looping,"AreBeziersRestricted":true,
            "CurveCount":1,"TotalSegmentCount":1,"TotalPointCount":2,
            "FadeInTime":0,"FadeOutTime":0,"UserDataCount":0,"TotalUserDataSize":0},
        "Curves":[{"Target":"Parameter","Id":"ParamY","FadeInTime":fade,"Segments":[0,0.1,0,duration,0.9]}],
        "UserData":[]
    });
    let doc = import_motion3(&document(), &id(9), "test", &source.to_string())
        .unwrap()
        .candidate;
    let mut b = doc.builder();
    b.set_function_mix(PropertyHost::Motion(&id(9)), Some(mode))
        .unwrap();
    b.freeze().unwrap().state
}

#[test]
fn interrupted_motion_samples_its_last_step_once_and_releases_its_event_cursor() {
    let source = serde_json::json!({
        "Version":3,
        "Meta":{"Duration":1,"Fps":30,"Loop":true,"AreBeziersRestricted":true,
            "CurveCount":1,"TotalSegmentCount":1,"TotalPointCount":2,
            "FadeInTime":0,"FadeOutTime":0,"UserDataCount":3,"TotalUserDataSize":3},
        "Curves":[{"Target":"Parameter","Id":"ParamY","Segments":[0,0.1,0,1,0.9]}],
        "UserData":[{"Time":0,"Value":"a"},{"Time":0.25,"Value":"b"},{"Time":0.5,"Value":"c"}]
    });
    let doc = import_motion3(&document(), &id(9), "loop", &source.to_string())
        .unwrap()
        .candidate;
    let snapshot = Snapshot::new(doc.clone(), ResourceView::default()).unwrap();
    let direct = snapshot.compile_playback().unwrap();
    let package = Model::from_snapshot(&snapshot)
        .bake(&Default::default())
        .unwrap();
    let loaded = GameModel::from_bytes(&package.bytes).unwrap().model;
    for model in [direct, loaded] {
        for grid in [false, true] {
            let mut preview = MotionPreview::new(&doc);
            preview.set_motion_fades_enabled(false);
            let mut t = model.timeline();
            let activation = Activation::immediate(model.motion(&id(9)).unwrap());
            let start = if grid { 1. / 60. } else { 0. };
            for time in [0., 0.25 + start, 0.25 + start] {
                preview.schedule_motion(&id(9), time as f32).unwrap();
                t.schedule(time, activation).unwrap();
            }
            let mut previous = 0.;
            // At 0.5 realtime performs the first update after replacement.
            // The canonical grid already released both old clocks at tick 17.
            let tail = if grid {
                (0.5, 1, &["b"][..])
            } else {
                (0.5, 3, &["c", "b", "b"][..])
            };
            for (elapsed, count, expected) in [
                (0., 1, &[][..]),
                (0.25, 3, &["b"][..]),
                tail,
                (0.75, 1, &["c"][..]),
            ] {
                let time = start + elapsed;
                let full = if grid {
                    t.advance_to(time).unwrap();
                    preview.seek(time as f32).unwrap()
                } else {
                    t.advance(time - previous).unwrap();
                    preview.advance((time - previous) as f32).unwrap()
                };
                previous = time;
                assert_eq!(t.positions().count(), count, "compact at {time}");
                assert_eq!(full.motion_positions.len(), count, "preview at {time}");
                assert_eq!(
                    full.active_motions.len(),
                    if elapsed == 0.25 { 3 } else { 1 }
                );
                assert_eq!(
                    t.events()
                        .map(|e| e.event.value.as_str())
                        .collect::<Vec<_>>(),
                    expected
                );
                assert_eq!(
                    full.fired_events
                        .iter()
                        .map(|e| e.value.as_str())
                        .collect::<Vec<_>>(),
                    expected
                );
                assert!((t.parameter(&id(3)).unwrap() - full.parameters[&id(3)]).abs() < 1e-5);
            }
        }
    }
}

#[test]
fn grid_duration_releases_the_motion_after_its_last_sample() {
    let doc = track_document(false, 0., MixMode::Override, 0.1);
    let model = zipzi_animation::playback::model_input(&doc)
        .unwrap()
        .prepare()
        .unwrap();
    let mut preview = MotionPreview::new(&doc);
    preview.set_motion_fades_enabled(false);
    preview.schedule_motion(&id(9), 0.).unwrap();
    let mut t = model.timeline();
    t.schedule(0., Activation::immediate(model.motion(&id(9)).unwrap()))
        .unwrap();
    for tick in [7, 8] {
        let p = preview.seek(tick as f32 / 60.).unwrap();
        t.advance_to(tick as f64 / 60.).unwrap();
        assert_eq!(
            t.positions().count(),
            p.motion_positions.len(),
            "tick {tick}"
        );
    }
}

fn check_track(tick: u32, looping: bool, fade: f32, mode: MixMode, explicit_mode: bool) {
    let doc = track_document(looping, fade, mode, 1.);
    let model = zipzi_animation::playback::model_input(&doc)
        .unwrap()
        .prepare()
        .unwrap();
    let mut preview = MotionPreview::new(&doc);
    preview.set_motion_fades_enabled(false);
    preview.schedule_motion(&id(9), 0.).unwrap();

    let mut t = model.timeline();
    let mut activation = Activation::immediate(model.motion(&id(9)).unwrap());
    if explicit_mode {
        activation.mode = mode;
    }
    t.schedule(0., activation).unwrap();
    let p = preview.seek(tick as f32 / 60.).unwrap();
    t.advance_to(tick as f64 / 60.).unwrap();
    let expected = p.parameters[&id(3)];
    let actual = t.parameter(&id(3)).unwrap();
    assert!(
        (actual - expected).abs() < 1e-5,
        "tick {tick}, preview {expected}, compact {actual}"
    );
}

#[test]
fn authored_mix_applies_to_parameter_tracks() {
    check_track(1, false, 0., MixMode::Additive, false);
}

#[test]
fn relative_tracks_do_not_accumulate_in_the_baseline() {
    for mode in [MixMode::Additive, MixMode::Multiply] {
        for tick in [2, 30, 62] {
            check_track(tick, false, 0., mode, true);
        }
    }
}

#[test]
fn package_and_snapshot_preserve_authored_mix_and_allow_explicit_override() {
    let doc = track_document(false, 0., MixMode::Additive, 1.);
    let snapshot = Snapshot::new(doc, ResourceView::default()).unwrap();
    let package = Model::from_snapshot(&snapshot)
        .bake(&Default::default())
        .unwrap();
    for model in [
        snapshot.compile_playback().unwrap(),
        GameModel::from_bytes(&package.bytes).unwrap().model,
    ] {
        let h = model.motion(&id(9)).unwrap();
        assert_eq!(Activation::new(h).mode, MixMode::Additive);
        let mut actor = model.instance();
        actor.select(h).unwrap();
        actor.sample_editing(0.).unwrap();
        assert_eq!(actor.parameter(&id(3)), Some(0.35));
        let mut activation = Activation::immediate(h);
        activation.mode = MixMode::Override;
        let mut timeline = model.timeline();
        timeline.schedule(0., activation).unwrap();
        timeline.advance_to(0.).unwrap();
        assert_eq!(timeline.parameter(&id(3)), Some(0.1));
    }
}

#[test]
fn result_preview_with_fades_disabled_skips_track_fades() {
    check_track(1, false, 1., MixMode::Override, false);
    // A zero registration span alone does not turn off per-track fades.
    let doc = track_document(false, 1., MixMode::Override, 1.);
    let model = zipzi_animation::playback::model_input(&doc)
        .unwrap()
        .prepare()
        .unwrap();
    let mut activation = Activation::new(model.motion(&id(9)).unwrap());
    activation.fade_in = Some(0.);
    activation.fade_out = Some(0.);
    let mut timeline = model.timeline();
    timeline.schedule(0., activation).unwrap();
    timeline.advance_to(1. / 60.).unwrap();
    assert_eq!(timeline.parameter(&id(3)), Some(0.25));
}

#[test]
fn loop_tail_interpolates_scalar_curves() {
    for tick in 61..=64 {
        check_track(tick, true, 0., MixMode::Override, false);
    }
    let doc = track_document(true, 0., MixMode::Override, 1.);
    let model = zipzi_animation::playback::model_input(&doc)
        .unwrap()
        .prepare()
        .unwrap();
    let mut actor = model.instance();
    actor.select(model.motion(&id(9)).unwrap()).unwrap();
    assert!(actor.sample(61. / 60.).is_err());
    actor.sample_playback(61. / 60.).unwrap();
    assert!((actor.parameter(&id(3)).unwrap() - 0.5).abs() < 1e-5);
    actor.advance_to(61. / 60.).unwrap();
    assert!((actor.parameter(&id(3)).unwrap() - 0.5).abs() < 1e-5);
}

#[test]
fn override_track_matches_inside_the_clip() {
    check_track(30, false, 0., MixMode::Override, false);
}

fn effects_document() -> DocumentState {
    let mut builder = document().builder();
    let settings = zipzi_project::model3::import_settings(
        &builder.preview().unwrap(),
        &serde_json::json!({"Groups":[
            {"Target":"Parameter","Name":"EyeBlink","Ids":["ParamX","ParamY","Missing"]},
            {"Target":"Parameter","Name":"LipSync","Ids":["ParamX","ParamY"]}
        ]}),
    )
    .unwrap();
    builder.set_model3_settings(settings).unwrap();
    let document = builder.freeze().unwrap().state;
    let source = serde_json::json!({
        "Version":3,
        "Meta":{"Duration":2,"Fps":30,"Loop":false,"AreBeziersRestricted":true,
            "CurveCount":3,"TotalSegmentCount":3,"TotalPointCount":6,
            "FadeInTime":1,"FadeOutTime":0,"UserDataCount":0,"TotalUserDataSize":0},
        "Curves":[
            {"Target":"Model","Id":"EyeBlink","Segments":[0,0.5,0,2,0.5]},
            {"Target":"Model","Id":"LipSync","Segments":[0,0.25,0,2,0.25]},
            {"Target":"Parameter","Id":"ParamX","FadeInTime":0.5,"Segments":[0,0.8,0,2,0.8]}
        ],
        "UserData":[]
    });
    import_motion3(&document, &id(9), "Model effects", &source.to_string())
        .unwrap()
        .candidate
}

#[test]
fn scoped_motion_isolates_model_effect_calls_and_resolves_linked_ports() {
    let doc = effects_document();
    let mut edit = doc.builder();
    let mut parent = doc.motion(&id(9)).unwrap().clone();
    parent.tracks.clear();
    parent.id = id(22);
    parent.name = "Parent".into();
    edit.create_authored_motion(parent).unwrap();
    let doc = bind_child(&edit.freeze().unwrap().state, &id(22), &id(9), 0.5);
    let snap = Snapshot::new(doc.clone(), ResourceView::default()).unwrap();
    let isolated = snap.compile_motion_playback(&id(9)).unwrap();
    assert_eq!(isolated.motions().count(), 1);
    assert!(isolated.motion(&id(22)).is_err());
    let mut edited = MotionEditingPreview::new(&doc);
    let expected = edited.sample(Some(&id(22)), 0.25).unwrap();
    let all = snap.compile_playback().unwrap();
    let selected = snap.compile_motion_playback(&id(22)).unwrap();
    let package = Model::from_snapshot(&snap)
        .bake(&Default::default())
        .unwrap();
    let game = GameModel::from_bytes(&package.bytes).unwrap();
    for model in [&all, &selected, &game.model] {
        let mut actor = model.instance();
        actor.select(model.motion(&id(22)).unwrap()).unwrap();
        actor.sample_editing(0.25).unwrap();
        for param in doc.parameter_order() {
            assert_eq!(actor.parameter(param), Some(expected.parameters[param]));
        }
    }
}

#[test]
fn model_effects_on_unkeyed_parameter_match_editing() {
    let document = effects_document();
    let model = zipzi_animation::playback::model_input(&document)
        .unwrap()
        .prepare()
        .unwrap();
    let mut a = model.instance();
    a.select(model.motion(&id(9)).unwrap()).unwrap();
    a.sample_editing(0.5).unwrap();
    let mut raw = MotionEditingPreview::new(&document);
    let p = raw.sample(Some(&id(9)), 0.5).unwrap();
    assert_eq!(a.parameter(&id(3)), Some(p.parameters[&id(3)]));
}

#[test]
fn model_effects_respect_fade_in() {
    let document = effects_document();
    let model = zipzi_animation::playback::model_input(&document)
        .unwrap()
        .prepare()
        .unwrap();
    let mut preview = MotionPreview::new(&document);
    preview.schedule_motion(&id(9), 0.).unwrap();
    let mut t = model.timeline();
    t.schedule(0., Activation::new(model.motion(&id(9)).unwrap()))
        .unwrap();
    for dt in [0., 0.25, 0.25, 0.5] {
        let p = preview.advance(dt).unwrap();
        t.advance(dt.into()).unwrap();
        for n in [2, 3] {
            assert!((t.parameter(&id(n)).unwrap() - p.parameters[&id(n)]).abs() < 1e-6);
        }
    }
}

fn session() -> AuthoringSession {
    session_with_artwork(|_| {})
}
fn session_with_artwork(setup: impl FnOnce(&mut OwnedDocument)) -> AuthoringSession {
    let mut artwork = OwnedDocument {
        id: id(1),
        parts: vec![Part {
            id: id(2),
            runtime_id: "part".into(),
            ..Default::default()
        }],
        meshes: vec![Mesh {
            id: id(3),
            runtime_id: "mesh".into(),
            name: "mesh".into(),
            part_id: id(2),
            texture_asset_id: zipzi_core::SceneReference::Resolved { object_id: id(4) },
            vertex_ids: vec![1, 2, 3],
            base_positions: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
            uvs: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
            triangles: vec![[1, 2, 3]],
            ..Default::default()
        }],
        assets: vec![AssetRecord {
            id: id(4),
            name: "image".into(),
            content: AssetContent::Empty,
        }],
        ..Default::default()
    };
    setup(&mut artwork);
    let state = DocumentState::from_owned(artwork).unwrap();
    AuthoringSession::new(Snapshot::new(state, ResourceView::default()).unwrap())
}

fn image(s: &mut AuthoringSession, store: &ResourceStore, bytes: [u8; 4]) {
    let resource = store.prepare_rgba(1, 1, Arc::from(bytes)).unwrap();
    let mut draft = s.begin_draft();
    draft
        .batch(draft.source(), |c| c.replace_image(&id(4), resource))
        .unwrap();
    s.publish(draft.prepare("image").unwrap()).unwrap();
}

#[test]
fn rigid_sequence_preserves_parameter_shape_delta() {
    use zipzi_core::{
        skeleton::{AttachmentSequence, SequenceFrame},
        BindingAxis, BindingAxisEditing, MeshBinding,
    };
    let mut s = session();
    image(&mut s, &ResourceStore::default(), [255; 4]);
    let snapshot = s.snapshot();
    let mut doc = snapshot.document().builder();
    let mesh = snapshot.document().mesh(&id(3)).unwrap();
    let shifted = |x| {
        mesh.base_positions
            .iter()
            .map(|p| Vec2::new(p.x + x, p.y))
            .collect::<Vec<_>>()
    };
    let mut imported = doc.mesh(&id(3)).unwrap().clone();
    imported.sequence = Some(AttachmentSequence {
        setup: 0,
        frames: vec![SequenceFrame {
            asset: id(4),
            uvs: mesh.uvs.clone(),
            positions: Some(shifted(10.)),
        }],
    });
    doc.replace_mesh(imported).unwrap();
    doc.create_parameter(Parameter {
        id: id(13),
        runtime_id: "ParamY".into(),
        minimum: 0.,
        maximum: 1.,
        ..Default::default()
    })
    .unwrap();
    doc.create_binding(MeshBinding {
        id: id(14),
        mesh_id: id(3),
        columns: [0., 3.]
            .into_iter()
            .map(|x| (shifted(x), Default::default(), None))
            .collect(),
        axes: vec![BindingAxis::new(id(13), vec![0., 1.])],
    })
    .unwrap();
    let mut motion = track_document(false, 0., MixMode::Override, 1.)
        .motion(&id(9))
        .unwrap()
        .clone();
    motion.tracks.clear();
    doc.create_authored_motion(motion).unwrap();
    let doc = doc.freeze().unwrap().state;
    let snapshot = Snapshot::new(doc.clone(), snapshot.resources().clone()).unwrap();
    let direct = snapshot.compile_playback().unwrap();
    let baked = Model::from_snapshot(&snapshot)
        .bake(&Default::default())
        .unwrap();
    let game = GameModel::from_bytes(&baked.bytes).unwrap();
    let mut evaluator = zipzi_core::FrameEvaluator::default();
    let mut reference = zipzi_core::DrawableFrame::default();
    let mut actors = [&direct, &game.model].map(|m| {
        let mut a = m.instance();
        a.select(m.motion(&id(9)).unwrap()).unwrap();
        a
    });
    for value in [1., 0., 0.5] {
        assert!(evaluator
            .evaluate(&doc, &[(id(13), value)].into(), &mut reference)
            .is_ok());
        let expected = shifted(10. + 3. * value);
        assert_eq!(reference.drawables[0].positions, expected);
        for actor in &mut actors {
            actor.set_parameter(&id(13), Some(value)).unwrap();
            assert_eq!(
                actor.sample(0.).unwrap().draws().next().unwrap().positions,
                expected
            );
        }
    }
}

#[test]
fn stepped_order_overrides_parameter_order_until_the_reset_key() {
    use zipzi_core::{
        skeleton::{DrawOrderKey, SkeletalChannels, SkeletalMotion},
        BindingAxis, BindingAxisEditing, MeshBinding,
    };
    let mut s = session();
    image(&mut s, &ResourceStore::default(), [255; 4]);
    let snapshot = s.snapshot();
    let mut doc = snapshot.document().builder();
    let mut mesh = snapshot.document().mesh(&id(3)).unwrap().clone();
    mesh.id = id(5);
    mesh.runtime_id = "second".into();
    mesh.name = "second".into();
    mesh.draw_order = Some(1.);
    doc.create_mesh(mesh).unwrap();
    doc.create_parameter(Parameter {
        id: id(13),
        runtime_id: "ParamY".into(),
        minimum: 0.,
        maximum: 1.,
        ..Default::default()
    })
    .unwrap();
    let axis = BindingAxis::new(id(13), vec![0., 1.]);
    doc.create_binding(MeshBinding {
        id: id(14),
        mesh_id: id(3),
        columns: axis
            .samples
            .iter()
            .map(|_| {
                (
                    snapshot
                        .document()
                        .mesh(&id(3))
                        .unwrap()
                        .base_positions
                        .clone(),
                    Default::default(),
                    Some(4.),
                )
            })
            .collect(),
        axes: vec![axis],
    })
    .unwrap();
    let mut motion = track_document(false, 0., MixMode::Override, 1.)
        .motion(&id(9))
        .unwrap()
        .clone();
    motion.tracks.clear();
    let mut channels = SkeletalChannels::default();
    channels.draw_order.id = id(15);
    channels.draw_order.keys = vec![
        DrawOrderKey {
            id: id(16),
            time: 0.25,
            values: Default::default(),
            mesh_values: [(id(3), 0)].into(),
        },
        DrawOrderKey {
            id: id(17),
            time: 0.75,
            values: Default::default(),
            mesh_values: Default::default(),
        },
    ]
    .into();
    motion.skeletal = Some(SkeletalMotion {
        binding_name: "order".into(),
        channels: Arc::new(channels),
    });
    let mut parent = motion.clone();
    parent.name = "parent".into();
    parent.id = id(18);
    parent.skeletal = None;
    doc.create_authored_motion(motion).unwrap();
    doc.create_authored_motion(parent).unwrap();
    use zipzi_core::function::{FunctionEdit, StepTarget, StepValue};
    doc.edit_function_batch(vec![FunctionEdit::SetStep {
        id: "mesh-step".into(),
        axis: id(13),
        property: StepTarget::MeshOrder { mesh: id(3) },
        coordinate: 1.,
        value: StepValue::Order { value: -1 },
    }])
    .unwrap();
    let doc = doc.freeze().unwrap().state;
    let doc = bind_child(&doc, &id(18), &id(9), 0.5);
    let mut preview = MotionEditingPreview::new(&doc);
    let snapshot = Snapshot::new(doc.clone(), snapshot.resources().clone()).unwrap();
    let model = snapshot.compile_playback().unwrap();
    let baked = Model::from_snapshot(&snapshot)
        .bake(&Default::default())
        .unwrap();
    let game = GameModel::from_bytes(&baked.bytes).unwrap();
    let mut actors = [&model, &game.model].map(|model| {
        let mut actor = model.instance();
        actor.select(model.motion(&id(9)).unwrap()).unwrap();
        actor
    });
    for (time, first) in [(0., 5), (0.25, 3), (0.5, 3), (0.75, 5), (0.125, 5)] {
        preview.sample(Some(&id(9)), time).unwrap();
        let frame = preview.evaluate_drawables().unwrap();
        let expected = frame
            .drawables
            .iter()
            .min_by_key(|d| d.render_order)
            .unwrap();
        assert_eq!(expected.id, id(first), "preview at {time}");
        for actor in &mut actors {
            assert_eq!(
                actor.sample(time).unwrap().draws().next().unwrap().id,
                expected.id,
                "compact at {time}"
            );
        }
    }
    for actor in &mut actors {
        let motion = actor.model().motion(&id(9)).unwrap();
        let layer = |time, weight| zipzi_rust::Layer {
            motion,
            time,
            weight,
            mode: MixMode::Override,
        };
        // Before the first key the upper layer makes no write. The empty
        // key restores parameter control only at the discrete threshold.
        for (time, weight, first) in [(0., 1., 3), (0.75, 0.49, 3), (0.75, 0.5, 5)] {
            let frame = actor
                .sample_layers(&[layer(0.25, 1.), layer(time, weight)])
                .unwrap();
            assert_eq!(frame.draws().next().unwrap().id, id(first));
        }
        actor.set_parameter(&id(13), Some(1.)).unwrap();
        assert_eq!(actor.sample(0.).unwrap().draws().next().unwrap().id, id(3));
        actor.clear_overrides();
        let nested = actor.model().motion(&id(18)).unwrap();
        actor.select(nested).unwrap();
        preview.sample(Some(&id(18)), 0.).unwrap();
        let frame = preview.evaluate_drawables().unwrap();
        assert_eq!(
            frame
                .drawables
                .iter()
                .min_by_key(|d| d.render_order)
                .unwrap()
                .id,
            id(3)
        );
        assert_eq!(actor.sample(0.).unwrap().draws().next().unwrap().id, id(3));
        for (weight, first) in [(0.49, 5), (0.5, 3)] {
            let frame = actor
                .sample_layers(&[zipzi_rust::Layer {
                    motion: nested,
                    ..layer(0., weight)
                }])
                .unwrap();
            assert_eq!(frame.draws().next().unwrap().id, id(first));
        }
    }
}

#[test]
fn part_channel_without_pose_does_not_dim_the_artwork() {
    let mut s = session();
    image(&mut s, &ResourceStore::default(), [255; 4]);
    let source = serde_json::json!({
        "Version": 3,
        "Meta": {
            "Duration": 1, "Fps": 30, "Loop": false, "AreBeziersRestricted": true,
            "CurveCount": 1, "TotalSegmentCount": 1, "TotalPointCount": 2,
            "FadeInTime": 0, "FadeOutTime": 0, "UserDataCount": 0, "TotalUserDataSize": 0
        },
        "Curves": [{"Target":"PartOpacity", "Id":"part", "Segments":[0,0.5,0,1,0.5]}],
        "UserData": []
    });
    let doc = import_motion3(
        s.snapshot().document(),
        &id(9),
        "Part opacity",
        &source.to_string(),
    )
    .unwrap()
    .candidate;
    let mut preview = MotionEditingPreview::new(&doc);
    let snapshot = preview.sample(Some(&id(9)), 0.5).unwrap();
    assert_eq!(snapshot.part_opacity_channels[&id(2)], 0.5);
    let frame = preview.evaluate_drawables().unwrap();
    assert_eq!(frame.drawables[0].opacity, 1.);
    let model = Model::new(doc, s.snapshot().resources().clone());
    let package = model.bake(&Default::default()).unwrap();
    let game = GameModel::from_bytes(&package.bytes).unwrap().model;
    let mut actor = game.instance();
    actor.select(game.motion(&id(9)).unwrap()).unwrap();

    let opacity = actor
        .sample_editing(0.5)
        .unwrap()
        .draws()
        .next()
        .unwrap()
        .appearance
        .opacity;
    assert_eq!(opacity, frame.drawables[0].opacity);

    // The virtual channel outlives the final sample, even when we start
    // capturing only after the activation has been released.
    let mut full = MotionPreview::new(model.document());
    full.schedule_motion(&id(9), 0.).unwrap();
    let mut timeline = game.timeline();
    timeline
        .schedule(0., Activation::immediate(game.motion(&id(9)).unwrap()))
        .unwrap();
    timeline.advance_to(61. / 60.).unwrap();
    timeline.capture_motion_fields(true);
    for tick in [62, 63, 60, 61, 62] {
        let expected = full.seek(tick as f32 / 60.).unwrap();
        let mut fields = expected.clone();
        let view = timeline.advance_to(tick as f64 / 60.).unwrap();
        view.copy_motion_fields(&mut fields);
        assert_eq!(fields.part_opacity_channels, expected.part_opacity_channels);
        assert_eq!(fields.part_opacity_channels[&id(2)], 0.5);
        assert_eq!(view.draws().next().unwrap().appearance.opacity, 1.);
    }
}

// Reuse the two-bone setup from the SDK mesh_deform_motion test.
#[test]
fn weighted_mesh_keeps_parameter_shape_in_snapshot_and_package() {
    check_weighted_shape(false);
}

#[test]
fn post_skin_warp_keeps_parameter_shape_and_influence_motion_in_package() {
    check_weighted_shape(true);
}

fn check_weighted_shape(warp: bool) {
    use zipzi_core::{
        document::{MotionContainer, MotionEdit},
        BindingAxis, BindingAxisEditing, MeshBinding,
    };
    use zipzi_sdk::{Commands, MotionCurveEdit, Status};
    fn edit(
        session: &mut AuthoringSession,
        write: impl FnOnce(&mut Commands<'_>) -> Result<(), Status>,
    ) {
        let mut draft = session.begin_draft();
        draft.batch(draft.source(), write).unwrap();
        session
            .publish(draft.prepare("Edit Mesh motion").unwrap())
            .unwrap();
    }

    use zipzi_core::skeleton::{
        Bone, BoneChannel, BoneInfluence, MeshSkinInfluence, MeshSkinVertex, MeshSkinning,
    };

    let mut session = session_with_artwork(|doc| {
        if warp {
            use zipzi_core::{SpaceParentId, Transform, WarpTransform};
            doc.meshes[0].parent_id = SpaceParentId::warp(id(50));
            doc.transforms.push(Transform {
                id: id(50),
                runtime_id: "head".into(),
                part_id: Some(id(2).into()),
                warp: WarpTransform {
                    rows: 1,
                    columns: 1,
                    quad: true,
                    bezier: None,
                    points: vec![
                        Vec2::new(0., 0.),
                        Vec2::new(2., 0.),
                        Vec2::new(0., 4.),
                        Vec2::new(2., 4.),
                    ],
                },
                ..Default::default()
            });
        }
    });
    let resources = ResourceStore::default();
    image(&mut session, &resources, [255; 4]);
    let mesh = session.snapshot().document().mesh(&id(3)).unwrap().clone();
    let binding = MeshSkinning {
        reference: warp.then_some([0., 0., 2., 0., 0., 4.]),
        vertices: mesh
            .vertex_ids
            .iter()
            .zip(&mesh.base_positions)
            .map(|(&vertex_id, &local)| MeshSkinVertex {
                vertex_id,
                influences: [(82, 5), (24, 6)]
                    .into_iter()
                    .map(|(influence_id, bone)| MeshSkinInfluence {
                        id: influence_id,
                        bind: BoneInfluence {
                            bone_id: id(bone),
                            local: if warp {
                                Vec2::new(2. * local.x, 4. * local.y)
                            } else {
                                local
                            },
                            weight: 0.5,
                        },
                    })
                    .collect(),
            })
            .collect(),
    };
    let write = |influence_id, time, x, key| MotionCurveEdit::WriteMeshInfluenceDeformKey {
        mesh: mesh.id.clone(),
        vertex_id: 1,
        influence_id,
        track_id: id(20),
        key_id: id(key),
        time,
        offset: Vec2::new(x, 0.),
    };
    edit(&mut session, |commands| {
        for n in [5, 6] {
            commands.create_bone(
                Some(id(2).into()),
                Bone {
                    id: id(n),
                    name: format!("Bone {n}"),
                    parent_id: ((n != 5).then(|| id(5))).map(zipzi_core::SpaceParentId::Bone),
                    length: 1.,
                    surface_anchor: None,
                    motion_space: None,
                    inherit: Default::default(),
                    setup: Default::default(),
                    ..Default::default()
                },
            )?;
        }
        commands.set_mesh_skinning(&mesh.id, Some(binding.clone()))?;
        commands.create_parameter(Parameter {
            id: id(31),
            name: "Shape".into(),
            maximum: 1.,
            ..Default::default()
        })?;
        let axis = BindingAxis::new(id(31), vec![0., 1.]);
        let keyforms = axis
            .samples
            .iter()
            .map(|sample| {
                let mut positions = mesh.base_positions.clone();
                positions[0].x += 3. * sample.value;
                (positions, Default::default(), None)
            })
            .collect();
        commands.create_binding(MeshBinding {
            id: id(32),
            mesh_id: mesh.id.clone(),
            axes: vec![axis],
            columns: keyforms,
        })?;
        commands.edit_motion(MotionEdit::Create {
            id: id(10),
            name: "Weighted deform".into(),
            registration_id: id(11),
            destination: MotionContainer::Root,
        })?;
        commands.edit_motion_curve(
            &id(10),
            MotionCurveEdit::WriteBoneKey {
                bone: id(6),
                channel: BoneChannel::Rotation,
                track_id: id(12),
                key_id: id(13),
                time: 0.,
                value: Some(90.),
            },
        )?;
        for intent in [
            write(82, 0.5, 1., 21),
            write(24, 0.5, 1., 22),
            write(82, 1., 3., 23),
            write(24, 1., 3., 24),
        ] {
            commands.edit_motion_curve(&id(10), intent)?;
        }
        Ok(())
    });

    let source = session.snapshot();
    let mut builder = source.document().builder();
    let mut parent = source.document().motion(&id(10)).unwrap().clone();
    parent.id = id(40);
    parent.name = "weighted parent".into();
    parent.skeletal = None;
    parent.track_order.clear();
    builder.create_authored_motion(parent).unwrap();
    let doc = bind_child(&builder.freeze().unwrap().state, &id(40), &id(10), 0.5);
    let linked = Snapshot::new(doc, source.resources().clone()).unwrap();
    let direct = linked.compile_playback().unwrap();
    let package = Model::from_snapshot(&linked)
        .bake(&Default::default())
        .unwrap();
    let loaded = GameModel::from_bytes(&package.bytes).unwrap().model;
    let clip = zipzi_animation::skeletal::SkeletalClip::bind_motion(
        session.snapshot().document(),
        &id(10),
    )
    .unwrap();
    let mut evaluator = zipzi_core::FrameEvaluator::default();
    let mut frame = zipzi_core::DrawableFrame::default();
    let samples = [(0.25, 1.), (0.5, 1.), (0.5, 0.)];
    let reference = samples.map(|(time, shape)| {
        clip.evaluate(
            time,
            None,
            &[(id(31), shape)].into(),
            &mut evaluator,
            &mut frame,
        )
        .unwrap();
        frame.drawables[0].positions[0]
    });
    // Warp scales the shape delta by two before the 90 degree bone rotation.
    // The influence offsets already use bone units.
    let expected = if warp { [3., 3.5, 0.5] } else { [1.5, 2., 0.5] };
    for (point, value) in reference.iter().zip(expected) {
        assert!(
            (point.x - value).abs() < 1e-5 && (point.y - value).abs() < 1e-5,
            "{point:?}, expected {value}"
        );
    }
    let mut preview = MotionEditingPreview::new(linked.document());
    preview.sample(Some(&id(40)), 0.25).unwrap();
    let expected = preview.evaluate_drawables().unwrap().drawables[0].positions[0];
    assert_eq!(expected, reference[2]);
    for model in [direct, loaded] {
        let mut a = model.instance();
        a.select(model.motion(&id(40)).unwrap()).unwrap();
        for (shape, k) in [(0., 2), (1., 1)] {
            a.set_parameter(&id(31), Some(shape)).unwrap();
            assert_eq!(
                a.sample(0.25).unwrap().draws().next().unwrap().positions[0],
                reference[k]
            );
        }
        a.select(model.motion(&id(10)).unwrap()).unwrap();
        for ((time, shape), expected) in samples.into_iter().zip(reference) {
            a.set_parameter(&id(31), Some(shape)).unwrap();
            let point = a.sample(time).unwrap().draws().next().unwrap().positions[0];
            assert!(
                (point.x - expected.x).abs() < 1e-5 && (point.y - expected.y).abs() < 1e-5,
                "time {time}, shape {shape}, expected {expected:?}, got {point:?}"
            );
        }
    }
}

#[test]
fn nested_scene_uses_child_time_for_translation_and_warp() {
    nested_direction_track(None);
}

#[test]
fn modified_direction_tracks_limit_scale_after_resolving_child_time() {
    nested_direction_track(Some(-2.));
    nested_direction_track(Some(140.));
}

fn nested_direction_track(multiplier: Option<f32>) {
    use zipzi_core::{
        document::{MeshAppearanceChannel, MotionTrackTarget},
        function::PropertyKey as Key,
        skeleton::{SkeletalChannels, SkeletalKeyTrack, SkeletalMotion, WarpKey},
        Transform, WarpTransform,
    };
    let mut s = session_with_artwork(|a| {
        a.skeletal.bones.push(zipzi_core::skeleton::BoneRecord {
            bone: zipzi_core::skeleton::Bone {
                id: id(20),
                runtime_id: "root".into(),
                name: "root".into(),
                inherit: zipzi_core::skeleton::Inherit::Direction,
                part_visibility: true,
                ..Default::default()
            },
            part_id: Some(id(2).into()),
            skin_required: false,
            display: None,
        });
        a.transforms = vec![Transform {
            id: id(21),
            runtime_id: "warp".into(),
            name: "warp".into(),
            part_id: Some(id(2).into()),
            parent_id: zipzi_core::SpaceParentId::bone(id(20)),
            warp: WarpTransform {
                rows: 2,
                columns: 2,
                quad: false,
                points: (0..=2)
                    .flat_map(|y| (0..=2).map(move |x| Vec2::new(x as f32 / 2., y as f32 / 2.)))
                    .collect(),
                bezier: None,
            },
            ..Default::default()
        }];
        a.meshes[0].parent_id = zipzi_core::SpaceParentId::warp(id(21));
    });
    image(&mut s, &ResourceStore::default(), [255; 4]);
    let snap = s.snapshot();
    let mut builder = snap.document().builder();
    let mut child = track_document(false, 0., MixMode::Override, 1.)
        .motion(&id(9))
        .unwrap()
        .clone();
    let mut parent = child.clone();
    parent.tracks.clear();
    parent.id = id(10);
    parent.name = "parent".into();
    let mut mesh = child.tracks[0].clone();
    mesh.segments = Default::default();
    mesh.id = id(40);
    mesh.initial.id = id(41);
    mesh.initial.time = 0.;
    mesh.initial.value = -0.25;
    mesh.target = MotionTrackTarget::Property {
        key: Key::MeshAppearance {
            mesh: id(3),
            channel: MeshAppearanceChannel::Opacity,
        },
    };
    use zipzi_core::skeleton::{BoneChannel, BoundChannel, Channel, NumericCurve};
    let mut channels = SkeletalChannels::default();
    let source = &child.tracks[0];
    channels.scalars.push(BoundChannel {
        id: source.id.clone(),
        initial_key_id: source.initial.id.clone(),
        target: id(20),
        channel: Channel::Bone(BoneChannel::X),
        before_first: zipzi_core::function::BeforeFirst::Inactive,
        curve: NumericCurve {
            initial: zipzi_core::document::MotionPoint {
                time: 0.5,
                value: 1.,
            },
            segments: Default::default(),
        },
    });
    if let Some(value) = multiplier {
        for (i, channel) in [BoneChannel::ScaleX, BoneChannel::ScaleY]
            .into_iter()
            .enumerate()
        {
            let mut track = channels.scalars[0].clone();
            track.id = id(46 + i as u32);
            track.initial_key_id = id(48 + i as u32);
            track.channel = Channel::Bone(channel);
            track.before_first = zipzi_core::function::BeforeFirst::Inactive;
            track.curve.initial.value = value;
            channels.scalars.push(track);
        }
    }
    child.tracks = vec![mesh].into();
    channels.warps.insert(
        id(21),
        SkeletalKeyTrack {
            id: id(30),
            keys: [0., 1.]
                .map(|time| WarpKey {
                    id: id(31 + time as u32),
                    time,
                    rows: 2,
                    columns: 2,
                    offsets: vec![Vec2::new(time, 0.); 9].into(),
                    bezier: None,
                })
                .to_vec()
                .into(),
        },
    );
    child.skeletal = Some(SkeletalMotion {
        binding_name: "scene".into(),
        channels: Arc::new(channels),
    });
    builder.create_authored_motion(child).unwrap();
    builder.create_authored_motion(parent).unwrap();
    let base = builder.freeze().unwrap().state;
    for (child_time, x) in [(0.25, 0.25), (0.5, 0.5)] {
        let doc = bind_child(&base, &id(10), &id(9), child_time);
        let mut preview = MotionEditingPreview::new(&doc);
        preview.sample(Some(&id(10)), 0.75).unwrap();
        let frame = preview.evaluate_drawables().unwrap();
        let expected = &frame.drawables[0];
        let scale = if child_time < 0.5 {
            1.
        } else {
            multiplier.unwrap_or(1.).clamp(0.0001, 100.)
        };
        assert_eq!(
            expected.positions[0].x,
            x * scale + if child_time >= 0.5 { 1. } else { 0. }
        );
        assert_eq!(expected.opacity, 0.75);
        let snapshot = Snapshot::new(doc, snap.resources().clone()).unwrap();
        let package = Model::from_snapshot(&snapshot)
            .bake(&Default::default())
            .unwrap();
        for model in [
            snapshot.compile_motion_playback(&id(10)).unwrap(),
            GameModel::from_bytes(&package.bytes).unwrap().model,
        ] {
            let mut actor = model.instance();
            actor.select(model.motion(&id(10)).unwrap()).unwrap();
            let output = actor.sample_editing(0.75).unwrap();
            let draw = output.draws().next().unwrap();
            assert_eq!(draw.positions, expected.positions.as_slice());
            assert_eq!(draw.appearance.opacity, expected.opacity);
        }
    }
}

#[test]
fn two_child_clocks_publish_independent_ports_without_firing_child_events() {
    use zipzi_core::{document::MotionEvent, function::*};
    let base = track_document(false, 0., MixMode::Override, 1.);
    let mut builder = base.builder();
    let mut child = base.motion(&id(9)).unwrap().clone();
    let mut parent = child.clone();
    let event = |n, label: &str| MotionEvent {
        id: id(n),
        time: 0.25,
        value: label.into(),
        extensions: Default::default(),
        skeletal: None,
    };
    child.events = vec![event(50, "child")].into();
    builder.replace_authored_motion(child).unwrap();
    parent.id = id(10);
    parent.name = "caller".into();
    parent.tracks.clear();
    parent.events = vec![event(51, "parent")].into();
    builder.create_authored_motion(parent).unwrap();
    let doc = builder.freeze().unwrap().state;
    let owner = &doc.motion_source(&id(10)).unwrap().function_id;
    let mut edit = doc.builder();
    for (name, clock) in [
        (
            "follow",
            FunctionValue::Input {
                input: "time".into(),
            },
        ),
        (
            "fixed",
            FunctionValue::Constant {
                unit: Unit::Seconds,
                value: 0.25,
            },
        ),
    ] {
        edit.edit_function_batch(vec![
            FunctionEdit::AddCall {
                owner: owner.clone(),
                id: name.into(),
                function: doc.motion_source(&id(9)).unwrap().function_id.clone(),
                arguments: vec![FunctionArgument {
                    port: "time".into(),
                    value: clock,
                }],
            },
            FunctionEdit::ApplyPreset {
                owner: owner.clone(),
                call: name.into(),
                source_instance: Some(id(9)),
                presets: None,
            },
        ])
        .unwrap();
    }
    let doc = edit.freeze().unwrap().state;
    let snapshot = Snapshot::new(doc.clone(), ResourceView::default()).unwrap();
    let package = Model::from_snapshot(&snapshot)
        .bake(&Default::default())
        .unwrap();
    for model in [
        snapshot.compile_playback().unwrap(),
        snapshot.compile_motion_playback(&id(10)).unwrap(),
        GameModel::from_bytes(&package.bytes).unwrap().model,
    ] {
        let mut t = model.timeline();
        t.schedule(0., Activation::immediate(model.motion(&id(10)).unwrap()))
            .unwrap();
        let mut preview = MotionPreview::new(&doc);
        preview.set_motion_fades_enabled(false);
        preview.schedule_motion(&id(10), 0.).unwrap();
        for dt in [0., 0.25, 0.25, 0.25] {
            let full = preview.advance(dt).unwrap();
            t.advance(dt.into()).unwrap();
            let pos = t.positions().next().unwrap();
            let samples = doc.sample_motion_calls(&id(10), t.time() as f32).unwrap();
            assert_eq!(samples.len(), 2);
            let events = || {
                t.events()
                    .map(|e| e.event.value.as_str())
                    .collect::<Vec<_>>()
            };
            let expected = if t.time() == 0.25 {
                vec!["parent"]
            } else {
                vec![]
            };
            assert_eq!(events(), expected);
            assert_eq!(
                full.fired_events
                    .iter()
                    .map(|e| e.value.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
            let ports = t.motion_ports(0).collect::<Vec<_>>();
            assert_eq!(ports.len(), 6, "{ports:?}");
            for ((call, value), (_, sample)) in
                [("follow", 0.1 + 0.8 * t.time() as f32), ("fixed", 0.3)]
                    .into_iter()
                    .zip(&samples)
            {
                let path = format!("{}/{}:{call}/", id(10), call.len());
                let selected = ports
                    .iter()
                    .filter(|(name, _)| name.starts_with(&path))
                    .collect::<Vec<_>>();
                assert_eq!(selected.len(), 3, "{ports:?}");
                assert!((selected[2].1.unwrap() - value).abs() < 1e-6);
                assert_eq!(selected[2].1, sample.scalar());
            }
            assert_eq!(ports, t.motion_ports(0).collect::<Vec<_>>());
            assert_eq!(t.motion_ports(1).count(), 0);
            assert_eq!(events(), expected);
            assert_eq!(t.positions().next().unwrap(), pos);
            assert_eq!(t.parameter(&id(3)), Some(full.parameters[&id(3)]));
            let copy = t.fork().unwrap();
            assert_eq!(ports, copy.motion_ports(0).collect::<Vec<_>>());
            assert_eq!(copy.events().count(), 0);
        }
        let prior = t.fork().unwrap();
        t.advance_hidden_to(0.875).unwrap();
        assert!(!t.has_current_frame());
        assert!(t.motion_ports(0).eq(prior.motion_ports(0)));
        t.advance_to(0.875).unwrap();
        assert!(!t.motion_ports(0).eq(prior.motion_ports(0)));
        assert_eq!(t.events().count(), 0);
        t.advance_to(1.5).unwrap();
        assert_eq!(t.motion_ports(0).count(), 0);
    }
}

#[test]
fn nested_deformation_moves_the_clip_boundary_but_not_the_following_slot() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let mut src: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("playback/clipped.json")).unwrap())
            .unwrap();
    src["animations"]["crop"] = serde_json::json!({"attachments":{"default":{"start":{"crop":{"deform":[{"time":0},{"time":1,"offset":4,"vertices":[1,0,1,0]}]}}}}});
    let input = tmp.path().join("crop.json");
    std::fs::write(&input, serde_json::to_vec(&src).unwrap()).unwrap();
    std::fs::copy(
        root.join("spine_compat/dating/dating.atlas"),
        input.with_extension("atlas"),
    )
    .unwrap();
    std::fs::copy(
        root.join("spine_compat/dating/tile.png"),
        tmp.path().join("tile.png"),
    )
    .unwrap();
    let source = Model::import_spine(&input).unwrap();
    let original = source.document();
    let parent = &original.skeletal_motion_by_name("still").unwrap().id;
    let child = &original.skeletal_motion_by_name("crop").unwrap().id;
    let doc = bind_child(original, parent, child, 0.5);
    let snapshot = Snapshot::new(doc.clone(), source.resources().clone()).unwrap();
    let mut preview = MotionEditingPreview::new(&doc);
    preview.sample(Some(parent), 0.125).unwrap();
    let frame = preview.evaluate_drawables().unwrap();
    assert_eq!(frame.polygon_clips.len(), 1);
    let right = |points: &[Vec2]| points.iter().map(|v| v.x).fold(f32::NEG_INFINITY, f32::max);
    assert_eq!(right(&frame.polygon_clips[0].vertices), 0.5);
    let package = Model::from_snapshot(&snapshot)
        .bake(&Default::default())
        .unwrap();
    for model in [
        snapshot.compile_motion_playback(parent).unwrap(),
        GameModel::from_bytes(&package.bytes).unwrap().model,
    ] {
        let mut a = model.instance();
        let handle = model.motion(parent).unwrap();
        a.select(handle).unwrap();
        for weight in [1., 0.5, 1.] {
            let out = a
                .sample_layers(&[zipzi_rust::Layer {
                    motion: handle,
                    time: 0.125,
                    weight,
                    mode: MixMode::Override,
                }])
                .unwrap();
            let mut draws = out.draws();
            assert_eq!(right(draws.next().unwrap().positions), 0.5 * weight);
            assert_eq!(right(draws.next().unwrap().positions), 5.);
            assert!(draws.next().is_none());
        }
    }
}

#[test]
fn linked_part_wins_after_both_effects_and_updates_the_persistent_parameter() {
    let source = effects_document();
    let mut edit = source.builder();
    edit.create_part(Part {
        id: id(14),
        runtime_id: "ParamY".into(),
        name: "mouth".into(),
        ..Default::default()
    })
    .unwrap();
    let doc = edit.freeze().unwrap().state;
    let json = serde_json::json!({
        "Version":3,
        "Meta":{"Duration":2,"Fps":30,"Loop":false,"AreBeziersRestricted":true,
            "CurveCount":1,"TotalSegmentCount":1,"TotalPointCount":2,
            "FadeInTime":0,"FadeOutTime":0,"UserDataCount":0,"TotalUserDataSize":0},
        "Curves":[{"Target":"PartOpacity","Id":"ParamY","Segments":[0,0.75,0,2,0.75]}],
        "UserData":[]
    });
    let doc = import_motion3(&doc, &id(15), "Part", &json.to_string())
        .unwrap()
        .candidate;
    let doc = bind_child(&doc, &id(9), &id(15), 0.5);
    let snapshot = Snapshot::new(doc.clone(), ResourceView::default()).unwrap();
    let package = Model::from_snapshot(&snapshot)
        .bake(&Default::default())
        .unwrap();
    for model in [
        snapshot.compile_playback().unwrap(),
        GameModel::from_bytes(&package.bytes).unwrap().model,
    ] {
        let mut t = model.timeline();
        t.schedule(0., Activation::immediate(model.motion(&id(9)).unwrap()))
            .unwrap();
        let mut preview = MotionPreview::new(&doc);
        preview.set_motion_fades_enabled(false);
        preview.schedule_motion(&id(9), 0.).unwrap();
        for dt in [0., 0.25, 1.5, 0.5, 0.25] {
            let full = preview.advance(dt).unwrap();
            t.advance(dt.into()).unwrap();
            // X is keyed (0.8 * 0.5 + 0.25). On Y, the linked Part
            // follows unkeyed blink and lip writes, and persists on release.
            for (id, value) in [(id(2), 0.65), (id(3), 0.75)] {
                assert!(
                    (full.parameters[&id] - value).abs() < 1e-6,
                    "{:?} at {}",
                    full.parameters,
                    t.time()
                );
                assert_eq!(t.parameter(&id), Some(full.parameters[&id]));
            }
        }
    }
}

#[test]
fn replacing_pixels_keeps_motion_blocks_but_retires_the_old_resource_after_readers() {
    let store = ResourceStore::default();
    let mut s = session();
    image(&mut s, &store, [1, 2, 3, 255]);
    let mut builder = s.snapshot().document().builder();
    let mut motion = track_document(false, 0., MixMode::Override, 1.)
        .motion(&id(9))
        .unwrap()
        .clone();
    motion.tracks.clear();
    motion.track_order.clear();
    builder.create_authored_motion(motion).unwrap();
    let snapshot = Snapshot::new(
        builder.freeze().unwrap().state,
        s.snapshot().resources().clone(),
    )
    .unwrap();
    drop(s);
    let plan = snapshot.compile_motion_playback(&id(9)).unwrap();
    let handle = plan.motion(&id(9)).unwrap();
    let mut actor = plan.instance();
    actor.select(handle).unwrap();
    let pending = (
        actor.sample(0.25).unwrap().retain(),
        snapshot.resources().clone(),
    );
    let asset = snapshot.document().asset(&id(4)).unwrap().clone();
    let old = Arc::downgrade(&pending.1.read_texture(&asset).unwrap().rgba);
    let reader = snapshot.clone();
    let mut s = AuthoringSession::new(snapshot);
    image(&mut s, &store, [4, 5, 6, 255]);
    let next = s.snapshot();
    let updated = next.compile_motion_playback(&id(9)).unwrap();
    let texture = next
        .resources()
        .read_texture(next.document().asset(&id(4)).unwrap())
        .unwrap();
    assert_eq!(&*texture.rgba, &[4, 5, 6, 255]);
    let new = Arc::downgrade(&texture.rgba);
    drop(texture);
    assert!(!next.resources().shares_image_table(&pending.1));
    assert!(updated.plan(handle).is_err());
    assert!(updated.shares_topology(&plan));
    assert!(updated.shares_geometry(&plan));
    assert!(updated.shares_motion(&plan, &id(9)));
    let cold = Snapshot::new(next.document().clone(), next.resources().clone())
        .unwrap()
        .compile_playback()
        .unwrap();
    for model in [cold, updated] {
        let mut a = model.instance();
        a.select(model.motion(&id(9)).unwrap()).unwrap();
        assert_eq!(
            a.sample(0.25).unwrap().positions(),
            pending.0.view().positions()
        );
    }
    s.undo(s.version()).unwrap();
    assert!(s
        .snapshot()
        .compile_motion_playback(&id(9))
        .unwrap()
        .plan(handle)
        .is_ok());
    drop(s);
    assert!(new.upgrade().is_none());
    std::thread::spawn(move || {
        let view = reader
            .resources()
            .read_texture(reader.document().asset(&id(4)).unwrap())
            .unwrap();
        assert_eq!(&*view.rgba, &[1, 2, 3, 255]);
        assert!(reader
            .compile_motion_playback(&id(9))
            .unwrap()
            .plan(handle)
            .is_ok());
    })
    .join()
    .unwrap();
    assert_eq!(
        &*pending.1.read_texture(&asset).unwrap().rgba,
        &[1, 2, 3, 255]
    );
    assert_eq!(pending.0.view().draws().next().unwrap().texture_id, id(4));
    assert!(old.upgrade().is_some());
    drop(pending);
    assert!(old.upgrade().is_none());
    assert_eq!(store.budget().usage().total_bytes(), 0);
}

#[test]
fn nonlooping_end_does_not_overwrite_the_next_input() {
    let doc = track_document(false, 0., MixMode::Override, 0.375);
    let mut preview = MotionPreview::new(&doc);
    preview.set_motion_fades_enabled(false);
    preview.schedule_motion(&id(9), 0.1).unwrap();
    preview.schedule_parameter_input(&id(3), 0.48, 0.4).unwrap();
    preview.advance(0.1).unwrap();
    let last = preview.advance(0.375).unwrap();
    assert_eq!(last.motion_positions[0].local_time, 0.375);
    let active = last.active_motions.len();
    let next = preview.advance(1. / 60.).unwrap();
    assert_eq!(
        (active, next.motion_positions.len(), next.parameters[&id(3)]),
        (0, 0, 0.4)
    );
}

fn check_loop_clock(fps: u32, frames: u32, tick: u32) {
    let duration = frames as f32 / fps as f32;
    let src = serde_json::json!({
        "Version":3,
        "Meta":{"Duration":duration,"Fps":fps,"Loop":true,"AreBeziersRestricted":true,
            "CurveCount":1,"TotalSegmentCount":1,"TotalPointCount":2,
            "FadeInTime":0,"FadeOutTime":0,"UserDataCount":1,"TotalUserDataSize":1},
        "Curves":[{"Target":"Parameter","Id":"ParamY","Segments":[0,0.1,0,duration,0.9]}],
        "UserData":[{"Time":1.0/fps as f32,"Value":"b"}]
    });
    let doc = import_motion3(&document(), &id(9), "loop", &src.to_string())
        .unwrap()
        .candidate;
    let snapshot = Snapshot::new(doc.clone(), ResourceView::default()).unwrap();
    let package = Model::from_snapshot(&snapshot)
        .bake(&Default::default())
        .unwrap();
    let loaded = GameModel::from_bytes(&package.bytes).unwrap().model;
    let direct = snapshot.compile_playback().unwrap();
    let mut preview = MotionPreview::new(&doc);
    preview.set_motion_fades_enabled(false);
    preview.schedule_motion(&id(9), 0.).unwrap();
    let mut players = [&direct, &loaded].map(|model| {
        let mut t = model.timeline();
        t.schedule(0., Activation::immediate(model.motion(&id(9)).unwrap()))
            .unwrap();
        t
    });
    for n in 1..=tick {
        let full = preview.seek(n as f32 / 60.).unwrap();
        let values = players.each_mut().map(|player| {
            player.advance_to(n as f64 / 60.).unwrap();
            (
                player.parameter(&id(3)).unwrap(),
                player
                    .frame_events()
                    .map(|e| e.event.value.clone())
                    .collect::<Vec<_>>(),
            )
        });
        assert_eq!(values[0], values[1]);
        assert_eq!(
            full.fired_events
                .iter()
                .map(|e| e.value.clone())
                .collect::<Vec<_>>(),
            values[0].1,
            "tick {n}"
        );
        let observed = full.parameters[&id(3)];
        // Anchor the comparison in the original activation. The authored f32
        // periods are just longer than 0.24 and 50/60 seconds respectively.
        if n == 73 && fps == 25 {
            assert_eq!(full.motion_positions[0].loop_index, 4);
            assert!((observed - 0.1).abs() < 1e-5);
        }
        if fps == 30 && n >= 53 {
            assert_eq!(full.fired_events.len(), usize::from(n == 54));
        }
        assert!(
            (observed - values[0].0).abs() < 1e-5,
            "tick {n}, preview {observed}, direct and package {}",
            values[0].0
        );
    }
}

#[test]
fn loop_tail_at_25fps() {
    check_loop_clock(25, 5, 73);
}

#[test]
fn event_after_first_wrap_at_30fps() {
    check_loop_clock(30, 24, 54);
}

#[test]
fn scheduled_parameter_is_mixed_before_the_motion() {
    for mode in [MixMode::Override, MixMode::Additive] {
        let doc = track_document(false, 0., mode, 1.);
        let snapshot = Snapshot::new(doc.clone(), ResourceView::default()).unwrap();
        let package = Model::from_snapshot(&snapshot)
            .bake(&Default::default())
            .unwrap();
        let loaded = GameModel::from_bytes(&package.bytes).unwrap().model;
        for model in [snapshot.compile_playback().unwrap(), loaded] {
            let mut preview = MotionPreview::new(&doc);
            preview.set_motion_fades_enabled(false);
            let mut t = model.timeline();
            for value in [0.3, 0.6] {
                preview.schedule_parameter_input(&id(3), 0., value).unwrap();
                t.schedule_parameter_input(0., &id(3), value).unwrap();
            }
            preview.schedule_motion(&id(9), 0.).unwrap();
            t.schedule(0., Activation::immediate(model.motion(&id(9)).unwrap()))
                .unwrap();
            preview.release_parameter_input(&id(3), 0.25).unwrap();
            t.release_parameter_input(0.25, &id(3)).unwrap();
            for tick in [1, 14, 15, 16, 1] {
                let reference = preview.seek(tick as f32 / 60.).unwrap().parameters[&id(3)];
                t.advance_to(tick as f64 / 60.).unwrap();
                assert_eq!(t.parameter(&id(3)), Some(reference), "{mode:?} tick {tick}");
            }
        }
    }
}

#[test]
fn parameter_inputs_survive_hidden_updates_and_restore_before_manual_overrides() {
    let doc = track_document(false, 0., MixMode::Additive, 1.);
    let model = Snapshot::new(doc, ResourceView::default())
        .unwrap()
        .compile_playback()
        .unwrap();
    let mut t = model.timeline();
    let y = id(3);
    assert!(t.schedule_parameter_input(0., &y, f32::NAN).is_err());
    assert!(t.release_parameter_input(0., "missing").is_err());
    t.schedule_parameter_input(0., &y, 1.5).unwrap();
    t.schedule_parameter_input(0.25, &y, 0.6).unwrap();
    t.set_parameter(0.5, &y, Some(0.8)).unwrap();
    t.set_parameter(0.75, &y, None).unwrap();
    t.release_parameter_input(1., &y).unwrap();
    t.advance_to(0.).unwrap();
    assert_eq!(t.parameter(&y), Some(1.));
    t.advance_hidden_to(0.25).unwrap();
    let saved = t.snapshot();
    t.advance_to(0.25).unwrap();
    assert_eq!(t.parameter(&y), Some(0.6));
    for (at, value) in [(0.5, 0.8), (0.75, 0.6), (1., 0.25)] {
        t.advance_to(at).unwrap();
        assert_eq!(t.parameter(&y), Some(value));
    }
    t.restore(&saved).unwrap();
    assert_eq!(t.parameter(&y), Some(0.6));
    assert!(t.schedule_parameter_input(0., &y, 0.4).is_err());
}

#[test]
fn releasing_an_input_allows_automatic_blink_to_resume() {
    let doc = effects_document();
    let model = Snapshot::new(doc.clone(), ResourceView::default())
        .unwrap()
        .compile_playback()
        .unwrap();
    let mut t = model.interactive_timeline(7);
    let mut preview = MotionPreview::interactive(&doc, 7);
    let y = id(3);
    t.schedule_parameter_input(0., &y, 0.4).unwrap();
    preview.schedule_parameter_input(&y, 0., 0.4).unwrap();
    t.release_parameter_input(0.25, &y).unwrap();
    preview.release_parameter_input(&y, 0.25).unwrap();
    for tick in [1, 14, 15, 16, 2, 15] {
        let expected = preview.seek(tick as f32 / 60.).unwrap().parameters[&y];
        t.advance_to(tick as f64 / 60.).unwrap();
        assert_eq!(t.parameter(&y), Some(expected));
        assert_eq!(expected == 0.4, tick < 15);
    }
}

fn spring_model() -> Model {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json")
        .canonicalize()
        .unwrap();
    Model::import_spine(&path).unwrap()
}

#[test]
fn canonical_spring_steps_and_capture_match_preview_in_snapshot_and_package() {
    let model = spring_model();
    let doc = model.document();
    let direct = Snapshot::new(doc.clone(), model.resources().clone())
        .unwrap()
        .compile_playback()
        .unwrap();
    let loaded = GameModel::from_bytes(&model.bake(&Default::default()).unwrap().bytes)
        .unwrap()
        .model;
    for compiled in [&direct, &loaded] {
        let mut preview = MotionPreview::new(doc);
        preview.set_motion_fades_enabled(false);
        preview.schedule_motion(&doc.motion_order()[0], 0.).unwrap();
        let mut timeline = compiled.timeline();
        timeline
            .schedule(
                0.,
                Activation::immediate(compiled.motion_by_name("shift").unwrap()),
            )
            .unwrap();
        for tick in 1..=30 {
            let time = tick as f64 / 60.;
            preview
                .advance_to_with_progress(time as f32, |_, _| true)
                .unwrap();
            let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
            preview.evaluate_drawables_with_pose(&mut pose).unwrap();
            timeline.advance_to(time).unwrap();
            assert_eq!(timeline.worlds(), pose.worlds, "tick {tick}");
            if tick == 15 {
                for enabled in [true, false, true] {
                    timeline.capture_motion_fields(enabled);
                    let frame = timeline.advance_to(time).unwrap();
                    assert_eq!(frame.spring_offsets().count(), usize::from(enabled));
                    assert_eq!(timeline.worlds(), pose.worlds);
                    assert_eq!(timeline.events().count(), 0);
                }
            }
        }
    }
}

#[test]
fn realtime_spring_trace_preserves_the_displayed_solve() {
    let model = spring_model();
    let doc = model.document();
    let mut preview = MotionPreview::new(doc);
    preview.set_motion_fades_enabled(false);
    preview.schedule_motion(&doc.motion_order()[0], 0.).unwrap();
    for dt in [0.5, 0.007, 0., 0.042] {
        let shown = preview.advance(dt).unwrap().clone();
        let operation = preview.operation().clone();
        let frame = preview.evaluate_drawables().unwrap();
        let (observed, trace) = preview
            .observe_with_trace(
                shown.time,
                &doc.mesh_order()[0],
                |_, total| total == 1,
                None,
                None,
            )
            .unwrap();
        assert_eq!(observed, frame);
        assert_eq!(trace.operation, operation);
        assert_eq!(preview.operation(), &operation);
        assert_eq!(preview.snapshot(), &shown);
    }
}

#[test]
fn skeletal_substeps_consume_realtime_activations_only_in_preview() {
    let model = spring_model();
    let doc = model.document();
    let direct = Snapshot::new(doc.clone(), model.resources().clone())
        .unwrap()
        .compile_playback()
        .unwrap();
    let loaded = GameModel::from_bytes(&model.bake(&Default::default()).unwrap().bytes)
        .unwrap()
        .model;
    for realtime in [true, false] {
        let mut preview = MotionPreview::new(doc);
        preview.set_physics_enabled(true);
        preview.set_motion_fades_enabled(false);
        preview
            .schedule_motion(&doc.motion_order()[0], 0.25)
            .unwrap();
        let frame = if realtime {
            preview.advance(0.5).unwrap()
        } else {
            preview.seek(0.5).unwrap()
        };
        assert_eq!(frame.motion_positions[0].local_time, 0.25);
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
        let integrated = preview.evaluate_drawables_with_pose(&mut pose).unwrap();
        assert_eq!(pose.worlds[0].origin[0], 2.5);
        // A second read reconstructs the pose without the consumed sample.
        let mut repeated = zipzi_core::evaluation::EvaluatedRigPose::default();
        assert_eq!(
            preview.evaluate_drawables_with_pose(&mut repeated).unwrap(),
            integrated
        );
        assert_eq!(pose.worlds, repeated.worlds);
        for compiled in [&direct, &loaded] {
            let mut t = compiled.timeline();
            t.schedule(
                0.25,
                Activation::immediate(compiled.motion_by_name("shift").unwrap()),
            )
            .unwrap();
            if realtime {
                t.advance(0.5).unwrap();
            } else {
                t.advance_to(0.5).unwrap();
            }
            assert_eq!(
                t.positions().next().unwrap().local,
                if realtime { 0. } else { 0.25 }
            );
            assert_eq!(t.worlds()[0].origin[0], if realtime { 0. } else { 2.5 });
        }
    }
}

#[test]
fn displayed_end_and_committed_end_have_different_continuations() {
    let doc = track_document(false, 0., MixMode::Override, 0.375);
    let model = Snapshot::new(doc.clone(), ResourceView::default())
        .unwrap()
        .compile_playback()
        .unwrap();
    for absolute in [true, false] {
        let mut preview = MotionPreview::new(&doc);
        preview.set_motion_fades_enabled(false);
        preview.schedule_motion(&id(9), 0.1).unwrap();
        preview.schedule_parameter_input(&id(3), 0.48, 0.4).unwrap();
        let mut t = model.timeline();
        t.schedule(0.1, Activation::immediate(model.motion(&id(9)).unwrap()))
            .unwrap();
        t.schedule_parameter_input(0.48, &id(3), 0.4).unwrap();
        // On the absolute grid the 0.475 display does not commit. Tick 29
        // consumes the input before taking the motion's final sample.
        let last = if absolute { 0.9 } else { 0.4 };
        for (dt, target, expected) in [
            (0.1, 0.1, 0.1),
            (0.375, 0.475, 0.9),
            (1. / 60., 0.475 + 1. / 60., last),
        ] {
            let frame = if absolute {
                t.advance_to(target).unwrap();
                preview
                    .advance_to_with_progress(target as f32, |_, _| true)
                    .unwrap()
            } else {
                t.advance(dt).unwrap();
                preview.advance(dt as f32).unwrap()
            };
            assert_eq!(frame.parameters[&id(3)], expected);
            assert_eq!(t.parameter(&id(3)), Some(expected));
        }
    }
}

#[test]
fn fractional_tail_cancellation_preserves_preview_and_timeline_progress() {
    let doc = track_document(false, 0., MixMode::Override, 1.);
    let model = Snapshot::new(doc.clone(), ResourceView::default())
        .unwrap()
        .compile_playback()
        .unwrap();
    let mut preview = MotionPreview::new(&doc);
    preview.set_motion_fades_enabled(false);
    preview.schedule_motion(&id(9), 0.).unwrap();
    let mut t = model.timeline();
    t.schedule(0., Activation::immediate(model.motion(&id(9)).unwrap()))
        .unwrap();
    for at in [0., 1. / 60.] {
        preview
            .advance_to_with_progress(at as f32, |_, _| true)
            .unwrap();
        t.advance_to(at).unwrap();
    }
    let mut seen = vec![];
    assert!(preview
        .advance_to_with_progress(0.0625, |done, total| {
            seen.push((done, total));
            done < total
        })
        .is_err());
    assert_eq!(seen, [(0, 3), (1, 3), (2, 3), (3, 3)]);
    assert_eq!(preview.snapshot().time, 3. / 60.);
    seen.clear();
    assert!(t
        .advance_to_with_progress(0.0625, |tick, end| {
            seen.push((tick, end));
            tick < end
        })
        .is_err());
    assert_eq!(seen, [(2, 4), (3, 4), (4, 4)]);
    assert_eq!(t.time(), 1. / 60.);
    // Discrete samplers must not round the first off-grid time up.
    let tail = (11.0_f32 / 240.).next_down();
    for (at, local) in [
        (0.0625, tail),
        (4. / 60., 0.05),
        (4. / 60., 0.05),
        (0., 0.),
        (4. / 60., 0.05),
    ] {
        let f = preview
            .advance_to_with_progress(at as f32, |_, _| true)
            .unwrap();
        t.advance_to(at).unwrap();
        assert_eq!(t.parameter(&id(3)), Some(f.parameters[&id(3)]));
        assert_eq!(f.motion_positions[0].local_time, local);
    }
}

#[test]
fn late_motion_matches_cold_replay_without_crossing_model_generations() {
    let tmp = tempfile::tempdir().unwrap();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function/playback/joy-v53.zipzi")
        .canonicalize()
        .unwrap();
    let model = Model::open(&path, tmp.path()).unwrap();
    let doc = model.document();
    let find = |name: &str| {
        doc.motion_order()
            .iter()
            .find(|id| doc.motion(id).unwrap().name == name)
            .unwrap()
    };
    let idle = find("Idle");
    let happy = find("Happy");
    let snapshot = Snapshot::new(doc.clone(), model.resources().clone()).unwrap();
    let first = snapshot.compile_motion_playback(idle).unwrap();
    let second = snapshot.compile_motion_playback(happy).unwrap();
    let mut compact = first.timeline();
    compact
        .schedule(0., Activation::new(first.motion(idle).unwrap()))
        .unwrap();
    compact.advance_to(0.2).unwrap();
    let saved = compact.snapshot();
    assert!(compact
        .schedule(0.3, Activation::new(second.motion(happy).unwrap()))
        .is_err());
    assert!(snapshot
        .compile_playback()
        .unwrap()
        .timeline()
        .restore(&saved)
        .is_err());
    assert_eq!(compact.time(), 0.2);

    let mut late = MotionPreview::new(doc);
    let mut cold = MotionPreview::new(doc);
    for p in [&mut late, &mut cold] {
        p.schedule_motion(idle, 0.).unwrap();
    }
    cold.schedule_motion(happy, 0.3).unwrap();
    late.advance_to_with_progress(0.2, |_, _| true).unwrap();
    let before = late.snapshot().clone();
    assert!(late.schedule_motion("missing", 0.3).is_err());
    assert_eq!(late.snapshot(), &before);
    late.schedule_motion(happy, 0.3).unwrap();
    for at in [0.3, 0.45, 0.2, 0.45] {
        let frame = late.advance_to_with_progress(at, |_, _| true).unwrap();
        assert_eq!(frame, cold.seek(at).unwrap());
        if at == 0.3 {
            assert!(frame.motion_positions.iter().any(|p| p.motion_id == *happy));
        }
    }
    let mut cached = MotionPreview::new(doc);
    cached.schedule_motion(idle, 0.).unwrap();
    cached.seek(1.025).unwrap();
    cached.schedule_motion(happy, 1.1).unwrap();
    let frame = cached.seek(1.25).unwrap().clone();
    assert_eq!(cached.seek_cache_stats().last_restored_time, 1.);
    cached.clear_seek_cache();
    assert_eq!(cached.seek(1.25).unwrap(), &frame);
    // Restart at the current tick while the previous layers are fading.
    late.schedule_motion(idle, 0.45).unwrap();
    cold.schedule_motion(idle, 0.45).unwrap();
    for at in [0.45, 0.5, 0.25, 0.6] {
        assert_eq!(
            late.advance_to_with_progress(at, |_, _| true).unwrap(),
            cold.seek(at).unwrap()
        );
    }
}

#[test]
fn local_editing_reuses_whole_ticks_after_a_tail_and_discards_cancelled_work() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json")
        .canonicalize()
        .unwrap();
    let model = Model::import_spine(&path)
        .unwrap()
        .compile(&Default::default())
        .unwrap();
    let mut cold = model.instance();
    cold.select(model.motion_by_name("shift").unwrap()).unwrap();
    let mut live = cold.fork().unwrap().into_editing();
    for time in [0.495, 0.507, 0.518, 0.25, 0.265] {
        let mut steps = 0;
        let actual = live
            .sample_editing_with_progress(time, |n, _| {
                steps += usize::from(n > 0);
                true
            })
            .unwrap();
        let expected = cold.sample_editing(time).unwrap();
        assert_eq!(actual.positions(), expected.positions());
        assert_eq!(live.actor().worlds(), cold.worlds());
        if matches!(time, 0.507 | 0.518 | 0.265) {
            assert!(steps <= 2, "replayed {steps} local steps");
        }
        let previous = live.actor().frame().positions().to_vec();
        assert!(live
            .sample_editing_with_progress(0.9, |n, _| n < 45)
            .is_err());
        assert_eq!(live.actor().frame().positions(), previous);
    }
}

#[test]
fn skinned_root_warp_is_active_with_only_bone_motion_in_game_package() {
    check_warp_driver(false)
}

#[test]
fn motion_space_removes_driver_but_preserves_chain_animation() {
    check_warp_driver(true)
}

fn check_warp_driver(cut: bool) {
    use zipzi_contract::kernel_commands::MeshBindingEdit;
    use zipzi_core::{
        document::{MotionContainer, MotionEdit},
        skeleton::{Bone, BoneChannel},
        SpaceParentId, Transform, WarpTransform,
    };
    let mut s = session_with_artwork(|art| {
        art.meshes[0].parent_id = SpaceParentId::warp(id(7));
        art.transforms.push(Transform {
            id: id(7),
            name: "Hair".into(),
            runtime_id: "Hair".into(),
            part_id: Some(id(2).into()),
            warp: WarpTransform {
                rows: 1,
                columns: 1,
                quad: true,
                bezier: None,
                points: vec![
                    Vec2::new(0., 0.),
                    Vec2::new(10., 0.),
                    Vec2::new(0., 20.),
                    Vec2::new(10., 20.),
                ],
            },
            ..Default::default()
        });
    });
    image(&mut s, &ResourceStore::default(), [255; 4]);
    s.edit("Bone only", |c| {
        if cut {
            c.create_bone(
                Some(id(2).into()),
                Bone {
                    id: id(6),
                    name: "Driver".into(),
                    length: 10.,
                    parent_id: None,
                    surface_anchor: None,
                    motion_space: None,
                    inherit: Default::default(),
                    setup: Default::default(),
                    ..Default::default()
                },
            )?;
        }
        c.create_bone(
            Some(id(2).into()),
            Bone {
                id: id(5),
                name: "Tip".into(),
                length: 10.,
                parent_id: (cut.then(|| id(6))).map(zipzi_core::SpaceParentId::Bone),
                surface_anchor: None,
                motion_space: cut.then(|| {
                    zipzi_core::skeleton::MotionSpace {
                        neutral: [0., 0., 1., 0., 0., 1.],
                    }
                    .into()
                }),
                inherit: Default::default(),
                setup: Default::default(),
                ..Default::default()
            },
        )?;
        c.edit_warp_binding(
            &id(7),
            MeshBindingEdit::Bind { bones: vec![id(5)] },
            &Default::default(),
            Default::default(),
            &Default::default(),
        )?;
        c.edit_motion(MotionEdit::Create {
            id: id(10),
            name: "Move".into(),
            registration_id: id(11),
            destination: MotionContainer::Root,
        })?;
        if cut {
            c.edit_motion_curve(
                &id(10),
                zipzi_sdk::MotionCurveEdit::WriteBoneKey {
                    bone: id(6),
                    channel: BoneChannel::X,
                    track_id: id(14),
                    key_id: id(15),
                    time: 0.,
                    value: Some(10.),
                },
            )?;
        }
        c.edit_motion_curve(
            &id(10),
            zipzi_sdk::MotionCurveEdit::WriteBoneKey {
                bone: id(5),
                channel: BoneChannel::X,
                track_id: id(12),
                key_id: id(13),
                time: 0.,
                value: Some(5.),
            },
        )
    })
    .unwrap();
    let package = Model::from_snapshot(s.snapshot())
        .bake(&Default::default())
        .unwrap();
    let game = GameModel::from_bytes(&package.bytes).unwrap();
    let mut player = game.model.instance();
    player.select(game.model.motion(&id(10)).unwrap()).unwrap();
    assert_eq!(
        player.seek(0.).unwrap().positions(),
        &[Vec2::new(5., 0.), Vec2::new(15., 0.), Vec2::new(5., 20.)]
    );
}

#[path = "shared_kernel/fish.rs"]
mod fish;

#[test]
fn hidden_warp_ancestors_supply_glue_and_mask_geometry() {
    use zipzi_core::{Glue, GlueVertexPair, SpaceParentId, Transform, WarpTransform};
    for glue in [false, true] {
        let mut session = session_with_artwork(|art| {
            for n in [6, 7] {
                let x = if n == 6 { 10. } else { 0. };
                art.transforms.push(Transform {
                    id: id(n),
                    name: format!("Warp {n}"),
                    runtime_id: format!("warp{n}"),
                    part_id: Some(id(2).into()),
                    enabled: n == 7,
                    parent_id: if n == 7 {
                        SpaceParentId::warp(id(6))
                    } else {
                        None
                    },
                    warp: WarpTransform {
                        rows: 1,
                        columns: 1,
                        quad: true,
                        bezier: None,
                        points: vec![
                            Vec2::new(x, 0.),
                            Vec2::new(x + 1., 0.),
                            Vec2::new(x, 1.),
                            Vec2::new(x + 1., 1.),
                        ],
                    },
                    ..Default::default()
                });
            }
            let mut hidden = art.meshes[0].clone();
            hidden.id = id(5);
            hidden.runtime_id = "hidden".into();
            hidden.parent_id = SpaceParentId::warp(id(7));
            let mut unrelated = hidden.clone();
            unrelated.id = id(11);
            unrelated.runtime_id = "unrelated".into();
            art.meshes.push(unrelated);
            art.meshes.push(hidden);
            if glue {
                art.glues.push(Glue {
                    id: id(8),
                    name: "seam".into(),
                    runtime_id: "seam".into(),
                    mesh_a_id: id(3).into(),
                    mesh_b_id: id(5).into(),
                    pairs: vec![GlueVertexPair {
                        id: id(9),
                        vertex_a: Some(1),
                        vertex_b: Some(1),
                        ..Default::default()
                    }],
                    ..Default::default()
                });
            } else {
                art.meshes[0].masks.push(id(5));
            }
        });
        image(&mut session, &ResourceStore::default(), [255; 4]);
        let package = Model::from_snapshot(session.snapshot())
            .bake(&Default::default())
            .unwrap();
        let game = GameModel::from_bytes(&package.bytes).unwrap();
        for mut actor in [
            session.snapshot().compile_playback().unwrap().instance(),
            game.model.instance(),
        ] {
            let frame = actor.advance_to(0.).unwrap();
            assert_eq!(frame.draws().len(), 1);
            assert_eq!(frame.dependencies().len(), 1);
            let hidden = frame.dependencies().next().unwrap();
            assert_eq!(hidden.id, id(5));
            assert_eq!(hidden.positions[0].x, if glue { 5. } else { 10. });
            assert_eq!(
                frame.draws().next().unwrap().positions[0].x,
                if glue { 5. } else { 0. }
            );
        }
    }
}

#[test]
fn surface_motion_is_sampled_before_fk_and_never_twice_on_skin() {
    use zipzi_contract::kernel_commands::MeshBindingEdit;
    use zipzi_core::{
        skeleton::{Bone, MotionSpace, SurfaceAnchor},
        BindingAxis, BindingAxisEditing, SceneBinding, SpaceParentId, Transform, WarpTransform,
    };
    let points = |v: f32| {
        vec![
            Vec2::new(0., 0.),
            Vec2::new(10., 0.),
            Vec2::new(0., 20.),
            Vec2::new(10. + 8. * v, 20.),
        ]
    };
    let mut s = session_with_artwork(|art| {
        art.meshes[0].parent_id = SpaceParentId::warp(id(7));
        art.transforms.push(Transform {
            id: id(7),
            name: "Head".into(),
            runtime_id: "Head".into(),
            part_id: Some(id(2).into()),
            warp: WarpTransform {
                rows: 1,
                columns: 1,
                quad: true,
                bezier: None,
                points: points(0.),
            },
            ..Default::default()
        });
    });
    image(&mut s, &ResourceStore::default(), [255; 4]);
    s.edit("Anchor", |c| {
        c.create_parameter(Parameter {
            id: id(31),
            name: "Turn".into(),
            maximum: 1.,
            ..Default::default()
        })?;
        c.create_scene_binding(SceneBinding {
            id: id(32),
            axes: vec![BindingAxis::new(id(31), vec![0., 1.])],
            track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::warp(
                id(7),
                1,
                1,
                [0., 1.].map(|v| {
                    (
                        zipzi_core::WarpShape {
                            positions: points(v),
                            bezier: None,
                        },
                        Default::default(),
                    )
                }),
            )),
        })?;
        for driver in [true, false] {
            c.create_bone(
                Some(id(2).into()),
                Bone {
                    id: id(if driver { 5 } else { 6 }),
                    name: format!("Driver {driver}"),
                    length: 1.,
                    parent_id: ((!driver).then(|| id(5))).map(zipzi_core::SpaceParentId::Bone),
                    setup: Default::default(),
                    inherit: Default::default(),
                    motion_space: (!driver).then(|| {
                        MotionSpace {
                            neutral: [0., 0., 1., 0., 0., 1.],
                        }
                        .into()
                    }),
                    surface_anchor: driver.then(|| {
                        SurfaceAnchor {
                            source: zipzi_core::SpaceParentId::Warp(id(7)),
                            point: [0.5, 0.5],
                            orient: true,
                        }
                        .into()
                    }),
                    ..Default::default()
                },
            )?;
        }
        c.bind_meshes(
            vec![id(3)],
            zipzi_contract::kernel_commands::MeshBindTarget::Weighted { bones: vec![id(6)] },
            Default::default(),
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    let doc = s.snapshot().document();
    let world = zipzi_core::evaluation::bone_world_at(doc, &id(5), &[(id(31), 1.)].into())
        .unwrap()
        .unwrap();
    assert!((world.origin[0] - 2.).abs() < 1e-4, "{world:?}");
    let pkg = Model::from_snapshot(s.snapshot())
        .bake(&Default::default())
        .unwrap();
    let game = GameModel::from_bytes(&pkg.bytes).unwrap();
    for model in [s.snapshot().compile_playback().unwrap(), game.model] {
        let mut actor = model.instance();
        for v in [0., 1., 0.5, 0., 1.] {
            actor.set_parameter(&id(31), Some(v)).unwrap();
            let p = actor.seek(0.).unwrap().positions()[0];
            assert_eq!(p, Vec2::new(0., 0.));
            assert!((actor.worlds()[0].origin[0] - 2. * v as f64).abs() < 1e-4);
        }
        actor
            .set_bone(&id(5), zipzi_rust::BoneChannel::X, Some(10.))
            .unwrap();
        actor.seek(0.).unwrap();
        assert_eq!(actor.worlds()[0].origin[0], 10.);
        actor
            .set_bone(&id(5), zipzi_rust::BoneChannel::X, None)
            .unwrap();
        actor.seek(0.).unwrap();
        assert_eq!(actor.worlds()[0].origin[0], 2.);
    }
    assert!(s
        .edit("Feedback", |c| c.edit_warp_binding(
            &id(7),
            MeshBindingEdit::Bind { bones: vec![id(6)] },
            &Default::default(),
            Default::default(),
            &Default::default()
        ))
        .is_err());
}

#[test]
#[ignore = "generate the editable A1 and A2 examples with --anchors first"]
fn surface_example_physics_replay() {
    let root = std::path::PathBuf::from(std::env::var_os("ZIPZI_ANCHOR_EXAMPLES").unwrap());
    for case in ["A1", "A2"] {
        for mode in ["Point", "Tangent"] {
            let tmp = tempfile::tempdir().unwrap();
            let source =
                Model::open(&root.join(case).join(format!("{mode}.zipzi")), tmp.path()).unwrap();
            let doc = source.document();
            let model = source.compile(&Default::default()).unwrap();
            let package = source.bake(&Default::default()).unwrap();
            let game = GameModel::from_bytes(&package.bytes).unwrap();
            let mut player = game.model.timeline();
            let mut sdk = model.timeline();
            let mut preview = MotionPreview::new(doc);
            let param = &doc.parameter_by_runtime_id("AngleX").unwrap().id;
            let mut replay = vec![];
            for f in 0..=60 {
                let t = f as f64 / 60.;
                let v = (30 - (30 - f as i32).abs()) as f32;
                preview
                    .schedule_parameter_input(param, t as f32, v)
                    .unwrap();
                sdk.schedule_parameter_input(t, param, v).unwrap();
                player.schedule_parameter_input(t, param, v).unwrap();
                preview
                    .advance_to_with_progress(t as f32, |_, _| true)
                    .unwrap();
                let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
                let full = preview.evaluate_observation(Some(&mut pose), None).unwrap();
                let a = sdk.advance_to(t).unwrap();
                let b = player.advance_to(t).unwrap();
                assert_eq!(a.positions(), b.positions());
                for d in a.draws() {
                    assert_eq!(
                        d.positions,
                        full.drawables
                            .iter()
                            .find(|m| m.id == d.id)
                            .unwrap()
                            .positions
                    );
                }
                if f == 24 {
                    replay = a.positions().to_vec();
                }
                assert_eq!(pose.worlds, sdk.worlds(), "{case}/{mode}/{f}");
            }
            for engine in [&mut sdk, &mut player] {
                engine.seek(0.).unwrap();
                assert_eq!(engine.advance_to(0.4).unwrap().positions(), replay);
            }
        }
    }
}

#[test]
fn isolated_pivot_and_lattice_use_their_own_samples_in_snapshot_and_package() {
    use zipzi_core::{
        function::{FunctionEdit, WARP_POINTS},
        skeleton::{Bone, BoneLocal},
        Appearance, BindingAxis, BindingAxisEditing, SceneBinding, SceneTrack, ShapeSamples,
        SpaceParentId, Transform, WarpShape,
    };
    let mut b = document().builder();
    let warp = Transform {
        id: id(11),
        runtime_id: "Lattice".into(),
        ..Default::default()
    };
    let samples = ShapeSamples::warp(
        id(11),
        1,
        1,
        [0., 1.].map(|v| {
            let mut positions = warp.warp.points.clone();
            for p in &mut positions {
                p.x += v * 3.;
            }
            (
                WarpShape {
                    positions,
                    bezier: None,
                },
                Appearance {
                    opacity: 1. - v * 0.5,
                    ..Default::default()
                },
            )
        }),
    );
    b.create_transform(warp).unwrap();
    b.create_bone(
        None,
        Bone {
            id: id(12),
            runtime_id: "Pivot".into(),
            parent_id: SpaceParentId::warp(id(11)),
            ..Default::default()
        },
    )
    .unwrap();
    let poses = [0., 1.].map(|v| BoneLocal {
        x: v * 0.5,
        y: 0.5,
        rotation: 90. * v as f32,
        ..Default::default()
    });
    for (n, values) in [
        (13, samples),
        (14, ShapeSamples::uniform_bone(id(12), &poses)),
    ] {
        b.create_scene_binding(SceneBinding {
            id: id(n),
            axes: vec![BindingAxis::new(id(2), vec![0., 1.])],
            track: SceneTrack::Properties(values),
        })
        .unwrap();
    }
    let original = b.freeze().unwrap().state;
    let mut split = original.builder();
    split
        .edit_function_batch(
            [(13, WARP_POINTS), (13, "opacity"), (14, "x")]
                .map(|(n, p)| FunctionEdit::IsolateColumn {
                    application: format!("{}/{p}", id(n)),
                })
                .into(),
        )
        .unwrap();
    let doc = split.freeze().unwrap().state;
    assert_eq!(doc.scene_binding_ids(&id(11)).len(), 3);
    doc.check_flat_export(Some("character")).unwrap();
    let snapshot = Snapshot::new(doc.clone(), Default::default()).unwrap();
    let baked = Model::from_snapshot(&snapshot)
        .bake(&Default::default())
        .unwrap();
    let game = GameModel::from_bytes(&baked.bytes).unwrap();
    for model in [snapshot.compile_playback().unwrap(), game.model] {
        let mut actor = model.instance();
        for v in [0., 0.25, 0.5, 1., 0.75, 0.] {
            let params = [(id(2), v)].into();
            let mut expected = zipzi_core::DrawableFrame::default();
            zipzi_core::evaluate_frame(&original, &params, &mut expected)
                .into_result()
                .unwrap();
            let mut actual = zipzi_core::DrawableFrame::default();
            zipzi_core::evaluate_frame(&doc, &params, &mut actual)
                .into_result()
                .unwrap();
            assert_eq!(actual.bones, expected.bones);
            assert_eq!(actual.deformers, expected.deformers);
            actor.set_parameter(&id(2), Some(v)).unwrap();
            actor.seek(0.).unwrap();
            assert_eq!(actor.worlds()[0].origin, expected.bones[0].origin);
            assert_eq!(actor.worlds()[0].x_axis, expected.bones[0].x_axis);
        }
    }
}

#[path = "shared_kernel/property_tables.rs"]
mod property_tables;
