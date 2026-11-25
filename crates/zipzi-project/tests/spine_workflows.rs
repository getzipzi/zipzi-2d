use std::{fs, path::Path};

use serde_json::{json, Value};
use zipzi_animation::{MotionEditingPreview, MotionPreview};
use zipzi_core::{
    document::{MotionContainer, MotionEdit},
    state::DocumentState,
};
use zipzi_project::{
    ImportedProject, ProjectImporter, ProjectIo, ResourceStore, TransferFormat, TransferSnapshot,
};

fn import_actor(dir: &Path) -> ImportedProject {
    let importer = ProjectImporter::default();
    let pixels = vec![128, 32, 0, 128, 0, 0, 0, 0, 100, 90, 80, 255];
    let png = importer
        .resources
        .prepare_rgba(3, 1, pixels.into())
        .unwrap()
        .read_asset()
        .unwrap()
        .bytes;
    for name in ["pma.png", "straight.png"] {
        fs::write(dir.join(name), &png).unwrap();
    }
    fs::write(
        dir.join("actor.atlas"),
        "pma.png\npma: true\ntile\nbounds: 0,0,1,1\n\nstraight.png\ntile2\nbounds: 0,0,1,1",
    )
    .unwrap();
    let actor = json!({
        "skeleton":{"spine":"4.3.0"}, "bones":[{"name":"root"},{"name":"child","parent":"root"}],
        "slots":[{"name":"sprite","bone":"child","attachment":"tile"}],
        "skins":[{"name":"default","attachments":{"sprite":{"tile":{"width":2,"height":2}}}}],
        "constraints":[{"name":"lag","type":"physics","bone":"child","x":1}],
        "events":{"first":{"audio":"sounds/tap.ogg","volume":0.5},"second":{}},
        "animations":{"move":{"bones":{"root":{"translatex":[{},{"time":1,"value":20}]}},
            "events":[{"time":0.25,"name":"first","balance":-0.25},{"time":0.5,"name":"second"}]}}
    });
    let path = dir.join("actor.json");
    fs::write(&path, actor.to_string()).unwrap();
    importer.import_spine(&path).unwrap()
}

#[test]
fn straight_and_premultiplied_pages_roundtrip_independently() {
    let dir = tempfile::tempdir().unwrap();
    let actor = import_actor(dir.path());
    let io = ProjectIo::new(dir.path(), ResourceStore::default());
    let path = dir.path().join("actor.zipzi");
    io.save(&actor.document, &actor.resources, &path, None, || true)
        .unwrap();
    let loaded = io.load(&path, || true).unwrap();
    let rig = loaded.document.rig().unwrap();
    let (_, clip) = rig
        .clip_for_motion(&loaded.document.motion_order()[0])
        .unwrap();
    assert_eq!(clip.events[0].audio.as_deref(), Some("sounds/tap.ogg"));
    assert_eq!(clip.events[0].volume, Some(0.5));
    assert_eq!(clip.events[0].balance, Some(-0.25));

    for (document, resources) in [
        (&actor.document, &actor.resources),
        (&loaded.document, &loaded.resources),
    ] {
        assert_eq!(document.asset_order().len(), 2);
        for id in document.asset_order() {
            let asset = document.asset(id).unwrap();
            let expected = match asset.name.as_str() {
                "pma.png" => [255, 64, 0, 128],
                "straight.png" => [128, 32, 0, 128],
                _ => panic!("unexpected page"),
            };
            let pixels = resources.read_texture(asset).unwrap().rgba;
            assert_eq!(pixels[..4], expected);
            assert_eq!(pixels[4..], [0, 0, 0, 0, 100, 90, 80, 255]);
        }
    }
}

#[test]
fn native_motion_copy_keeps_its_pose_after_reopen_and_source_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let actor = import_actor(dir.path());
    let mut edit = actor.document.builder();
    let source = actor.document.motion_order()[0].clone();
    let copy = uuid::Uuid::new_v4().to_string();
    edit.edit_motion(MotionEdit::DuplicateClip {
        source: source.clone(),
        id: copy.clone(),
        name: "copy".into(),
        registration_id: uuid::Uuid::new_v4().to_string(),
        destination: MotionContainer::Root,
    })
    .unwrap();
    let document = edit.freeze().unwrap().state;
    let io = ProjectIo::new(dir.path(), ResourceStore::default());
    let path = dir.path().join("copy.zipzi");
    io.save(&document, &actor.resources, &path, None, || true)
        .unwrap();
    let loaded = io.load(&path, || true).unwrap();
    let document = &loaded.document;
    let mut preview = MotionEditingPreview::new(document);
    let mut pose = |id: &str, time| {
        preview.sample(Some(id), time).unwrap();
        preview.evaluate_drawables().unwrap().drawables[0]
            .positions
            .clone()
    };
    let animated = pose(&source, 0.5);
    assert_ne!(pose(&source, 0.), animated);
    assert_eq!(pose(&copy, 0.5), animated);
    for id in [&source, &copy] {
        let error = zipzi_project::export_motion3(document, id).unwrap_err();
        assert_eq!(error.code, "SKELETAL_MOTION_NOT_REPRESENTABLE");
        assert!(error.message.contains(&document.motion(id).unwrap().name));
    }
    let mut edit = document.builder();
    edit.edit_motion(MotionEdit::DeleteClip { id: source })
        .unwrap();
    let after = edit.freeze().unwrap().state;
    assert_eq!(after.rig().unwrap().clips.len(), 1);
    let mut preview = MotionEditingPreview::new(&after);
    preview.sample(Some(&copy), 0.5).unwrap();
    assert_eq!(
        preview.evaluate_drawables().unwrap().drawables[0].positions,
        animated
    );
}

#[test]
fn cubism_exports_reject_bone_local_geometry_without_slots() {
    use zipzi_core::{
        skeleton::Rig, state::OwnedDocument, Transform, TransformData, Vec2, WarpTransform,
    };
    let dir = tempfile::tempdir().unwrap();
    let actor = import_actor(dir.path());
    let source = &actor.document;
    let rig = source.rig().unwrap();
    let bone = &rig.bones[0].id;
    for warp in [false, true] {
        let mut mesh = source.mesh(&source.mesh_order()[0]).unwrap().clone();
        let mut input = OwnedDocument {
            id: source.id().to_owned(),
            rig: Some(Rig::new(
                rig.id.clone(),
                rig.part_id.clone(),
                rig.bones.clone(),
            )),
            parts: vec![source.part(rig.part_id.as_str()).unwrap().clone()],
            assets: source
                .asset_order()
                .iter()
                .map(|id| source.asset(id).unwrap().clone())
                .collect(),
            ..Default::default()
        };
        let object = if warp {
            let id = uuid::Uuid::new_v4().to_string();
            input.transforms.push(Transform {
                id: id.clone(),
                runtime_id: "Warp".into(),
                part_id: Some(rig.part_id.clone()),
                parent_id: Some(bone.clone().into()),
                data: TransformData::Warp(WarpTransform {
                    rows: 1,
                    columns: 1,
                    quad: false,
                    bezier: None,
                    points: vec![
                        Vec2::new(0., 0.),
                        Vec2::new(1., 0.),
                        Vec2::new(0., 1.),
                        Vec2::new(1., 1.),
                    ],
                }),
                ..Default::default()
            });
            mesh.deformer_id = id.clone();
            id
        } else {
            mesh.deformer_id = bone.clone();
            mesh.id.clone()
        };
        input.meshes.push(mesh);
        let doc = DocumentState::from_owned(input).unwrap();
        let err = zipzi_moc3::encode_moc3(&doc).unwrap_err();
        assert_eq!(err.code, "SKELETAL_MODEL_NOT_REPRESENTABLE");
        assert!(err.message.contains(&object));
        let opts = zipzi_cmo3::Cmo3Options {
            loss_policy: zipzi_cmo3::LossPolicy::Allow,
            ..Default::default()
        };
        let err = zipzi_cmo3::encode_cmo3(
            &doc,
            &|_: &zipzi_core::state::AssetRecord| unreachable!(),
            &opts,
        )
        .unwrap_err();
        let zipzi_cmo3::Cmo3Error::Unsupported(report) = err else {
            panic!("{err}")
        };
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "BONE_PARENT_NOT_REPRESENTABLE" && d.object_id == object));
    }
}

#[test]
fn cubism_exports_report_rig_losses_and_allow_independent_motion3_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let actor = import_actor(dir.path());
    let document = &actor.document;
    let source = &document.motion_order()[0];
    assert_eq!(
        zipzi_moc3::encode_moc3(document).unwrap_err().code,
        "SKELETAL_MODEL_NOT_REPRESENTABLE"
    );
    let dest = dir.path().join("package");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("sentinel"), b"keep").unwrap();
    let error = TransferSnapshot::new(document.clone(), actor.resources.clone(), vec![])
        .unwrap()
        .publish(TransferFormat::Runtime, &dest)
        .unwrap_err();
    assert_eq!(error.code, "SKELETAL_MOTION_NOT_REPRESENTABLE");
    assert_eq!(fs::read(dest.join("sentinel")).unwrap(), b"keep");
    assert_eq!(fs::read_dir(dest).unwrap().count(), 1);
    let losses = zipzi_cmo3::inspect_export(document).unwrap();
    assert!(losses
        .diagnostics
        .iter()
        .any(|d| d.code == "SKELETAL_MODEL_NOT_REPRESENTABLE"));
    let losses = zipzi_cmo3::inspect_can3(document).unwrap();
    assert!(losses
        .diagnostics
        .iter()
        .any(|d| d.code == "SKELETAL_MOTION_NOT_REPRESENTABLE" && &d.object_id == source));

    let mut ordinary: Value = serde_json::from_str(include_str!(
        "../../../fixtures/animation_cpu/typed.motion3.json"
    ))
    .unwrap();
    ordinary["Curves"][0]["Target"] = json!("PartOpacity");
    ordinary["Curves"][0]["Id"] = json!("Skeleton");
    let id = uuid::Uuid::new_v4().to_string();
    let mixed = zipzi_project::import_motion3(document, &id, "opacity", &ordinary.to_string())
        .unwrap()
        .candidate;
    let output: Value =
        serde_json::from_str(&zipzi_project::export_motion3(&mixed, &id).unwrap()).unwrap();
    assert_eq!(output["Meta"]["CurveCount"], 1);
    assert_eq!(output["Curves"][0]["Target"], "PartOpacity");
    assert_eq!(output["Curves"][0]["Id"], "Skeleton");
    let segments = |json: &Value| {
        serde_json::from_value::<Vec<f32>>(json["Curves"][0]["Segments"].clone()).unwrap()
    };
    assert_eq!(segments(&output), segments(&ordinary));

    let mut edit = mixed.builder();
    edit.edit_motion(MotionEdit::DeleteClip { id: source.clone() })
        .unwrap();
    let setup_only = edit.freeze().unwrap().state;
    let error = zipzi_project::build_export_plan(&setup_only, &actor.resources).unwrap_err();
    assert_eq!(error.code, "SKELETAL_MODEL_NOT_REPRESENTABLE");
}

fn preview(document: &DocumentState) -> MotionPreview {
    let mut preview = MotionPreview::new(document);
    preview
        .schedule_motion(&document.motion_order()[0], 0.)
        .unwrap();
    preview
}

#[test]
fn multi_step_advance_returns_every_event_once_and_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let actor = import_actor(dir.path());
    let mut coarse = preview(&actor.document);
    let events = coarse.advance(0.5).unwrap().fired_events.clone();
    assert_eq!(
        events.iter().map(|e| e.value.as_str()).collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert!(coarse.advance(0.25).unwrap().fired_events.is_empty());
    let mut fine = preview(&actor.document);
    fine.advance(0.).unwrap();
    let mut expected = Vec::new();
    for step in 1..=30 {
        let dt = step as f32 / 60. - fine.snapshot().time;
        expected.extend_from_slice(&fine.advance(dt).unwrap().fired_events);
    }
    assert_eq!(events, expected);
}

#[test]
fn physics_bypass_restores_fk_and_reenabling_replays_the_spring() {
    let dir = tempfile::tempdir().unwrap();
    let actor = import_actor(dir.path());
    let mut preview = preview(&actor.document);
    let mut sample = |enabled| {
        preview.set_physics_enabled(enabled);
        preview.advance(0.5).unwrap();
        preview.evaluate_drawables().unwrap().drawables[0].positions[0].x
    };
    let spring = sample(true);
    let bypassed = sample(false);
    assert!((bypassed - 9.).abs() < 0.0001);
    assert!((spring - bypassed).abs() > 0.1);
    assert_eq!(spring, sample(true));
}
