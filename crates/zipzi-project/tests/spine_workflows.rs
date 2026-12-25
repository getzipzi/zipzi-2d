use std::{fs, path::Path};
use zipzi_core::BindingAxisEditing;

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
        "\u{feff}pma.png\npma: true\ntile\nbounds: 0,0,1,1\n\nstraight.png\ntile2\nbounds: 0,0,1,1",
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
fn colliding_texture_names_survive_spine_export_import_and_reexport() {
    use std::collections::BTreeMap;
    use zipzi_core::{
        state::{AssetContent, AssetRecord},
        Mesh, ModelSetup, Vec2,
    };
    use zipzi_project::ResourceView;

    let dir = tempfile::tempdir().unwrap();
    let store = ResourceStore::default();
    let mut resources = ResourceView::default();
    let id = || uuid::Uuid::new_v4().to_string();
    let mut edit = DocumentState::new(id(), ModelSetup::default())
        .unwrap()
        .builder();
    let names = [
        "가".into(),
        "가".into(),
        "a".repeat(64),
        "a".repeat(64),
        "界".repeat(40),
        "界".repeat(40),
    ];
    for (index, name) in names.into_iter().enumerate() {
        let image = store
            .prepare_rgba(1, 1, vec![index as u8, 0, 0, 255].into())
            .unwrap();
        let asset = id();
        edit.create_asset(AssetRecord {
            id: asset.clone(),
            name,
            content: AssetContent::Image {
                resource: image.key(),
                width: 1,
                height: 1,
            },
        })
        .unwrap();
        resources = resources.with_images([image]);
        let triangle = vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)];
        edit.create_mesh(Mesh {
            id: id(),
            name: format!("Mesh{index}"),
            runtime_id: format!("Mesh{index}"),
            texture_asset_id: asset.into(),
            vertex_ids: vec![1, 2, 3],
            base_positions: triangle.clone(),
            uvs: triangle,
            triangles: vec![[1, 2, 3]],
            ..Default::default()
        })
        .unwrap();
    }
    let publish = |snapshot: TransferSnapshot, out: &Path| {
        snapshot.publish(TransferFormat::Spine, out).unwrap();
        fs::read_dir(out.join("images"))
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.file_name(), fs::read(entry.path()).unwrap())
            })
            .collect::<BTreeMap<_, _>>()
    };
    let source = TransferSnapshot::new(edit.freeze().unwrap().state, resources, vec![]).unwrap();
    let out = dir.path().join("first");
    let textures = publish(source, &out);
    assert_eq!(textures.len(), 6);
    let imported = ProjectImporter::default()
        .import_spine(&out.join("skeleton.json"))
        .unwrap();
    let reloaded = TransferSnapshot::new(
        imported.document,
        imported.resources,
        imported.protected_paths,
    )
    .unwrap();
    assert_eq!(publish(reloaded, &dir.path().join("second")), textures);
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
    let motion = loaded
        .document
        .motion(&loaded.document.motion_order()[0])
        .unwrap();
    let event = motion.events[0].skeletal.as_ref().unwrap();
    assert_eq!(event.audio.as_deref(), Some("sounds/tap.ogg"));
    assert_eq!(event.volume, Some(0.5));
    assert_eq!(event.balance, Some(-0.25));

    for (document, resources) in [
        (&actor.document, &actor.resources),
        (&loaded.document, &loaded.resources),
    ] {
        assert_eq!(document.asset_order().len(), 2);
        for id in document.asset_order() {
            let asset = document.asset(id).unwrap();
            let (first, last) = match asset.name.as_str() {
                "tile" => ([255, 64, 0, 128], [0; 4]),
                "straight.png" => ([128, 32, 0, 128], [100, 90, 80, 255]),
                _ => panic!("unexpected image {}", asset.name),
            };
            let pixels = resources.read_texture(asset).unwrap().rgba;
            assert_eq!(pixels[..4], first);
            assert_eq!(pixels[4..8], [0; 4]);
            assert_eq!(pixels[8..], last);
        }
    }
}

#[test]
fn unmarked_spine_38_page_import_uses_runtime_default_or_selected_alpha() {
    use zipzi_project::spine::UnmarkedAtlasAlpha;

    let dir = tempfile::tempdir().unwrap();
    let importer = ProjectImporter::default();
    let raw = [128, 32, 0, 128];
    let tile = importer
        .resources
        .prepare_rgba(1, 1, raw.to_vec().into())
        .unwrap();
    fs::write(
        dir.path().join("tile.png"),
        tile.read_asset().unwrap().bytes,
    )
    .unwrap();
    fs::write(
        dir.path().join("actor.atlas"),
        "tile.png\nsize: 1,1\ntile\nbounds: 0,0,1,1\n",
    )
    .unwrap();
    let path = dir.path().join("actor.json");
    fs::write(
        &path,
        json!({
            "skeleton": {"spine": "3.8.99"}, "bones": [{"name":"root"}],
            "slots": [{"name":"sprite", "bone":"root", "attachment":"tile"}],
            "skins": [{"name":"default", "attachments":{"sprite":{"tile":{"width":1,"height":1}}}}],
        })
        .to_string(),
    )
    .unwrap();

    let default = importer.import_spine(&path).unwrap();
    let straight = importer
        .import_spine_with_atlas_alpha(&path, true, UnmarkedAtlasAlpha::Straight)
        .unwrap();
    assert_eq!(default.document.slot_order().len(), 1);
    assert!(straight.document.slot_order().is_empty());
    for (project, expected) in [(default, [255, 64, 0, 128]), (straight, raw)] {
        let asset = project
            .document
            .asset(&project.document.asset_order()[0])
            .unwrap();
        assert_eq!(
            &*project.resources.read_texture(asset).unwrap().rgba,
            &expected
        );
    }
}

#[test]
fn psd_export_keeps_unselected_attachment_pixels_without_activating_its_mask() {
    let dir = tempfile::tempdir().unwrap();
    let importer = ProjectImporter::default();
    for (name, color) in [("open", [255, 0, 0, 255]), ("closed", [0, 0, 255, 255])] {
        let png = importer
            .resources
            .prepare_rgba(4, 4, color.repeat(16).into())
            .unwrap()
            .read_asset()
            .unwrap();
        fs::write(dir.path().join(format!("{name}.png")), png.bytes).unwrap();
    }
    let source = json!({
        "skeleton":{"spine":"4.3.0","images":"./"}, "bones":[{"name":"root"}],
        "slots":[{"name":"eyes","bone":"root","attachment":"open"}],
        "skins":[{"name":"default","attachments":{"eyes":{
            "open":{"width":4,"height":4}, "closed":{"width":4,"height":4}
        }}}]
    });
    let path = dir.path().join("eyes.json");
    fs::write(&path, source.to_string()).unwrap();
    let actor = importer.import_spine(&path).unwrap();
    let rig = actor.document.rig().unwrap();
    let member = |name| {
        rig.members()
            .find(|m| m.name() == name)
            .unwrap()
            .mesh_id()
            .unwrap()
    };
    let mut open = actor.document.mesh(member("open")).unwrap().clone();
    open.masks = vec![member("closed").to_owned()];
    open.inverted_mask = true;
    let mut builder = actor.document.builder();
    builder.replace_mesh(open).unwrap();
    let path = dir.path().join("eyes.psd");
    TransferSnapshot::new(builder.freeze().unwrap().state, actor.resources, vec![])
        .unwrap()
        .publish(TransferFormat::Psd, &path)
        .unwrap();
    let (artwork, report) = importer.import_psd(&path).unwrap();
    assert_eq!(report.raster_layers, 2);
    for (name, visible, color) in [
        ("open", true, [255, 0, 0, 255]),
        ("closed", false, [0, 0, 255, 255]),
    ] {
        let mesh = artwork
            .document
            .mesh_order()
            .iter()
            .map(|id| artwork.document.mesh(id).unwrap())
            .find(|mesh| mesh.name == name)
            .unwrap();
        assert_eq!(mesh.enabled, visible);
        let asset = artwork
            .document
            .asset(mesh.texture_asset_id.as_str())
            .unwrap();
        let image = artwork.resources.read_texture(asset).unwrap();
        assert!(image.rgba.chunks_exact(4).all(|p| p == color), "{name}");
    }
}

#[test]
fn spine_atlas_crops_shared_meshes_and_sequence_frames() {
    let dir = tempfile::tempdir().unwrap();
    let importer = ProjectImporter::default();
    for (name, color) in [
        ("shared.png", [40, 50, 60, 255]),
        ("frame.png", [120, 130, 140, 255]),
    ] {
        let pixels = color.repeat(16 * 16);
        let png = importer
            .resources
            .prepare_rgba(16, 16, pixels.into())
            .unwrap()
            .read_asset()
            .unwrap()
            .bytes;
        fs::write(dir.path().join(name), png).unwrap();
    }
    fs::write(
        dir.path().join("actor.atlas"),
        "shared.png\nsize: 16,16\ntile\nbounds: 4,4,2,2\nsprite01\nbounds: 9,6,2,4\noffsets: 1,2,5,7\nrotate: 90\nsprite03\nbounds: 0,0,16,16\n\nframe.png\nsize: 16,16\nsprite02\nbounds: 4,4,4,2\nunused\nbounds: 0,0,16,16",
    )
    .unwrap();
    let source = json!({
        "skeleton":{"spine":"4.3.0"}, "bones":[{"name":"root"}],
        "slots":[{"name":"body","bone":"root","attachment":"tile"},
                 {"name":"effect","bone":"root","attachment":"sprite"},
                 {"name":"page","bone":"root","attachment":"sprite03"}],
        "skins":[{"name":"default","attachments":{
            "body":{"tile":{"width":2,"height":2}},
            "page":{"sprite03":{"width":16,"height":16}},
            "effect":{"sprite":{"width":5,"height":7,
                                 "sequence":{"count":3,"start":1,"digits":2}}}
        }}]
    });
    let path = dir.path().join("actor.json");
    fs::write(&path, source.to_string()).unwrap();
    let actor = importer.import_spine(&path).unwrap();
    let io = ProjectIo::new(dir.path(), ResourceStore::default());
    let saved = dir.path().join("actor.zipzi");
    io.save(&actor.document, &actor.resources, &saved, None, || true)
        .unwrap();
    let reopened = io.load(&saved, || true).unwrap();

    for (doc, resources) in [
        (&actor.document, &actor.resources),
        (&reopened.document, &reopened.resources),
    ] {
        let rig = doc.rig().unwrap();
        let sprite = rig.members().find(|a| a.name() == "sprite").unwrap();
        let tile = rig.members().find(|a| a.name() == "tile").unwrap();
        let tile_asset = doc
            .mesh(tile.mesh_id().unwrap())
            .unwrap()
            .texture_asset_id
            .as_str();
        let sprite_mesh = doc.mesh(sprite.mesh_id().unwrap()).unwrap();
        let issues = zipzi_spine::export::plan(doc).unwrap_err();
        assert!(issues
            .iter()
            .any(|issue| issue.code == "SPINE_ATTACHMENT_SEQUENCE"
                && issue.object_id == sprite_mesh.id));
        let sequence = sprite_mesh.sequence.as_ref().unwrap();
        let [setup, alternate, whole] = sequence.frames.as_slice() else {
            panic!("expected three sequence frames");
        };
        assert_eq!(sequence.setup, 0);
        assert_eq!(setup.asset, sprite_mesh.texture_asset_id.as_str());
        assert_eq!(setup.uvs, sprite_mesh.uvs);
        assert_eq!(
            setup.positions.as_deref(),
            Some(sprite_mesh.base_positions.as_slice())
        );
        assert_ne!(setup.positions, alternate.positions);
        let page = rig.members().find(|a| a.name() == "sprite03").unwrap();
        assert_eq!(
            doc.mesh(page.target_id())
                .unwrap()
                .texture_asset_id
                .as_str(),
            whole.asset
        );
        let original = doc.asset(&whole.asset).unwrap();
        assert_eq!(original.name, "shared.png");
        assert_eq!(resources.read_texture(original).unwrap().width, 16);
        assert_eq!(doc.asset_order().len(), 4);
        assert_ne!(tile_asset, setup.asset);
        assert_ne!(setup.asset, alternate.asset);
        for (id, width, color) in [
            (tile_asset, 6, [40, 50, 60, 255]),
            (setup.asset.as_str(), 8, [40, 50, 60, 255]),
            (alternate.asset.as_str(), 8, [120, 130, 140, 255]),
        ] {
            let texture = resources.read_texture(doc.asset(id).unwrap()).unwrap();
            assert_eq!((texture.width, texture.height), (width, 6));
            assert_eq!(&texture.rgba[..4], &[0; 4]);
            // The texel immediately outside the UV rectangle supports edge sampling.
            let offset = (width as usize * 2 + 1) * 4;
            assert_eq!(&texture.rgba[offset..offset + 4], &color);
        }
    }
}

#[test]
fn repeated_spine_transfers_keep_color_and_loop_period_stable_after_quantization() {
    let root = tempfile::tempdir().unwrap();
    let mut actor = import_actor(root.path());
    let mut edit = actor.document.builder();
    let mut mesh = actor
        .document
        .mesh(&actor.document.mesh_order()[0])
        .unwrap()
        .clone();
    mesh.appearance.multiply[0] = 0.5;
    edit.replace_mesh(mesh).unwrap();
    let mut clip = actor
        .document
        .motion(&actor.document.motion_order()[0])
        .unwrap()
        .clone();
    clip.looping = true;
    clip.fps = 24.;
    clip.fade_in = Some(0.25);
    clip.fade_out = Some(0.5);
    let duration = clip.duration;
    let period = duration + 1. / clip.fps;
    edit.replace_motion(clip).unwrap();
    actor.document = edit.freeze().unwrap().state;
    let importer = ProjectImporter::default();

    for generation in 1..=10 {
        let out = root.path().join(format!("round-{generation}"));
        TransferSnapshot::new(actor.document, actor.resources, actor.protected_paths)
            .unwrap()
            .publish(TransferFormat::Spine, &out)
            .unwrap();
        let path = out.join("skeleton.json");
        let skeleton: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let keys = skeleton["animations"]["move"]["bones"]["root"]["translatex"]
            .as_array()
            .unwrap();
        assert_eq!(keys.len(), 3, "generation {generation}");
        assert_eq!(
            keys.last().unwrap()["time"].as_f64().unwrap() as f32,
            period
        );
        let report_path = out.join("export-report.json");
        let bytes = fs::read(&report_path).unwrap();
        let report: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(report["format"], "spine-4.3");
        assert!(report.get("framework_animation_validation").is_none());
        assert!(!out.join("textures").exists());
        if generation == 1 {
            let mut legacy = report.clone();
            let entry = legacy["playback"][0].as_object_mut().unwrap();
            entry.remove("duration");
            entry.remove("fps");
            fs::write(&report_path, legacy.to_string()).unwrap();
            let old = importer.import_spine(&path).unwrap();
            let motion = old
                .document
                .motion(&old.document.motion_order()[0])
                .unwrap();
            assert!(motion.looping);
            assert_eq!((motion.fade_in, motion.fade_out), (Some(0.25), Some(0.5)));
            assert_eq!(motion.duration + 1. / motion.fps, period);

            legacy["managed_files"]["skeleton.json"] = json!("stale");
            fs::write(&report_path, legacy.to_string()).unwrap();
            let stale = importer.import_spine(&path).unwrap();
            let motion = stale
                .document
                .motion(&stale.document.motion_order()[0])
                .unwrap();
            assert!(!motion.looping);
            assert_eq!(motion.duration, period);
            assert_eq!((motion.fade_in, motion.fade_out), (Some(0.), Some(0.)));
            fs::write(&report_path, &bytes).unwrap();
        }
        actor = importer.import_spine(&path).unwrap();
        let mesh = actor
            .document
            .mesh(&actor.document.mesh_order()[0])
            .unwrap();
        assert_eq!(
            mesh.appearance.multiply[0],
            128. / 255.,
            "generation {generation}"
        );
        let clip = actor
            .document
            .motion(&actor.document.motion_order()[0])
            .unwrap();
        assert!(clip.looping, "generation {generation}");
        assert_eq!((clip.fade_in, clip.fade_out), (Some(0.25), Some(0.5)));
        assert_eq!((clip.duration, clip.fps), (duration, 24.));
    }
}

#[test]
fn published_legacy_spine_uses_42_report_and_restores_its_playback() {
    use zipzi_contract::kernel::{QuerySource, SessionKey, Version};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("actor.json");
    let source = json!({
        "skeleton":{"spine":"4.2.43","images":"."},
        "bones":[{"name":"root"},{"name":"arm","parent":"root","inherit":"noScale"},
                 {"name":"target","parent":"root"},{"name":"hand","parent":"root"}],
        "transform":[{"name":"world","bones":["arm"],"target":"target","order":0},
                     {"name":"local","bones":["hand"],"target":"arm","local":true,"order":1}],
        "animations":{"turn":{"bones":{"root":{"rotate":[{"value":0},{"time":1,"value":45}]}}}}
    });
    fs::write(&path, source.to_string()).unwrap();
    let importer = ProjectImporter::default();
    let model = importer.import_spine(&path).unwrap();
    let mut motion = model
        .document
        .motion(&model.document.motion_order()[0])
        .unwrap()
        .clone();
    motion.looping = true;
    motion.fps = 60.;
    let mut draft = model.document.builder();
    draft.replace_motion(motion).unwrap();
    let out = dir.path().join("out");
    let snapshot = TransferSnapshot::new(
        draft.freeze().unwrap().state,
        model.resources,
        model.protected_paths,
    )
    .unwrap();
    let source = QuerySource::Published(Version {
        session: SessionKey::new(),
        generation: 1,
        revision: 1,
    });
    let preflight =
        zipzi_spine::export::report(snapshot.document(), source, snapshot.spine_issues());
    assert_eq!(
        (
            preflight.decision.as_str(),
            preflight.target_version.as_str()
        ),
        ("ready", "4.2.43")
    );
    snapshot.publish(TransferFormat::Spine, &out).unwrap();
    let report: Value =
        serde_json::from_slice(&fs::read(out.join("export-report.json")).unwrap()).unwrap();
    assert_eq!(report["format"], "spine-4.2");
    assert!(report.get("framework_animation_validation").is_none());
    assert!(!out.join("textures").exists());
    let exported = out.join("skeleton.json");
    let skeleton: Value = serde_json::from_slice(&fs::read(&exported).unwrap()).unwrap();
    assert_eq!(skeleton["skeleton"]["spine"], "4.2.43");
    let model = importer.import_spine(&exported).unwrap();
    let motion = model
        .document
        .motion(&model.document.motion_order()[0])
        .unwrap();
    assert!(motion.looping);
    assert_eq!((motion.duration, motion.fps), (1., 60.));
}

#[test]
fn spine_preserves_loop_period_and_held_tails_without_repeating_events() {
    use zipzi_core::skeleton::{AttachmentTrack, SkeletalKeyTrack};

    let dir = tempfile::tempdir().unwrap();
    import_actor(dir.path());
    let path = dir.path().join("actor.json");
    let mut actor: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    actor["skins"][0]["attachments"]["sprite"]["tile"] = json!({"type":"mesh","path":"tile",
        "uvs":[0,0,1,0,0,1],"triangles":[0,1,2],"vertices":[0,0,1,0,0,1]});
    actor["animations"] = json!({
        "alpha":{"slots":{"sprite":{"alpha":[{"value":0.2},{"time":1,"value":0.8}]}}},
        "deform":{"attachments":{"default":{"sprite":{"tile":{"deform":[{},{"time":1,"vertices":[2,4]}]}}}}},
        "events":{"events":[{"time":0.5,"name":"first"}]},
        "loop":{"bones":{"root":{"translatex":[{},{"time":1,"value":20}]}}}
    });
    fs::write(&path, actor.to_string()).unwrap();
    let imported = ProjectImporter::default().import_spine(&path).unwrap();
    let doc = &imported.document;
    let mut edit = doc.builder();
    for id in doc.motion_order() {
        let mut clip = doc.motion(id).unwrap().clone();
        clip.looping = clip.name == "loop";
        clip.duration = if clip.looping { 1. } else { 1.5 };
        clip.fps = 30.;
        if clip.looping {
            let channels = std::sync::Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
            channels.attachments.push(AttachmentTrack {
                id: uuid::Uuid::new_v4().to_string(),
                slot: doc.slot_order()[0].clone(),
                keys: vec![],
            });
            channels.physics_resets.insert(
                doc.rig().unwrap().constraints[0].id.clone(),
                SkeletalKeyTrack {
                    id: uuid::Uuid::new_v4().to_string(),
                    keys: Default::default(),
                },
            );
        }
        edit.replace_motion(clip).unwrap();
    }
    let export = zipzi_spine::export::build(&edit.freeze().unwrap().state).unwrap();
    let data: Value = serde_json::from_str(&export.skeleton).unwrap();
    let animations = &data["animations"];
    let looping = &animations["loop"];
    assert!(looping.get("slots").is_none() && looping.get("physics").is_none());
    let keys = looping["bones"]["root"]["translatex"].as_array().unwrap();
    assert_eq!(keys.len(), 3);
    assert_eq!(keys[1]["value"], keys[2]["value"]);
    assert!((keys[2]["time"].as_f64().unwrap() - (1. + 1. / 30.)).abs() < 1e-6);
    for keys in [
        &animations["alpha"]["slots"]["sprite"]["alpha"],
        &animations["deform"]["attachments"]["default"]["sprite"]["tile"]["deform"],
    ] {
        let keys = keys.as_array().unwrap();
        assert_eq!(keys.len(), 3);
        let mut held = keys[1].clone();
        held["time"] = json!(1.5);
        assert_eq!(held, keys[2]);
    }
    let events = &animations["events"];
    assert_eq!(events["events"].as_array().unwrap().len(), 1);
    let timing = data["bones"].as_array().unwrap().last().unwrap()["name"]
        .as_str()
        .unwrap();
    assert_eq!(
        events["bones"][timing]["translatex"],
        json!([{"time":1.5,"value":0}])
    );
}

#[test]
fn deleting_a_motion_accounts_for_skeletal_keys_and_their_editor_state() {
    use zipzi_contract::authoring::{CapabilityState, ObjectKind};
    use zipzi_core::document::{DeletionKind, DeletionRequest};

    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let actor = ProjectImporter::default().import_spine(&path).unwrap();
    let document = &actor.document;
    let id = &document.motion_order()[0];
    let channels = &document
        .motion(id)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels;
    let key = &channels.source_deforms.values().next().unwrap().keys[0].id;
    let request = DeletionRequest {
        roots: vec![document.deletion_target(ObjectKind::Motion, id).unwrap()],
        ..Default::default()
    };

    let mut flags = document.editor_state().clone();
    flags
        .objects
        .entry(key.clone())
        .or_default()
        .hidden_in_editor = true;
    let mut edit = document.builder();
    edit.set_editor_state(flags.clone()).unwrap();
    let hidden = edit.freeze().unwrap().state;
    let report = hidden
        .analyze_deletion(&request, Default::default(), &Default::default())
        .unwrap();
    for (track, key) in channels.timeline_entries() {
        let (kind, child) = key.map_or((DeletionKind::MotionTrack, track), |key| {
            (DeletionKind::MotionKey, key)
        });
        assert!(report
            .removed
            .iter()
            .any(|r| r.object.kind == kind && r.object.id == child));
    }
    let mut edit = hidden.builder();
    edit.edit_deletion(&request, Default::default(), &Default::default())
        .unwrap();
    let deleted = edit.freeze().unwrap().state;
    assert!(deleted.motion(id).is_none());
    assert!(!deleted.editor_state().objects.contains_key(key));

    flags.objects.get_mut(key).unwrap().locked = true;
    let mut edit = hidden.builder();
    edit.set_editor_state(flags).unwrap();
    let locked = edit.freeze().unwrap().state;
    let capabilities = locked.motion_capabilities(id).unwrap();
    assert_eq!(
        capabilities.delete,
        CapabilityState::Unavailable {
            code: "OBJECT_LOCKED"
        }
    );
    assert_eq!(capabilities.duplicate, capabilities.delete);
    let report = locked
        .analyze_deletion(&request, Default::default(), &Default::default())
        .unwrap();
    assert!(report
        .blockers
        .iter()
        .any(|b| b.object.kind == DeletionKind::MotionKey && b.source_id == *key));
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
    edit.edit_motion(MotionEdit::DeleteClip { clip: source })
        .unwrap();
    let after = edit.freeze().unwrap().state;
    let copy_path = dir.path().join("copy-only.zipzi");
    io.save(&after, &loaded.resources, &copy_path, None, || true)
        .unwrap();
    let after = io.load(&copy_path, || true).unwrap().document;
    assert_eq!(after.motion_order(), [copy.clone()]);
    let copied = after.motion(&copy).unwrap();
    let original = actor
        .document
        .motion(&actor.document.motion_order()[0])
        .unwrap();
    let original_channels = &original.skeletal.as_ref().unwrap().channels;
    let copied_channels = &copied.skeletal.as_ref().unwrap().channels;
    let instance = after.motion_source(&copy).unwrap();
    let timelines = &instance.tracks;
    assert_eq!(
        timelines
            .iter()
            .map(|t| t.application.id.as_str())
            .collect::<Vec<_>>(),
        copied_channels.tracks().map(|t| t.id()).collect::<Vec<_>>()
    );
    assert_eq!(instance.events(), copied.events.as_slice());
    assert_eq!(instance, document.motion_source(&copy).unwrap());
    let original_ids: std::collections::HashSet<_> = original_channels.timeline_ids().collect();
    assert!(!original_ids.is_empty());
    assert!(copied_channels
        .timeline_ids()
        .all(|id| !original_ids.contains(id)));
    let mut comparable = copied_channels.as_ref().clone();
    let mut ids = original_channels.timeline_ids();
    comparable.assign_timeline_ids(true, || ids.next().unwrap().to_owned());
    assert_eq!(&comparable, original_channels.as_ref());
    assert_eq!(copied.events.len(), original.events.len());
    for (event, source) in copied.events.iter().zip(&original.events) {
        assert_ne!(event.id, source.id);
        assert_eq!(
            (event.time, &event.value, &event.skeletal),
            (source.time, &source.value, &source.skeletal)
        );
    }
    let mut preview = MotionEditingPreview::new(&after);
    preview.sample(Some(&copy), 0.5).unwrap();
    assert_eq!(
        preview.evaluate_drawables().unwrap().drawables[0].positions,
        animated
    );
}

#[test]
fn moc3_rejects_bone_local_geometry_without_slots() {
    use zipzi_core::{
        skeleton::SkeletalRecords, state::OwnedDocument, Transform, TransformData, Vec2,
        WarpTransform,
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
            skeletal: SkeletalRecords {
                bones: source
                    .bone_order()
                    .iter()
                    .map(|id| source.bone_record(id).unwrap().clone())
                    .collect(),
                ..Default::default()
            },
            parts: vec![source.part(rig.bone_part(bone).unwrap()).unwrap().clone()],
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
                part_id: Some(rig.bone_part(bone).unwrap().into()),
                parent_id: Some(zipzi_core::SpaceParentId::Bone(bone.clone())),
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
            mesh.parent_id = zipzi_core::SpaceParentId::transform(id.clone());
            id
        } else {
            mesh.parent_id = Some(zipzi_core::SpaceParentId::Bone(bone.clone()));
            mesh.id.clone()
        };
        input.meshes.push(mesh);
        let doc = DocumentState::from_owned(input).unwrap();
        let err = zipzi_moc3::encode_moc3(&doc).unwrap_err();
        assert_eq!(err.code, "SKELETAL_MODEL_NOT_REPRESENTABLE");
        assert!(err.message.contains(&object));
    }
}

#[test]
fn runtime_exports_reject_rigs_and_allow_independent_motion3_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let actor = import_actor(dir.path());
    let document = &actor.document;
    let source = &document.motion_order()[0];
    assert_eq!(
        zipzi_moc3::encode_moc3(document).unwrap_err().code,
        "SKELETAL_MODEL_NOT_REPRESENTABLE"
    );
    let channels = &document
        .motion(source)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels;
    let track = &channels.scalars[0];
    let error = zipzi_project::export_motion3(document, source).unwrap_err();
    assert_eq!(error.code, "SKELETAL_MOTION_NOT_REPRESENTABLE");
    assert!(error.path.contains(&track.id));
    assert!(error.message.contains(&track.target));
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
    edit.edit_motion(MotionEdit::DeleteClip {
        clip: source.clone(),
    })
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

#[test]
fn spring_call_state_is_per_session_and_resets_once_before_integration() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let actor = ProjectImporter::default().import_spine(&path).unwrap();
    let doc = &actor.document;
    let id = &doc.skeletal_constraint_order()[0];
    let mut clip = doc.motion(&doc.motion_order()[0]).unwrap().clone();
    let track = std::sync::Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels)
        .physics_resets
        .get_mut(id)
        .unwrap();
    track.keys[0].time = 0.5;
    let reset = track.id.clone();
    let mut edit = doc.builder();
    edit.replace_motion(clip).unwrap();
    let doc = edit.freeze().unwrap().state;
    let mut warm = preview(&doc);
    warm.seek(1.1).unwrap();
    // Seek activates at tick 1. The authored half second is exactly 30 ticks
    // later, even though subtracting the two rounded timestamps gives < 0.5.
    let reset_frame = 31_f32 / 60.;
    let next_frame = 32_f32 / 60.;
    for time in [
        reset_frame.next_down(),
        reset_frame,
        next_frame,
        0.75,
        0.25,
        1.1,
        reset_frame,
    ] {
        let trace = warm.seek_with_trace(time, id, |_, _| true).unwrap();
        assert_eq!(trace.states.len(), 1);
        let state = &trace.states[0];
        assert_eq!(state.address.instance, format!("rig/{id}"));
        assert_eq!(state.address.path, ["solve"]);
        let resets = trace
            .contributions
            .iter()
            .filter(|w| trace.sources[w.source].record == reset)
            .count();
        if time == reset_frame {
            assert_eq!(warm.snapshot().motion_positions[0].local_time, 0.5);
            assert_eq!(state.steps, 1);
            assert_eq!(state.integrations, 0);
            assert_eq!(resets, 1);
        } else {
            assert_eq!(resets, 0);
            if time == next_frame {
                assert_eq!(state.steps, 2);
            }
            assert!(state.integrations > 0);
        }
        let mut cold = preview(&doc);
        cold.seek(time).unwrap();
        let other = cold.function_states();
        assert_ne!(state.address.session, other[0].address.session);
        assert_eq!(state.spring, other[0].spring);
        for _ in 0..2 {
            warm.evaluate_drawables().unwrap();
            assert_eq!(trace.states, warm.function_states());
        }
    }
    warm.set_physics_enabled(false);
    let trace = warm.seek_with_trace(0.5, id, |_, _| true).unwrap();
    assert!(trace.states.is_empty());
    assert!(trace
        .participation
        .contains(&zipzi_animation::Participation::Bypassed));
}

#[test]
fn queued_skeletal_reset_at_the_loop_tail_fires_across_the_wrap() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let actor = ProjectImporter::default().import_spine(&path).unwrap();
    let document = &actor.document;
    let clip = document.motion(&document.motion_order()[0]).unwrap();
    let sample = |reset_time: f32| {
        let mut clip = clip.clone();
        clip.looping = true;
        clip.fps = 120.;
        let channels = std::sync::Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
        channels.physics_resets.values_mut().next().unwrap().keys[0].time = reset_time;
        let mut edit = document.builder();
        edit.replace_motion(clip).unwrap();
        let mut preview = preview(&edit.freeze().unwrap().state);
        preview.advance(0.).unwrap();
        preview.advance(0.997).unwrap();
        preview.advance(0.015).unwrap();
        assert_eq!(preview.snapshot().motion_positions[0].loop_index, 1);
        preview.evaluate_drawables().unwrap().drawables[0]
            .positions
            .clone()
    };
    // Both keys fall in the same simulation step on opposite sides of the wrap.
    let after_wrap = sample(0.001);
    assert_ne!(after_wrap, sample(0.5));
    assert_eq!(sample(1.), after_wrap);
}

#[test]
fn editing_preview_uses_the_candidate_skeletal_pose_and_restores_the_published_one() {
    let dir = tempfile::tempdir().unwrap();
    let actor = import_actor(dir.path());
    let doc = &actor.document;
    let original = doc.motion(&doc.motion_order()[0]).unwrap();
    let positions = |preview: &mut MotionEditingPreview,
                     clip: &zipzi_core::document::MotionClipView| {
        preview.sample_clip(Some(clip), 0.5).unwrap();
        preview.evaluate_drawables().unwrap().drawables[0]
            .positions
            .clone()
    };
    let mut preview = MotionEditingPreview::new(doc);
    let baseline = positions(&mut preview, original);
    let mut overlay = original.clone();
    let channels = std::sync::Arc::make_mut(&mut overlay.skeletal.as_mut().unwrap().channels);
    std::sync::Arc::make_mut(&mut channels.scalars[0].curve.segments)[0]
        .end
        .value *= 2.;
    let mut builder = doc.builder();
    builder.replace_motion(overlay.clone()).unwrap();
    let committed = builder.freeze().unwrap().state;
    let expected = positions(&mut MotionEditingPreview::new(&committed), &overlay);
    assert_ne!(expected, baseline);
    assert_eq!(positions(&mut preview, &overlay), expected);
    overlay.skeletal = None;
    let setup = positions(&mut preview, &overlay);
    assert_ne!(setup, baseline);
    assert_eq!(positions(&mut preview, original), baseline);
}

/// The two imports allocate different UUIDs. Match meshes by their original import
/// position and verify source names and topology before comparing render commands.
#[test]
#[ignore = "requires the local char000202 Spine model"]
fn char000202_merged_draw_order_matches_original() {
    use std::collections::HashMap;
    use zipzi_animation::skeletal::SkeletalClip;
    use zipzi_core::{evaluation::RenderCommand, DrawableFrame, FrameEvaluator};

    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/local/char000202/char000202.skel");
    let dir = tempfile::tempdir().unwrap();
    let io = ProjectIo::new(dir.path(), ResourceStore::default());
    let reopen = |merge| {
        let actor = ProjectImporter::default()
            .import_spine_with_options(&path, merge)
            .unwrap();
        let path = dir.path().join(format!("{merge}.zipzi"));
        io.save(&actor.document, &actor.resources, &path, None, || true)
            .unwrap();
        io.load(&path, || true).unwrap().document
    };
    let source = reopen(false);
    let merged = reopen(true);
    let docs = [&source, &merged];
    let indices = docs.map(|doc| {
        doc.mesh_order()
            .iter()
            .enumerate()
            .map(|(index, id)| (id.as_str(), index))
            .collect::<HashMap<_, _>>()
    });
    assert_eq!(source.mesh_order().len(), 140);
    assert_eq!(merged.mesh_order().len(), source.mesh_order().len());
    assert_eq!(source.slot_order().len(), 132);
    assert_eq!(merged.slot_order().len(), 78);
    let name = |doc: &DocumentState, mesh: &str| doc.mesh(mesh).unwrap().name.clone();
    for (a, b) in source.mesh_order().iter().zip(merged.mesh_order()) {
        assert_eq!(name(&source, a), name(&merged, b));
    }
    let weighted = &merged.hierarchy_order().mesh_bone_owners;
    let cloak_slot = source
        .rig()
        .unwrap()
        .slots
        .iter()
        .find(|s| s.name == "Cloak_6_idle")
        .unwrap();
    let cloak = &merged.mesh_order()[indices[0][cloak_slot.members[0].mesh_id().unwrap()]];
    assert_eq!(merged.bone(&weighted[cloak]).unwrap().name, "hood_center");
    assert!(merged.slot_for_mesh(cloak).is_none());
    let leg = merged
        .mesh_order()
        .iter()
        .find(|id| name(&merged, id) == "leg_R_2")
        .unwrap();
    assert!(merged.slot_for_mesh(leg).is_none());
    assert_eq!(merged.mesh(leg).unwrap().draw_order, Some(16.));
    eprintln!(
        "slots {} -> {}, meshes {}, weighted merges {}",
        source.slot_order().len(),
        merged.slot_order().len(),
        merged.mesh_order().len(),
        weighted.len()
    );
    let compare = |frames: &[DrawableFrame; 2], motion: &str, time: f32| {
        let orders = [0, 1].map(|i| {
            frames[i]
                .render_plan
                .iter()
                .map(|command| match command {
                    RenderCommand::DrawMesh { mesh_id } => indices[i][mesh_id.as_str()],
                    _ => panic!("unexpected offscreen in {motion} at {time}"),
                })
                .collect::<Vec<_>>()
        });
        assert_eq!(orders[0], orders[1], "render list {motion} at {time}");
        assert!(!orders[0].is_empty());
        assert_eq!(frames[0].drawables.len(), 140);
        assert_eq!(frames[1].drawables.len(), 140);
        for (a, b) in frames[0].drawables.iter().zip(&frames[1].drawables) {
            assert_eq!(indices[0][a.id.as_str()], indices[1][b.id.as_str()]);
            assert_eq!(
                (
                    &a.indices,
                    &a.uvs,
                    a.draw_order,
                    a.render_order,
                    a.visible,
                    a.enabled,
                    a.opacity,
                    a.multiply_color
                ),
                (
                    &b.indices,
                    &b.uvs,
                    b.draw_order,
                    b.render_order,
                    b.visible,
                    b.enabled,
                    b.opacity,
                    b.multiply_color
                ),
                "{motion} at {time}, {}",
                name(&source, &a.id)
            );
            assert_eq!(a.positions.len(), b.positions.len());
            assert!(
                a.positions
                    .iter()
                    .zip(&b.positions)
                    .all(|(a, b)| (a.x - b.x).abs() <= 0.0001 && (a.y - b.y).abs() <= 0.0001),
                "geometry {motion} at {time}, {}",
                name(&source, &a.id)
            );
        }
    };
    let mut evaluators = docs.map(|_| FrameEvaluator::default());
    let mut frames = docs.map(|_| DrawableFrame::default());
    for i in 0..2 {
        assert!(evaluators[i]
            .evaluate(docs[i], &Default::default(), &mut frames[i])
            .is_ok());
    }
    compare(&frames, "setup", 0.);
    assert_eq!(source.motion_order().len(), 2);
    let mut remapped = 0;
    for id in source.motion_order() {
        let motion = source.motion(id).unwrap();
        let other = merged.skeletal_motion_by_name(&motion.name).unwrap();
        let clips = [
            SkeletalClip::bind_motion(&source, id).unwrap(),
            SkeletalClip::bind_motion(&merged, &other.id).unwrap(),
        ];
        let keys = &motion.skeletal.as_ref().unwrap().channels.draw_order.keys;
        let after_keys = &other.skeletal.as_ref().unwrap().channels.draw_order.keys;
        assert_eq!(keys.len(), after_keys.len());
        if motion.name == "motion" {
            assert_eq!(
                after_keys
                    .iter()
                    .map(|key| key.mesh_values[leg])
                    .collect::<Vec<_>>(),
                [17, 16]
            );
        }
        let mut times: Vec<_> = (0..=(motion.duration * motion.fps).ceil() as u32)
            .map(|frame| (frame as f32 / motion.fps).min(motion.duration))
            .collect();
        for (a, b) in keys.iter().zip(after_keys) {
            assert_eq!(a.time, b.time);
            assert_eq!(a.values.len(), b.values.len() + b.mesh_values.len());
            remapped += b.mesh_values.len();
            times.extend([
                a.time.next_down().max(0.),
                a.time,
                a.time.next_up().min(motion.duration),
            ]);
        }
        times.sort_by(f32::total_cmp);
        times.dedup();
        for &time in &times {
            for i in 0..2 {
                clips[i]
                    .evaluate(
                        time,
                        None,
                        &Default::default(),
                        &mut evaluators[i],
                        &mut frames[i],
                    )
                    .unwrap();
            }
            compare(&frames, &motion.name, time);
        }
        eprintln!(
            "{}: {} samples at {} fps, {} drawOrder keys",
            motion.name,
            times.len(),
            motion.fps,
            keys.len()
        );
    }
    assert!(remapped > 0);
    eprintln!("{remapped} mesh key entries");
}

#[test]
fn spine_publication_uses_saved_native_edits_and_replaces_only_managed_output() {
    let dir = tempfile::tempdir().unwrap();
    let source = import_actor(dir.path());
    let mut child = source.document.rig().unwrap().bones[1].clone();
    child.name = "Edited elbow".into();
    let mut edit = source.document.builder();
    edit.replace_bone(child, None).unwrap();
    let doc = edit.freeze().unwrap().state;
    let io = ProjectIo::new(dir.path(), ResourceStore::default());
    let path = dir.path().join("saved.zipzi");
    io.save(&doc, &source.resources, &path, None, || true)
        .unwrap();
    let saved = io.load(&path, || true).unwrap();
    let snapshot = || {
        TransferSnapshot::new(
            saved.document.clone(),
            saved.resources.clone(),
            vec![path.clone()],
        )
        .unwrap()
    };
    let output = dir.path().join("export");
    let export = || snapshot().publish(TransferFormat::Spine, &output);
    fs::create_dir(&output).unwrap();
    let foreign_report = output.join("export-report.json");
    fs::write(&foreign_report, b"{}").unwrap();
    assert_eq!(export().unwrap_err().code, "UNMANAGED_OUTPUT");
    assert_eq!(fs::read(&foreign_report).unwrap(), b"{}");
    fs::remove_file(foreign_report).unwrap();
    snapshot().check_export(TransferFormat::Spine).unwrap();
    export().unwrap();
    let read = |file: &str| fs::read(output.join(file)).unwrap();
    let original = read("skeleton.json");
    let report = read("export-report.json");
    export().unwrap();
    assert_eq!(original, read("skeleton.json"));
    assert_eq!(report, read("export-report.json"));
    let imported = ProjectImporter::default()
        .import_spine(&output.join("skeleton.json"))
        .unwrap();
    assert_eq!(
        imported.document.rig().unwrap().bones[1].name,
        "Edited elbow"
    );
    let find_motion = |doc: &DocumentState| doc.motion(&doc.motion_order()[0]).unwrap().clone();
    let (before, after) = (
        find_motion(&saved.document),
        find_motion(&imported.document),
    );
    assert_eq!(before.name, after.name);
    assert_eq!(before.duration, after.duration);
    assert_eq!(before.events[0].skeletal, after.events[0].skeletal);
    let uid = || uuid::Uuid::new_v4().to_string();
    let mut edit = saved.document.builder();
    let parameter = uid();
    edit.create_parameter(zipzi_core::Parameter {
        id: parameter.clone(),
        name: "Draft".into(),
        maximum: 1.,
        ..Default::default()
    })
    .unwrap();
    let draft = edit.freeze().unwrap().state;
    let checked =
        |document| TransferSnapshot::new(document, saved.resources.clone(), vec![]).unwrap();
    assert!(checked(draft.clone()).spine_issues().is_empty());
    let bone = &draft.rig().unwrap().bones[0];
    let axis = zipzi_core::BindingAxis::new(&parameter, vec![0., 1.]);
    let binding = uid();
    let mut edit = draft.builder();
    let keyforms = axis
        .samples
        .iter()
        .map(|s| zipzi_core::BoneKeyform {
            samples: vec![s.id.clone()],
            local: bone.setup,
            ..Default::default()
        })
        .collect();
    edit.create_scene_binding(zipzi_core::SceneBinding {
        id: binding.clone(),
        axes: vec![axis],
        track: zipzi_core::SceneTrack::Bone {
            target_id: bone.id.clone(),
            keyforms,
        },
    })
    .unwrap();
    let blocked = checked(edit.freeze().unwrap().state);
    assert!(blocked
        .spine_issues()
        .iter()
        .any(|d| d.code == "SPINE_PARAMETER_BINDING"
            && d.object_id == binding
            && d.message.contains(&bone.id)));
    assert_eq!(
        blocked
            .publish(TransferFormat::Spine, &output)
            .unwrap_err()
            .code,
        "SPINE_NOT_REPRESENTABLE"
    );
    assert_eq!(read("skeleton.json"), original);
    fs::write(output.join("notes.txt"), "keep").unwrap();
    assert_eq!(export().unwrap_err().code, "UNMANAGED_OUTPUT");
    assert_eq!(original, read("skeleton.json"));
    assert_eq!(report, read("export-report.json"));
    assert_eq!(read("notes.txt"), b"keep");
    fs::remove_file(output.join("notes.txt")).unwrap();

    fs::write(output.join("._editable"), b"keep").unwrap();
    assert_eq!(export().unwrap_err().code, "UNMANAGED_OUTPUT");
    assert_eq!(read("._editable"), b"keep");
    fs::remove_file(output.join("._editable")).unwrap();

    // A new output name can collide with downstream art from outside this export.
    let mut edit = saved.document.builder();
    let mesh = saved
        .document
        .mesh(&saved.document.mesh_order()[0])
        .unwrap();
    let mut asset = saved
        .document
        .asset(mesh.texture_asset_id.resolved_id().unwrap())
        .unwrap()
        .clone();
    asset.name = "hair".into();
    edit.replace_asset(asset).unwrap();
    let renamed = checked(edit.freeze().unwrap().state);
    fs::write(output.join("images/hair.png"), b"downstream art").unwrap();
    assert_eq!(
        renamed
            .publish(TransferFormat::Spine, &output)
            .unwrap_err()
            .code,
        "UNMANAGED_OUTPUT"
    );
    assert_eq!(read("images/hair.png"), b"downstream art");
    assert_eq!(read("export-report.json"), report);
    fs::remove_file(output.join("images/hair.png")).unwrap();

    // OS file-browser metadata sidecars in the root or managed subdirectories
    // must not block re-export, while directories or symlinks with those names still do.
    fs::write(output.join(".DS_Store"), b"finder").unwrap();
    fs::write(output.join("images/.DS_Store"), b"finder").unwrap();
    fs::write(output.join("Thumbs.db"), b"explorer").unwrap();
    fs::write(output.join("desktop.ini"), b"[.ShellClassInfo]").unwrap();
    fs::write(
        output.join("._skeleton.json"),
        include_bytes!("../../../fixtures/appledouble-resource-fork.bin"),
    )
    .unwrap();
    export().unwrap();
    assert!(!output.join(".DS_Store").exists());
    assert!(!output.join("images/.DS_Store").exists());
    assert!(!output.join("Thumbs.db").exists());
    assert!(!output.join("desktop.ini").exists());
    assert!(!output.join("._skeleton.json").exists());

    fs::create_dir(output.join(".DS_Store")).unwrap();
    assert_eq!(export().unwrap_err().code, "UNMANAGED_OUTPUT");
    fs::remove_dir(output.join(".DS_Store")).unwrap();

    #[cfg(unix)]
    {
        let outside = dir.path().join("outside.txt");
        fs::write(&outside, b"keep").unwrap();
        std::os::unix::fs::symlink(&outside, output.join(".DS_Store")).unwrap();
        assert_eq!(export().unwrap_err().code, "UNMANAGED_OUTPUT");
        assert_eq!(fs::read(&outside).unwrap(), b"keep");
        fs::remove_file(output.join(".DS_Store")).unwrap();
    }
    export().unwrap();
}

#[test]
#[ignore = "requires the local official Spine 4.3 TypeScript runtime and Node 24+"]
fn published_spine_constraints_deform_appearance_and_order_match_official_playback() {
    let dir = tempfile::tempdir().unwrap();
    let importer = ProjectImporter::default();
    let png = importer
        .resources
        .prepare_rgba(
            2,
            2,
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ]
            .into(),
        )
        .unwrap()
        .read_asset()
        .unwrap()
        .bytes;
    fs::write(dir.path().join("tile.png"), &png).unwrap();
    fs::write(
        dir.path().join("actor.atlas"),
        "tile.png\nsize: 2,2\nrepeat: xy\ntile\nbounds: 0,0,2,2\n",
    )
    .unwrap();
    let mut actor: Value = serde_json::from_str(include_str!(
        "../../../fixtures/spine_compat/export/ordered-constraints.json"
    ))
    .unwrap();
    for (name, attachment) in [
        (
            "marker",
            json!({"type":"point","x":3.0,"y":2.0,"rotation":35.0}),
        ),
        (
            "hitbox",
            json!({"type":"boundingbox","vertexCount":3,"vertices":[0,0,3,0,2,5]}),
        ),
    ] {
        actor["slots"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":name,"bone":"spring","attachment":name}));
        actor["skins"][0]["attachments"][name][name] = attachment;
    }
    // Leave the IK target independently editable in setup while retaining the transform solver.
    actor["constraints"][1]["mixX"] = json!(0.5);
    actor["constraints"][1]["mixY"] = json!(0.5);
    let sprite = &mut actor["skins"][0]["attachments"]["sprite"]["tile"];
    *sprite = json!({"type":"mesh","path":"tile","uvs":[0,0,1.5,0,0,1],"triangles":[0,1,2],"hull":3,
        "vertices":[2,0,14,4,0.25,4,2,4,0.75,1,4,3,4,1,1,4,2,5,1]});
    actor["bones"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"forearm","parent":"aim","x":5,"length":3}));
    actor["constraints"][2]["bones"] = json!(["aim", "forearm"]);
    let mut alternate = actor["skins"][0]["attachments"]["guide"]["line"].clone();
    alternate["name"] = json!("alternate-line");
    alternate["vertices"][3] = json!(4.);
    alternate["vertices"][8] = json!(4.);
    actor["skins"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"alternate","attachments":{"guide":{"line":alternate}}}));
    actor["events"] = json!({"beat":{"int":2,"float":0.5,"string":"default"}});
    // A standalone default attachment and a named-skin placeholder are two
    // distinct editor tree entries. The official runtime also accepts a name
    // collision here, but the 4.3 Editor rejects it during Import Data.
    let file = dir.path().join("actor.json");
    fs::write(&file, actor.to_string()).unwrap();
    let collision = importer.import_spine(&file).unwrap();
    assert!(zipzi_spine::export::plan(&collision.document)
        .unwrap_err()
        .iter()
        .any(|e| e.code == "SPINE_DEFAULT_PLACEHOLDER_COLLISION"));
    let guide = actor["skins"][0]["attachments"]["guide"]
        .as_object_mut()
        .unwrap();
    let base = guide.remove("line").unwrap();
    guide.insert("base".into(), base);
    actor["slots"][0]["attachment"] = json!("base");
    let motion = &mut actor["animations"]["move"];
    motion["events"] = json!([{"time":0.25,"name":"beat","int":4,"string":"incoming"},{"time":0.75,"name":"beat"}]);
    motion["ik"] = json!({"point":[{"mix":0.2,"softness":0.2},{"time":1,"mix":0.9,"softness":0.8,"bendPositive":false}]});
    motion["transform"] =
        json!({"copytip":[{"mixX":0.5,"mixY":0.3},{"time":1,"mixX":0.8,"mixY":0.9}]});
    motion["path"] = json!({"follow":{"position":[{"value":0.2},{"time":1,"value":0.8}]}});
    motion["physics"]["lag"]["wind"] = json!([{"value":0.1},{"time":1,"value":0.7}]);
    motion["attachments"] =
        json!({"default":{"sprite":{"tile":{"deform":[{},{"time":1,"vertices":[0,2,1,3]}]}}}});
    motion["slots"] = json!({"sprite":{"rgba":[{"color":"ff0000ff"},{"time":1,"color":"00ff00ff"}],"attachment":[{"name":"tile"},{"time":0.25},{"time":0.5,"name":"tile"}]}});
    motion["slots"]["guide"]["attachment"] =
        json!([{"name":"base"},{"time":0.35,"name":"line"},{"time":0.65,"name":"base"}]);
    motion["drawOrder"] =
        json!([{"time":0.25,"offsets":[{"slot":"guide","offset":1}]},{"time":0.5}]);
    fs::write(&file, actor.to_string()).unwrap();
    let imported = importer.import_spine(&file).unwrap();
    // Edit the frozen native weights and add an authored influence track on top
    // of the imported attachment deform. Build the official reference separately.
    use std::sync::Arc;
    use zipzi_core::skeleton::{DeformKey, MeshInfluenceOffset, SkeletalKeyTrack};
    let mut edit = imported.document.builder();
    let mesh_id = imported.document.mesh_order()[0].clone();
    let mut mesh = imported.document.mesh(&mesh_id).unwrap().clone();
    let vertex = &mut Arc::make_mut(mesh.skinning.as_mut().unwrap()).vertices[0];
    vertex.influences[0].bind.weight = 0.4;
    vertex.influences[1].bind.weight = 0.6;
    let (vertex_id, influence_id) = (vertex.vertex_id, vertex.influences[1].id);
    edit.replace_mesh(mesh).unwrap();
    let mut clip = imported
        .document
        .motion(&imported.document.motion_order()[0])
        .unwrap()
        .clone();
    let channels = Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
    // Older documents retain sampled interpolation in the packed source track.
    use zipzi_core::{
        document::MotionPoint,
        skeleton::{LegacyInterval, NumericCurve},
    };
    channels.source_deforms.get_mut(&mesh_id).unwrap().keys[0].interpolation = Some(NumericCurve {
        initial: MotionPoint {
            time: 0.,
            value: 0.,
        },
        segments: vec![LegacyInterval {
            key_id: String::new(),
            end: MotionPoint {
                time: 1.,
                value: 1.,
            },
            stepped: false,
            continuous: false,
            spine_bezier: None,
            interior: vec![MotionPoint {
                time: 0.5,
                value: 0.25,
            }],
        }
        .try_into()
        .unwrap()]
        .into(),
    });
    channels.deforms.insert(
        mesh_id,
        SkeletalKeyTrack::from(
            [0., 1.]
                .into_iter()
                .map(|time| DeformKey {
                    id: uuid::Uuid::new_v4().to_string(),
                    time,
                    offset: 0,
                    values: Default::default(),
                    interpolation: None,
                    vertex_offsets: None,
                    influence_offsets: Some(
                        vec![MeshInfluenceOffset {
                            vertex_id,
                            influence_id,
                            offset: zipzi_core::Vec2::new(2. * time, 4. * time),
                        }]
                        .into(),
                    ),
                })
                .collect::<Vec<_>>(),
        ),
    );
    edit.replace_motion(clip).unwrap();
    let native = edit.freeze().unwrap().state;
    let native_path = dir.path().join("edited.zipzi");
    let io = ProjectIo::new(dir.path(), ResourceStore::default());
    io.save(&native, &imported.resources, &native_path, None, || true)
        .unwrap();
    let saved = io.load(&native_path, || true).unwrap();
    let out = std::env::var_os("ZIPZI_SPINE_EDITOR_FIXTURE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| dir.path().join("export"));
    TransferSnapshot::new(saved.document, saved.resources, imported.protected_paths)
        .unwrap()
        .publish(TransferFormat::Spine, &out)
        .unwrap();
    let mesh_values = &mut actor["skins"][0]["attachments"]["sprite"]["tile"]["vertices"];
    mesh_values[4] = json!(0.4);
    mesh_values[8] = json!(0.6);
    actor["animations"]["move"]["attachments"]["default"]["sprite"]["tile"]["deform"] =
        json!([{}, {"time":0.5,"vertices":[0,0.5,1.25,2.75]}, {"time":1,"vertices":[0,2,3,7]}]);
    fs::write(&file, actor.to_string()).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let compare = |reference: &Path, result: &Path, scratch: &Path| {
        let run = std::process::Command::new("node")
            .current_dir(&root)
            .arg("crates/zipzi-spine/tests/support/spine_export_oracle.mjs")
            .arg(reference)
            .arg(result)
            .arg(scratch)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
    };
    // Feed each published skeleton and atlas back through the project importer.
    // Compare every generation with the same independent reference.
    let reference = dir.path().join("actor");
    let original_pixels = zipzi_core::image::decode_png(&png).unwrap();
    let mut current = out.clone();
    for generation in 1..=10 {
        let scratch = tempfile::tempdir_in(dir.path()).unwrap();
        compare(&reference, &current.join("skeleton"), scratch.path());
        let project = importer
            .import_spine(&current.join("skeleton.json"))
            .unwrap();
        assert_eq!(
            project.document.asset_order().len(),
            1,
            "generation {generation}"
        );
        let asset = project
            .document
            .asset(&project.document.asset_order()[0])
            .unwrap();
        let texture = project.resources.read_texture(asset).unwrap();
        assert_eq!(
            (texture.width, texture.height),
            (original_pixels.width, original_pixels.height)
        );
        assert_eq!(
            texture.rgba.as_ref(),
            &original_pixels.rgba[..],
            "generation {generation}"
        );
        if generation < 10 {
            current = dir.path().join(format!("generation-{}", generation + 1));
            TransferSnapshot::new(project.document, project.resources, project.protected_paths)
                .unwrap()
                .publish(TransferFormat::Spine, &current)
                .unwrap();
        }
    }
    if let Some(editor) = std::env::var_os("ZIPZI_SPINE_EDITOR") {
        // Trial opens its interactive welcome screen for batch import arguments.
        let help = std::process::Command::new(&editor)
            .arg("--help")
            .output()
            .unwrap();
        let banner = format!(
            "{}\n{}",
            String::from_utf8_lossy(&help.stdout),
            String::from_utf8_lossy(&help.stderr)
        );
        assert!(
            help.status.success()
                && !banner
                    .lines()
                    .any(|s| s.starts_with("Spine Launcher") && s.contains("Trial")),
            "ZIPZI_SPINE_EDITOR must name an activated editor with project saving enabled"
        );

        let work = dir.path().join("editor");
        let reopened = work.join("reopened");
        fs::create_dir_all(&reopened).unwrap();
        let project = work.join("actor.spine");
        let run = |input: &Path, output: &Path, action: &str, arg: &str| {
            let process = std::process::Command::new(&editor)
                .current_dir(&work)
                .args(["--update", "4.3.26", "-i"])
                .arg(input)
                .arg("-o")
                .arg(output)
                .args([action, arg])
                .output()
                .unwrap();
            assert!(
                process.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&process.stdout),
                String::from_utf8_lossy(&process.stderr)
            );
        };
        run(
            &out.join("skeleton.json").canonicalize().unwrap(),
            &project,
            "--import",
            "skeleton",
        );
        assert!(fs::metadata(&project).unwrap().len() > 0);
        // A second editor process opens the saved project and exports its current data.
        run(&project, &reopened, "--export", "json");
        fs::copy(out.join("skeleton.atlas"), reopened.join("skeleton.atlas")).unwrap();
        compare(&out.join("skeleton"), &reopened.join("skeleton"), &work);
    }
}

#[test]
fn spine_clipping_survives_native_save_and_spine_export() {
    use zipzi_core::{DrawableFrame, FrameEvaluator, Vec2};

    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let importer = ProjectImporter::default();
    let png = importer
        .resources
        .prepare_rgba(2, 2, [255u8; 16].to_vec().into())
        .unwrap()
        .read_asset()
        .unwrap()
        .bytes;
    fs::write(dir.join("clip.png"), png).unwrap();
    fs::write(
        dir.join("actor.atlas"),
        "clip.png\nsize: 2,2\ntile\nbounds: 0,0,2,2\n",
    )
    .unwrap();
    let source = json!({
        "skeleton":{"spine":"4.3.26"},
        "bones":[{"name":"root","x":3},{"name":"move","parent":"root","y":2}],
        "slots":[
            {"name":"mask","bone":"move","attachment":"cut"},
            {"name":"masked","bone":"root","attachment":"tile"},
            {"name":"empty-end","bone":"root"},
            {"name":"free","bone":"root","attachment":"tile"}
        ],
        "skins":[{"name":"default","attachments":{
            "mask":{"cut":{"type":"clipping","end":"empty-end","inverse":true,"convex":true,
                "vertexCount":3,"vertices":[1,1,0,0,1, 1,1,2,0,1, 1,1,0,2,1]}},
            "masked":{"tile":{"type":"region","width":8,"height":8}},
            "free":{"tile":{"type":"region","width":8,"height":8}}
        }}],
        "animations":{"hide":{"slots":{"mask":{"attachment":[{"name":null}]}}}}
    });
    let path = dir.join("actor.json");
    fs::write(&path, source.to_string()).unwrap();
    let mut actor = importer.import_spine(&path).unwrap();
    let native = dir.join("actor.zipzi");
    let io = ProjectIo::new(dir, ResourceStore::default());
    io.save(&actor.document, &actor.resources, &native, None, || true)
        .unwrap();
    let reopened = io.load(&native, || true).unwrap();
    actor.document = reopened.document;
    actor.resources = reopened.resources;
    for round in 0..3 {
        let mut frame = DrawableFrame::default();
        assert!(FrameEvaluator::default()
            .evaluate(&actor.document, &Default::default(), &mut frame)
            .is_ok());
        let [clip] = frame.polygon_clips.as_slice() else {
            panic!("expected an active clip")
        };
        assert_eq!(
            clip.vertices,
            [Vec2::new(3., 2.), Vec2::new(5., 2.), Vec2::new(3., 4.)]
        );
        assert!(clip.inverse && clip.convex);
        let rig = actor.document.rig().unwrap();
        let masked = rig.slots.iter().find(|s| s.name == "masked").unwrap();
        assert_eq!(clip.drawables.len(), 1);
        assert_eq!(
            frame.drawables[clip.drawables[0]].id,
            masked.members[0].target_id()
        );

        let mut motion = preview(&actor.document);
        motion.advance(0.).unwrap();
        assert!(motion
            .evaluate_drawables()
            .unwrap()
            .polygon_clips
            .is_empty());
        let out = dir.join(format!("clip-round-{round}"));
        TransferSnapshot::new(actor.document, actor.resources, actor.protected_paths)
            .unwrap()
            .publish(TransferFormat::Spine, &out)
            .unwrap();
        let entry = out.join("skeleton.json");
        let exported: Value = serde_json::from_str(&fs::read_to_string(&entry).unwrap()).unwrap();
        assert_eq!(
            exported["skins"][0]["attachments"]["mask"]["cut"]["end"],
            "empty-end"
        );
        assert_eq!(
            exported["animations"]["hide"]["slots"]["mask"]["attachment"][0]["time"].as_f64(),
            Some(0.)
        );
        actor = importer.import_spine(&entry).unwrap();
    }
}

#[test]
fn multi_island_spine_export_keeps_slots_weights_and_deforms() {
    check_multi_island_export(false);
}

#[test]
#[ignore = "requires the official Spine 4.3 TypeScript runtime and Node 24+"]
fn multi_island_spine_export_matches_official_playback() {
    check_multi_island_export(true);
}

fn check_multi_island_export(oracle: bool) {
    let dir = tempfile::tempdir().unwrap();
    let importer = ProjectImporter::default();
    let png = importer
        .resources
        .prepare_rgba(2, 1, vec![255; 8].into())
        .unwrap()
        .read_asset()
        .unwrap()
        .bytes;
    fs::write(dir.path().join("legs.png"), png).unwrap();
    fs::write(
        dir.path().join("actor.atlas"),
        "legs.png\nsize: 2,1\nlegs\nbounds: 0,0,2,1\n",
    )
    .unwrap();
    let input = json!({
        "skeleton":{"spine":"4.3.26"}, "bones":[{"name":"root"},{"name":"left","parent":"root"},{"name":"right","parent":"root"}],
        "slots":[{"name":"legs","bone":"root","attachment":"legs"}],
        "skins":[{"name":"pair","attachments":{"legs":{"legs":{"type":"mesh","path":"legs",
            "uvs":[0,0,0.25,0,0,1,0.75,0,1,0,1,1], "triangles":[0,1,2,3,4,5],
            "vertices":[1,1,0,0,1,1,1,1,0,1,1,1,0,1,1,1,2,4,0,1,1,2,5,0,1,1,2,5,1,1]}}}},
            {"name":"alternate","attachments":{"legs":{"legs":{"type":"mesh","path":"legs","name":"boot",
            "uvs":[0,0,0.25,0,0,1],"triangles":[0,1,2],"vertices":[-2,0,-1,0,-2,1]}}}}],
        "animations":{"move":{
            "bones":{"left":{"translatex":[{},{"time":1,"value":-3}]},"right":{"translatex":[{},{"time":1,"value":3}]}},
            "slots":{"legs":{"attachment":[{"name":"legs"},{"time":0.5},{"time":0.75,"name":"legs"}]}},
            "attachments":{"pair":{"legs":{"legs":{"deform":[{},{"time":1,"vertices":[1,2,1,2,1,2,3,4,3,4,3,4]}]}}}}
        }}
    });
    fs::write(dir.path().join("actor.json"), input.to_string()).unwrap();
    let model = importer
        .import_spine(&dir.path().join("actor.json"))
        .unwrap();
    let original = model.document.clone();
    let output = dir.path().join("out");
    let snapshot = TransferSnapshot::new(model.document, model.resources, vec![]).unwrap();
    assert!(
        snapshot.spine_issues().is_empty(),
        "{:?}",
        snapshot.spine_issues()
    );
    snapshot.publish(TransferFormat::Spine, &output).unwrap();
    assert_eq!(original.mesh_order().len(), 2);
    let skeleton: Value =
        serde_json::from_slice(&fs::read(output.join("skeleton.json")).unwrap()).unwrap();
    let slots = skeleton["slots"].as_array().unwrap();
    assert_eq!(slots.len(), 2);
    let skin = |name: &str| {
        skeleton["skins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .unwrap()
    };
    for (i, s) in slots.iter().enumerate() {
        let name = s["name"].as_str().unwrap();
        let attachment = &skin("pair")["attachments"][name]["legs"];
        assert_eq!(
            skin("alternate")["attachments"][name]["legs"]["type"],
            if i == 0 { "mesh" } else { "point" }
        );
        assert_eq!(attachment["hull"], 3);
        assert_eq!(attachment["triangles"].as_array().unwrap().len(), 3);
        assert_eq!(
            attachment["path"],
            skin("pair")["attachments"]["legs"]["legs"]["path"]
        );
        let bone = if i == 0 { "left" } else { "right" };
        for vertex in attachment["vertices"].as_array().unwrap().chunks_exact(5) {
            assert_eq!(vertex[0], 1);
            assert_eq!(
                skeleton["bones"][vertex[1].as_u64().unwrap() as usize]["name"],
                bone
            );
            assert_eq!(vertex[4], 1.0);
        }
        let motion = &skeleton["animations"]["move"];
        assert_eq!(
            motion["slots"][name]["attachment"],
            motion["slots"]["legs"]["attachment"]
        );
        let keys = &motion["attachments"]["pair"][name]["legs"]["deform"];
        let values = keys[1]["vertices"].as_array().unwrap();
        assert_eq!(values.len(), 6);
        for pair in values.chunks_exact(2) {
            assert_eq!(pair[0].as_f64(), Some(if i == 0 { 1. } else { 3. }));
            assert_eq!(pair[1].as_f64(), Some(if i == 0 { 2. } else { 4. }));
        }
    }
    if oracle {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let run = std::process::Command::new("node")
            .current_dir(root)
            .arg("crates/zipzi-spine/tests/support/spine_export_oracle.mjs")
            .arg(dir.path().join("actor"))
            .arg(output.join("skeleton"))
            .arg(dir.path())
            .arg("--islands")
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
    let reopened = importer
        .import_spine(&output.join("skeleton.json"))
        .unwrap();
    assert_eq!(reopened.document.mesh_order().len(), 3);

    // The PSD workflow animates standalone meshes. Import the same geometry with
    // its redundant slot folded, then verify both exported slots have setup attachments.
    let mut rigid_slot = input;
    rigid_slot["skins"].as_array_mut().unwrap().truncate(1);
    rigid_slot["skins"][0]["name"] = json!("default");
    rigid_slot["animations"]["move"]
        .as_object_mut()
        .unwrap()
        .remove("slots");
    rigid_slot["animations"]["move"]
        .as_object_mut()
        .unwrap()
        .remove("attachments");
    fs::write(dir.path().join("actor.json"), rigid_slot.to_string()).unwrap();
    let merged = importer
        .import_spine_with_options(&dir.path().join("actor.json"), true)
        .unwrap();
    assert!(merged.document.slot_order().is_empty());
    let encoded = zipzi_spine::export::build(&merged.document).unwrap();
    let data: Value = serde_json::from_str(&encoded.skeleton).unwrap();
    assert_eq!(data["slots"].as_array().unwrap().len(), 2);
    for s in data["slots"].as_array().unwrap() {
        assert_eq!(s["attachment"], s["name"]);
        let name = s["name"].as_str().unwrap();
        assert_eq!(data["skins"][0]["attachments"][name][name]["hull"], 3);
    }
}

#[test]
#[ignore = "requires the local Xingdengbao native projects"]
fn xingdengbao_preflight_identifies_the_six_connected_meshes_with_holes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/local/xingdengbao");
    let dir = tempfile::tempdir().unwrap();
    let io = ProjectIo::new(dir.path(), ResourceStore::default());
    for (file, blocked) in [
        ("xingdengbao-idle.zipzi", false),
        ("xingdengbao-idle-hair-v2.zipzi", true),
        ("xingdengbao-idle-hair-v3.zipzi", true),
    ] {
        let saved = io.load(&root.join(file), || true).unwrap();
        let snapshot = TransferSnapshot::new(saved.document, saved.resources, vec![]).unwrap();
        let issues = snapshot.spine_issues();
        if blocked {
            assert_eq!(issues.len(), 6);
            assert!(issues
                .iter()
                .all(|issue| issue.code == "SPINE_MESH_MULTIPLE_BOUNDARIES"
                    && issue.details["boundary_count"] >= 2
                    && snapshot.document().mesh(&issue.object_id).is_some()));
        } else {
            assert!(issues.is_empty());
            snapshot
                .publish(TransferFormat::Spine, &dir.path().join("actor"))
                .unwrap();
        }
    }
}

#[test]
fn final_pose_bakes_holes_deforms_sequence_and_events_without_changing_strict_export() {
    let dir = tempfile::tempdir().unwrap();
    let importer = ProjectImporter::default();
    for (n, c) in [("a1", [255, 0, 0, 255]), ("a2", [0, 0, 255, 255])] {
        let image = importer
            .resources
            .prepare_rgba(4, 4, c.repeat(16).into())
            .unwrap()
            .read_asset()
            .unwrap();
        fs::write(dir.path().join(format!("{n}.png")), image.bytes).unwrap();
    }
    let input = json!({
        "skeleton":{"spine":"4.3.26"},
        "bones":[{"name":"root"},{"name":"handle","parent":"root","rotation":45}],
        "slots":[{"name":"ring","bone":"handle","attachment":"ring"},{"name":"fx","bone":"root","attachment":"sprite"}],
        "skins":[{"name":"default","attachments":{
            "ring":{"ring":{"type":"mesh","path":"a1","uvs":[0,0,1,0,1,1,0,1,0.25,0.25,0.75,0.25,0.75,0.75,0.25,0.75],
             "vertices":[-2,2,2,2,2,-2,-2,-2,-1,1,1,1,1,-1,-1,-1],
             "triangles":[0,1,4,4,1,5,1,2,5,5,2,6,2,3,6,6,3,7,3,0,7,7,0,4]}},
            "fx":{"sprite":{"path":"a","width":4,"height":4,"sequence":{"count":2,"start":1}}}
        }}],
        "events":{"hit":{}},
        "animations":{"spin":{
          "bones":{"root":{"rotate":[{"value":0},{"time":1,"value":90}]}},
          "events":[{"time":0.2,"name":"hit"}],
          "attachments":{"default":{
            "ring":{"ring":{"deform":[{},{"time":1,"vertices":[1,0]}]}},
            "fx":{"sprite":{"sequence":[{"index":0},{"time":0.5,"index":1}]}}
          }}
        }}
    });
    fs::write(
        dir.path().join("source.atlas"),
        "a1.png\nsize: 4,4\na1\nbounds: 0,0,4,4\n\na2.png\nsize: 4,4\na2\nbounds: 0,0,4,4\n",
    )
    .unwrap();
    let path = dir.path().join("source.json");
    fs::write(&path, input.to_string()).unwrap();
    let actor = importer.import_spine(&path).unwrap();
    let mut snapshot = TransferSnapshot::new(actor.document, actor.resources, vec![path]).unwrap();
    assert!(snapshot
        .spine_issues()
        .iter()
        .any(|i| i.code == "SPINE_MESH_MULTIPLE_BOUNDARIES"));
    snapshot.set_spine_baking(true);
    let budget = zipzi_project::ImageMemoryBudget::default();
    assert_eq!(
        snapshot.prepare_spine(&budget, || false).unwrap_err().code,
        "CANCELLED"
    );
    snapshot.prepare_spine(&budget, || true).unwrap();
    let dest = dir.path().join("baked");
    snapshot.publish(TransferFormat::Spine, &dest).unwrap();
    let data: Value =
        serde_json::from_slice(&fs::read(dest.join("skeleton.json")).unwrap()).unwrap();
    let anim = &data["animations"]["spin"];
    assert_eq!(anim["events"][0]["name"], "hit");
    assert!(anim["attachments"]["default"].is_object());
    assert!(anim["slots"]
        .as_object()
        .unwrap()
        .values()
        .any(|slot| slot["attachment"][1]["name"] == "frame_1"));
    let baked = importer.import_spine(&dest.join("skeleton.json")).unwrap();
    let sample = |doc: &DocumentState, t| {
        let mut player = MotionPreview::new(doc);
        player.set_motion_fades_enabled(false);
        player.schedule_motion(&doc.motion_order()[0], 0.).unwrap();
        player.advance_to_with_progress(t, |_, _| true).unwrap();
        let frame = player.evaluate_drawables().unwrap();
        frame
            .drawables
            .into_iter()
            .find(|d| d.positions.len() == 8)
            .unwrap()
            .positions
    };
    for t in [0., 0.5, 1.] {
        let expected = sample(snapshot.document(), t);
        // Read the exported clip at its local time. Scheduling another player
        // would apply the native host's first simulation tick a second time.
        let mut local = MotionEditingPreview::new(&baked.document);
        local
            .sample_clip(baked.document.motion(&baked.document.motion_order()[0]), t)
            .unwrap();
        let actual = local
            .evaluate_drawables()
            .unwrap()
            .drawables
            .into_iter()
            .find(|d| d.positions.len() == 8)
            .unwrap()
            .positions;
        for (a, b) in actual.iter().zip(expected) {
            assert!((a.x - b.x).hypot(a.y - b.y) < 0.005, "{a:?} {b:?} at {t}");
        }
    }
    snapshot.set_spine_baking(false);
    assert!(snapshot.check_export(TransferFormat::Spine).is_err());
}

#[test]
#[ignore = "requires models/local/demon_slayer_2k/demon_slayer_2k.zipzi"]
fn demon_slayer_final_pose_publication_and_playback() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../models/local/demon_slayer_2k/demon_slayer_2k.zipzi");
    let dir = tempfile::tempdir().unwrap();
    let store = ResourceStore::default();
    let loaded = ProjectIo::new(dir.path(), store.clone())
        .load(&path, || true)
        .unwrap();
    let mut snapshot =
        TransferSnapshot::new(loaded.document, loaded.resources, vec![path]).unwrap();
    assert_eq!(
        snapshot
            .check_export(TransferFormat::Spine)
            .unwrap_err()
            .code,
        "FUNCTION_EXPORT_UNSUPPORTED"
    );
    snapshot.set_spine_baking(true);
    snapshot.prepare_spine(store.budget(), || true).unwrap();
    let dest = dir.path().join("output");
    snapshot.publish(TransferFormat::Spine, &dest).unwrap();
    // Hidden blink states can have valid vertices but no setup draw indices.
    let json: Value =
        serde_json::from_slice(&fs::read(dest.join("skeleton.json")).unwrap()).unwrap();
    let mut eyes = 0;
    for (name, slot) in json["skins"][0]["attachments"].as_object().unwrap() {
        for attachment in slot.as_object().unwrap().values() {
            let triangles = attachment["triangles"].as_array().unwrap();
            assert!(!triangles.is_empty(), "{name}");
            if name.contains("eyes_") {
                assert_eq!(triangles.len(), 6, "{name}");
                eyes += 1;
            }
        }
    }
    assert_eq!(eyes, 54);
    // Nezuko changes sprites on frame 90. No opacity ramp before the swap.
    for name in ["Idle_Master", "Idle_Dramatic", "Sub_Nezuko_Demon"] {
        let slots = &json["animations"][name]["slots"];
        for id in ["08a_demon_f1", "08b_demon_f2"] {
            assert!(slots[id]["attachment"]
                .as_array()
                .unwrap()
                .iter()
                .any(|k| k["time"] == 3.0));
            assert!(slots[id].get("rgba").is_none());
            assert!(slots[id].get("alpha").is_none());
        }
    }
    drop(json);
    let baked = ProjectImporter::default()
        .import_spine(&dest.join("skeleton.json"))
        .unwrap()
        .document;
    let source = snapshot.document();
    let mut local = MotionEditingPreview::new(&baked);
    let visible = |frame: zipzi_core::DrawableFrame| {
        let mut draws: Vec<_> = frame
            .drawables
            .into_iter()
            .filter(|d| d.visible && d.enabled && d.opacity > 0.)
            .collect();
        draws.sort_by_key(|d| d.render_order);
        draws
    };
    for id in source.motion_order() {
        let clip = source.motion(id).unwrap();
        for expression in std::iter::once(None).chain(
            source
                .expression_order()
                .iter()
                .filter(|_| clip.looping)
                .map(Some),
        ) {
            let mut player = MotionPreview::new(source);
            player.set_motion_fades_enabled(false);
            player.schedule_motion(id, 0.).unwrap();
            let mut name = clip.name.clone();
            if let Some(e) = expression {
                player.schedule_expression(e, 0.).unwrap();
                name.push_str(" + ");
                name.push_str(&source.expression(e).unwrap().name);
            }
            let output = baked
                .motion_order()
                .iter()
                .filter_map(|id| baked.motion(id))
                .find(|m| m.name == name)
                .unwrap();
            assert_eq!(clip.playback_period(), output.playback_period());
            for frame in [0, 15, 57, 90, 153, 180] {
                let time = frame as f32 / clip.fps;
                player.advance_to_with_progress(time, |_, _| true).unwrap();
                local.sample_clip(Some(output), time).unwrap();
                let expected = visible(player.evaluate_drawables().unwrap());
                let actual = visible(local.evaluate_drawables().unwrap());
                assert_eq!(expected.len(), actual.len(), "{name} at {time}");
                for (a, b) in expected.iter().zip(actual) {
                    assert_eq!(a.positions.len(), b.positions.len(), "{name} at {time}");
                    assert!((a.opacity - b.opacity).abs() < 0.0021);
                    for (p, q) in a.positions.iter().zip(b.positions) {
                        assert!(
                            (p.x - q.x).hypot(p.y - q.y) < 0.01,
                            "{name} at {time}: {p:?} vs {q:?}"
                        );
                    }
                }
            }
        }
    }
}
