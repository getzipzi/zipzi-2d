//! Release-writer fixtures. Exercise both the first projection and the saved graph.
use super::*;
use zipzi_project::codec::CURRENT_DOCUMENT_VERSION;

const ANGLE: &[u8] =
    include_bytes!("../../../../fixtures/function/legacy/v53/angle-auto_smooth.zipzi");
const CLIP: &str = "316162b5-e55d-47af-b48d-602e6dda553e";
const TRACK: &str = "5555c5aa-c22f-41af-b6db-5e907969025f";

fn sample(name: &str) -> Vec<u8> {
    fs::read(format!(
        "{}/../../fixtures/function/legacy/v53/{name}.zipzi",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn upgrade(bytes: &[u8]) -> (DocumentState, Value) {
    let opened = load_native_with_resources(bytes).unwrap();
    assert_eq!(opened.document_version, 53);
    let saved = native_bytes_with_resources(&opened.document, &opened.resources);
    let reopened = load_native_with_resources(&saved).unwrap();
    assert_eq!(reopened.document_version, CURRENT_DOCUMENT_VERSION);
    assert_eq!(
        opened.document.function_data().unwrap(),
        reopened.document.function_data().unwrap()
    );
    assert_eq!(opened.document.rig(), reopened.document.rig());
    (reopened.document, project_json(&saved)["document"].take())
}

#[test]
fn anchors_resolve_the_transform_kind() {
    let bytes = sample("anchor-rotation");
    let mut wire = project_json(&bytes);
    for (index, kind) in [(0, "bone"), (1, "warp")] {
        let target = wire["document"]["scene"]["transforms"][index]["id"].clone();
        wire["document"]["scene"]["skeletal"]["bones"][0]["bone"]["surface_anchor"]
            ["transform_id"] = target.clone();
        let (_, doc) = upgrade(&replace_project_json(&bytes, &wire));
        let anchor = &doc["scene"]["skeletal"]["bones"][0]["bone"]["surface_anchor"];
        assert_eq!(anchor["source"], json!({"kind":kind,"value":target}));
        assert_eq!(anchor["orient"], true);
    }
}

#[test]
fn motion_interpolation_uses_clip_fps_and_preserves_call_properties() {
    let leaf = format!("timeline/{TRACK}");
    for (kind, frames, fps, time, want) in [
        ("auto_smooth", 1, 30., 0.5, 15.),
        ("inverse_stepped", 1, 30., 0.5, 20.),
        ("linear", 2, 30., 0.05, 10.),
        ("linear", 2, 60., 0.05, 10. + 10. / 30.),
    ] {
        let mut wire = project_json(ANGLE);
        let d = &mut wire["document"];
        let defs = &mut d["function_graph"]["functions"];
        defs[format!("motion/{CLIP}")]["inputs"][0]["domain"]["fps"] = json!(fps);
        let seg = &mut defs[&leaf]["segments"][0];
        seg["curve"]["kind"] = json!(kind);
        if frames > 1 {
            seg["frame_step"] = json!({"kind":"every_frames","frames":frames});
        }
        let props = &mut d["motion_properties"][CLIP]["track_properties"][TRACK];
        props["fade_in"] = json!(0.25);
        props["fade_out"] = json!(0.5);
        props["extensions"] = json!({"kept":true});
        let (state, saved) = upgrade(&replace_project_json(ANGLE, &wire));
        assert_eq!(
            saved["function_graph"]["functions"][&leaf],
            wire["document"]["function_graph"]["functions"][&leaf]
        );
        assert_eq!(
            saved["motion_properties"][CLIP]["track_properties"],
            wire["document"]["motion_properties"][CLIP]["track_properties"]
        );
        let bound = zipzi_animation::skeletal::SkeletalClip::bind_motion(&state, CLIP).unwrap();
        let actual = bound.sample(time).unwrap().locals[0].rotation;
        assert!(
            (actual - 25. - want).abs() < 1e-4,
            "{kind} at {fps}: {actual}"
        );
    }
}

#[test]
fn editing_a_shared_bone_curve_keeps_local_key_ids_and_one_definition() {
    let bytes = sample("shared-angle");
    let opened = load_native_with_resources(&bytes).unwrap();
    let state = &opened.document;
    let motion = "30000000-0000-4000-8000-000000000099";
    let track = "ef5c3417-5f5c-4028-bbc5-528af14cf994";
    let peer = "52011fd9-93bd-4e7b-8f53-43ba4bbb47dd";
    let before = project_json(&bytes);
    let aliases =
        &before["document"]["motion_properties"][motion]["track_properties"][track]["key_aliases"];
    assert!(state.has_shared_motion_curves());
    assert_eq!(state.motion_curve_peer(track), Some(peer));
    let mut edited = state.motion(motion).unwrap().clone();
    let local =
        &mut std::sync::Arc::make_mut(&mut edited.skeletal.as_mut().unwrap().channels).scalars[0];
    assert_eq!(
        local.initial_key_id,
        aliases["fb363160-23dd-4658-95d0-297a8769cdab"]
    );
    assert_eq!(
        local.curve.segments[0].end.id,
        aliases["ebd1b919-d143-4a6e-a952-c74c89806639"]
    );
    std::sync::Arc::make_mut(&mut local.curve.segments)[0]
        .end
        .value = 7.;
    let edited = prepare(state, |b| b.replace_motion(edited));
    let saved = native_bytes_with_resources(&edited, &opened.resources);
    let loaded = load_native(&saved).unwrap();
    assert_eq!(loaded.motion_curve_peer(peer), Some(track));
    assert_eq!(
        &project_json(&saved)["document"]["motion_properties"][motion]["track_properties"][track]
            ["key_aliases"],
        aliases
    );
    for id in loaded.motion_order() {
        let track = &loaded
            .motion(id)
            .unwrap()
            .skeletal
            .as_ref()
            .unwrap()
            .channels
            .scalars[0];
        assert_eq!(track.curve.segments[0].end.value, 7.);
    }
    let detached = prepare(&loaded, |b| b.link_motion_curve(motion, track, None));
    assert!(!detached.has_shared_motion_curves());
    assert_eq!(detached.motion(motion), loaded.motion(motion));
}

#[test]
fn converts_template_targets_and_unused_shape_definitions() {
    for (name, expected) in [
        ("dormant-scale", vec!["ScaleX", "ScaleY"]),
        ("dormant-opacity-warp", vec!["opacity"]),
    ] {
        let (_, doc) = upgrade(&sample(name));
        let apps = doc["function_catalog"]["dormant"]["applications"]
            .as_array()
            .unwrap();
        assert_eq!(
            apps.iter()
                .map(|a| a["target"]["key"]["channel"].as_str().unwrap())
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            apps[0]["target"]["key"]["kind"],
            if name == "dormant-scale" {
                "bone"
            } else {
                "warp_appearance"
            }
        );
    }
    let bytes = sample("warp-grid-unused");
    let mut empty = project_json(&bytes);
    let table = &mut empty["document"]["function_graph"]["functions"]["custom-grid"]["table"];
    table["axes"][0]["unassigned"] = json!(true);
    table["rows"] = json!([]);
    let (_, doc) = upgrade(&replace_project_json(&bytes, &empty));
    let grid = &doc["function_graph"]["functions"]["custom-grid"];
    assert_eq!(grid["axes"][0]["unassigned"], true);
    assert_eq!(grid["outputs"]["points"]["values"], json!([]));

    for name in ["rotation-grid-unused", "warp-grid-unused"] {
        let bytes = sample(name);
        let (_, doc) = upgrade(&bytes);
        let def = &doc["function_graph"]["functions"]["custom-grid"];
        assert_eq!(def["kind"], "table");
        let old = project_json(&bytes);
        let rows = &old["document"]["function_graph"]["functions"]["custom-grid"]["table"]["rows"];
        let columns = def["outputs"].as_object().unwrap();
        if name.starts_with("warp") {
            let points = columns
                .values()
                .find(|c| c["kind"] == "warp_points")
                .unwrap();
            assert_eq!(points["rows"], 1);
            assert_eq!(points["columns"], 1);
            assert_eq!(points["values"][1]["positions"], rows[1]["positions"]);
        } else {
            assert_eq!(
                columns["scale_x"]["values"][0],
                rows[0]["rotation"]["scale"]
            );
        }
    }
}

#[test]
fn scale_expansion_never_overwrites_ports_or_applications() {
    let bytes = sample("char-collision");
    let mut wire = project_json(&bytes);
    let graph = &mut wire["document"]["function_graph"];
    let mut second = graph["instances"]["character"]["applications"][0].clone();
    second["id"] = json!("apply/scale_y");
    second["output_id"] = json!("out/scale_y");
    second["target"]["key"]["kind"] = json!("deformer_appearance");
    second["target"]["key"]["channel"] = json!("opacity");
    second["target"]["contribution"] = json!("offset");
    graph["instances"]["character"]["applications"]
        .as_array_mut()
        .unwrap()
        .push(second);
    let (_, doc) = upgrade(&replace_project_json(&bytes, &wire));
    let graph = &doc["function_graph"];
    let apps = graph["instances"]["character"]["applications"]
        .as_array()
        .unwrap();
    assert_eq!(apps.len(), 3);
    let y = apps
        .iter()
        .find(|a| a["target"]["key"]["channel"] == "ScaleY")
        .unwrap();
    assert_ne!(y["id"], "apply/scale_y");
    assert_ne!(y["output_id"], "out/scale_y");
    assert_eq!(
        graph["functions"]["character"]["outputs"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn reflection_is_never_silently_discarded() {
    for name in ["char-reflect_x", "reflect-zero"] {
        assert_eq!(
            load_native(&sample(name)).err().unwrap().code,
            "UNSUPPORTED_FEATURE"
        );
    }
    let bytes = include_bytes!("../../../../fixtures/function/legacy/rotated-warp-v54.zipzi");
    for path in ["/setup", "/original_shape/snapshot/shape/pose"] {
        for field in ["reflect_x", "reflect_y"] {
            let mut wire = project_json(bytes);
            let bone = &mut wire["document"]["scene"]["skeletal"]["bones"][0]["bone"];
            bone.pointer_mut(path).unwrap()[field] = json!(true);
            assert_eq!(
                load_native(&replace_project_json(bytes, &wire))
                    .err()
                    .unwrap()
                    .code,
                "INVALID_PROJECT"
            );
        }
    }
}

#[test]
fn uniform_scale_inherits_the_source_fade_in_both_players() {
    use zipzi_animation::playback::{model_input, Activation};
    let (state, _) = upgrade(&sample("scale-fade_in"));
    let mut preview = zipzi_animation::MotionPreview::new(&state);
    preview.set_motion_fades_enabled(true);
    preview.schedule_motion(CLIP, 0.).unwrap();
    let model = model_input(&state).unwrap().prepare().unwrap();
    let mut player = model.timeline();
    player
        .schedule(0., Activation::new(model.motion(CLIP).unwrap()))
        .unwrap();
    for time in [0., 0.1, 0.25] {
        preview.seek(time).unwrap();
        let frame = preview.evaluate_drawables().unwrap();
        player.advance_to(time.into()).unwrap();
        let bone = &frame.bones[0];
        let world = &player.worlds()[0];
        // Scheduled activation begins on the first tick after the start.
        let elapsed = f64::from(preview.snapshot().motion_positions[0].local_time);
        let weight = 0.5 - 0.5 * (std::f64::consts::PI * (elapsed / 0.2).min(1.)).cos();
        let expected = 1. + weight * (9. + elapsed * 10.);
        for axis in [bone.x_axis, bone.y_axis, world.x_axis, world.y_axis] {
            assert!(
                (axis[0].hypot(axis[1]) - expected).abs() < 1e-4,
                "{time}: {axis:?}"
            );
        }
    }
}

#[test]
fn reusing_channel_buffers_at_another_fps_recompiles_frame_steps() {
    use zipzi_animation::playback::ScalarPlan;
    let mut wire = project_json(ANGLE);
    let segment = &mut wire["document"]["function_graph"]["functions"][format!("timeline/{TRACK}")]
        ["segments"][0];
    segment["curve"] = json!({"kind":"linear"});
    segment["frame_step"] = json!({"kind":"every_frames","frames":2});
    let state = load_native(&replace_project_json(ANGLE, &wire)).unwrap();
    let rig = state.prepared_rig().unwrap().unwrap().binding();
    let channels = &state
        .motion(CLIP)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels;
    let bind = |fps| ScalarPlan::for_clip(Some(rig), CLIP, channels, fps).unwrap();
    let sample = |plan: &ScalarPlan| plan.samples(0.05, false, |_| true).next().unwrap().3;
    let original = bind(30.);
    let updated = bind(60.);
    assert_eq!(sample(&original), 10.);
    assert!((sample(&updated) - (10. + 10. / 30.)).abs() < 1e-5);
}

#[test]
fn catalog_and_instance_reuse_scale_outputs_and_retain_metadata_after_edit() {
    let bytes = sample("scale-fade_in");
    let mut wire = project_json(&bytes);
    let doc = &mut wire["document"];
    let root = format!("motion/{CLIP}");
    doc["function_catalog"][&root] = json!({"name":"scale","applications":doc["function_graph"]["instances"][CLIP]["applications"]});
    let input = replace_project_json(&bytes, &wire);
    let opened = load_native_with_resources(&input).unwrap();
    let mut clip = opened.document.motion(CLIP).unwrap().clone();
    std::sync::Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels).scalars[0]
        .curve
        .initial
        .value = 8.;
    let edited = prepare(&opened.document, |b| b.replace_motion(clip));
    let saved = native_bytes_with_resources(&edited, &opened.resources);
    let result = project_json(&saved);
    let d = &result["document"];
    assert_eq!(
        d["motion_properties"][CLIP]["track_properties"][TRACK]["fade_in"],
        json!(0.2)
    );
    assert_eq!(
        d["function_graph"]["functions"][&root]["outputs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        d["function_graph"]["instances"][CLIP]["applications"],
        d["function_catalog"][&root]["applications"]
    );
    let reopened = load_native(&saved).unwrap();
    assert_eq!(
        edited.function_data().unwrap(),
        reopened.function_data().unwrap()
    );
    assert_eq!(result["format_version"], 54);
}

#[test]
fn rotation_appearance_preserves_inverse_steps_and_key_aliases() {
    let mut wire = project_json(ANGLE);
    let d = &mut wire["document"];
    let key = &mut d["function_graph"]["instances"][CLIP]["applications"][0]["target"]["key"];
    key["kind"] = json!("deformer_appearance");
    key["channel"] = json!("opacity");
    let curve = &mut d["function_graph"]["functions"][format!("timeline/{TRACK}")];
    let initial = curve["initial"]["id"].as_str().unwrap().to_owned();
    let alias = "bbbbbbbb-0000-4000-8000-000000000001";
    curve["initial"]["value"] = json!(0.);
    curve["segments"][0]["end"]["value"] = json!(-0.5);
    curve["segments"][0]["curve"] = json!({"kind":"inverse_stepped"});
    d["motion_properties"][CLIP]["track_properties"][TRACK]["key_aliases"] =
        json!({(initial):alias});
    let (state, _) = upgrade(&replace_project_json(ANGLE, &wire));
    let clip = state.motion(CLIP).unwrap();
    assert_eq!(
        clip.skeletal.as_ref().unwrap().channels.scalars[0].initial_key_id,
        alias
    );
    let mut preview = zipzi_animation::MotionEditingPreview::new(&state);
    preview.sample(Some(CLIP), 0.5).unwrap();
    assert_eq!(
        preview.evaluate_drawables().unwrap().bones[0]
            .appearance
            .opacity,
        0.5
    );
}
