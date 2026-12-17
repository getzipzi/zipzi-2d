//! Official 4.3.75 beta originals. Pin the JSON and binary observations separately.
//! See docs/plans/spine-slider-constraint.md for the independent runtime probe.
use super::*;
use zipzi_animation::skeletal::SkeletalClip;
use zipzi_core::{
    evaluation::EvaluatedRigPose, skeleton::ConstraintChannel, DrawableFrame, FrameEvaluator,
};

fn observe(doc: &DocumentState, binary: bool) {
    let rig = doc.rig().unwrap();
    let bone = |name: &str| rig.bones.iter().position(|b| b.name == name).unwrap();
    let slot = |name: &str| rig.slots.iter().position(|s| s.name == name).unwrap();
    let mut evaluator = FrameEvaluator::default();
    let mut frame = DrawableFrame::default();
    let mut pose = EvaluatedRigPose {
        constraint_trace: Some(vec![]),
        function_trace: Some(Default::default()),
        ..Default::default()
    };
    let probes = [
        (
            "idle-rotating",
            0.,
            1.,
            0.928282,
            1.,
            if binary { 0 } else { 6 },
        ),
        ("idle-rotating", 0.25, 1., 0.659236, 0.669630, 0),
        ("idle-rotating", 0.5, 1., -0.000047, 0.200951, 4),
        ("idle-rotating", 1., 1., -0.929616, 0., 0),
        ("disappear", 1. / 3., 0.5, -0.569030, 0.289050, 0),
        ("idle-still", 0., 0., 1., 1., -1),
    ];
    let mut mismatches = vec![];
    for &(name, t, mix, a, alpha, seq) in probes.iter().chain(probes.iter().rev()) {
        let id = doc
            .motion_order()
            .iter()
            .find(|id| doc.motion(id).unwrap().name == name)
            .unwrap();
        let clip = SkeletalClip::bind_motion(doc, id).unwrap();
        let input = clip.sample(t).unwrap();
        let status = evaluator.evaluate_rig_with_pose(
            doc,
            &Default::default(),
            input.pose(None),
            &mut frame,
            &mut pose,
        );
        assert!(status.is_ok(), "{status:?}");
        let selected = |i: usize| &rig.slots[i].members[frame.slot_members[i].unwrap()];
        let drawable = |i: usize| {
            frame
                .drawables
                .iter()
                .find(|d| d.id == selected(i).target_id())
                .unwrap()
        };
        let actual_alpha = drawable(slot("top-shine")).opacity;
        let actual_a = pose.worlds[bone("middle-rotation")].x_axis[0];
        let i = slot("shine/lower-side-2-shine");
        let member = selected(i);
        let sequence = member.sequence().unwrap();
        let explicit = pose
            .sequences
            .get(member.timeline_source().unwrap_or(member.target_id()))
            .copied();
        let actual_seq = explicit.map_or(-1, |v| v as i32);
        let image = &sequence.frames[explicit.unwrap_or(sequence.setup)];
        assert_eq!(drawable(i).texture_asset_id, image.asset);
        assert_eq!(&*drawable(i).uvs, image.uvs.as_slice());
        let trace = pose
            .constraint_trace
            .as_ref()
            .unwrap()
            .iter()
            .find(|c| c.kind == "slider");
        let read = |ch| {
            trace
                .and_then(|r| r.channels.iter().find(|c| c.channel == ch))
                .map_or(0., |c| c.value)
        };
        let functions = pose.function_trace.as_ref().unwrap();
        if mix > 0. {
            let s = &functions.sliders[0];
            assert_eq!(
                s.input,
                f64::from(input.locals[bone("diamond-rotation-control")].rotation)
            );
            assert_eq!(s.mapped_time, read(ConstraintChannel::Time));
            assert!(functions.writes.len() > 20);
        } else {
            assert!(functions.writes.is_empty());
        }
        let actual_mix = read(ConstraintChannel::Mix);
        let time = read(ConstraintChannel::Time);
        if (actual_mix - mix).abs() > 1e-4
            || (actual_a - a).abs() > 1e-4
            || (actual_alpha - alpha).abs() > 1e-4
            || actual_seq != seq
        {
            mismatches.push(format!("{name} {t} driver {:?} time {time} mix {actual_mix} a {actual_a} alpha {actual_alpha} seq {actual_seq} expected {mix} {a} {alpha} {seq}",input.locals[bone("diamond-rotation-control")].rotation));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}
fn diamond(ext: &str) {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../third_party/spine-runtimes/examples/diamond/export/diamond-pro.{ext}"
    ));
    let imported = zipzi_project::ProjectImporter::default()
        .import_spine(&source)
        .unwrap();
    let doc = imported.document;
    assert_eq!(doc.mesh_order().len(), 30);
    assert_eq!(doc.motion_order().len(), 8);
    observe(&doc, ext == "skel");
    let issues = zipzi_spine::export::plan(&doc).unwrap_err();
    assert!(issues
        .iter()
        .any(|issue| issue.code == "SPINE_ATTACHMENT_SEQUENCE"));
    let mut bytes = upgrade(&doc, &imported.resources);
    let slider = doc
        .rig()
        .unwrap()
        .constraints
        .iter()
        .find(|c| matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Slider { .. }))
        .unwrap();
    let instance = zipzi_core::function::slider_instance(&slider.id);
    let expected = doc.function_snapshot().unwrap();
    let mut broken = project_json(&bytes);
    let graph = &mut broken["document"]["function_graph"];
    assert_eq!(
        graph["functions"][&instance]["calls"][0]["function_id"],
        expected.instances()[&slider.target].function_id
    );
    graph["functions"][&instance]["calls"][0]["arguments"]["time"] = json!("missing");
    assert_eq!(
        load_native(&replace_project_json(&bytes, &broken))
            .err()
            .unwrap()
            .code,
        "INVALID_SLIDER_CALL"
    );
    for _ in 0..2 {
        let copy = load_native_with_resources(&bytes).unwrap();
        assert_eq!(copy.document_version, CURRENT_DOCUMENT_VERSION);
        assert_eq!(
            expected.graph(),
            copy.document.function_snapshot().unwrap().graph()
        );
        observe(&copy.document, ext == "skel");
        bytes = upgrade(&copy.document, &copy.resources);
    }
}
#[test]
fn diamond_json() {
    diamond("json");
}
#[test]
fn diamond_binary() {
    diamond("skel");
}

#[test]
fn manual_time_requires_v60_and_rejects_duplicate_writers() {
    let bytes = include_bytes!("../../../../fixtures/function_v4/slider-v60.zipzi");
    let doc = load_native_with_resources(bytes).unwrap();
    assert_eq!(doc.document_version, 60);
    verify_function_archive(&doc.document, &doc.resources);
    let mut wire = project_json(bytes);
    for version in 56..=59 {
        wire["format_version"] = json!(version);
        assert_eq!(
            load_native(&replace_project_json(bytes, &wire))
                .unwrap_err()
                .code,
            "PROJECT_VERSION_REQUIRED"
        );
    }
    wire["format_version"] = json!(60);
    let apps = wire["document"]["function_graph"]["instances"]["character"]["applications"]
        .as_array_mut()
        .unwrap();
    let mut duplicate = apps[0].clone();
    duplicate["id"] = json!("second");
    apps.push(duplicate);
    assert_eq!(
        load_native(&replace_project_json(bytes, &wire))
            .unwrap_err()
            .code,
        "BINDING_CONFLICT"
    );
}
