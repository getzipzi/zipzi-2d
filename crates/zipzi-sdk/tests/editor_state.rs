use crate::support::{archive, roundtrip};
use zipzi_core::state::RootDomain;
use zipzi_core::{
    document::{EditorState, ObjectEditorState},
    Canvas, Part, Transform, Vec2,
};
use zipzi_sdk::AuthoringSession;

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}
fn session() -> AuthoringSession {
    let mut s = crate::support::empty_session(id(1), Canvas::new(100., 100., Vec2::default(), 1.));
    s.edit("Fixture", |e| {
        crate::support::insert_fixture_part(
            e,
            Part {
                id: id(2),
                enabled: false,
                ..Default::default()
            },
        )?;
        crate::support::insert_transform(
            e,
            Transform {
                id: id(3),
                ..Default::default()
            },
        )
    })
    .unwrap();
    s
}

#[test]
fn flag_receipts_exclude_unchanged_peer_flags() {
    let mut s = session();
    let mut state = s.snapshot().document().editor_state().clone();
    state.objects.insert(
        id(3),
        ObjectEditorState {
            locked: true,
            ..Default::default()
        },
    );
    s.edit("Lock peer", |e| e.replace_editor_state(state.clone()))
        .unwrap();
    state.objects.insert(
        id(2),
        ObjectEditorState {
            locked: true,
            ..Default::default()
        },
    );
    let (_, receipt) = s
        .edit("Lock Part", |e| e.replace_editor_state(state))
        .unwrap();
    assert!(receipt.writes.root_changed(RootDomain::EditorState));
    assert!(receipt.writes.records().is_empty());
    s.undo(s.version()).unwrap();
    assert!(!s.snapshot().document().editor_state().get(&id(2)).locked);
    assert!(s.snapshot().document().editor_state().get(&id(3)).locked);
    s.redo(s.version()).unwrap();
    assert!(s.snapshot().document().editor_state().get(&id(2)).locked);
}

#[test]
fn flag_receipts_exclude_unchanged_bone_display() {
    let mut s = session();
    s.edit("Bone", |e| {
        e.create_bone(
            None,
            zipzi_core::skeleton::Bone {
                id: id(4),
                length: 192.,
                ..Default::default()
            },
        )
    })
    .unwrap();
    let mut state = s.snapshot().document().editor_state().clone();
    state.objects.insert(
        id(2),
        ObjectEditorState {
            locked: true,
            ..Default::default()
        },
    );
    let (_, receipt) = s
        .edit("Lock Part", |e| e.replace_editor_state(state))
        .unwrap();
    assert!(receipt.writes.root_changed(RootDomain::EditorState));
    assert!(receipt.writes.records().is_empty());
    s.undo(s.version()).unwrap();
    assert!(!s.snapshot().document().editor_state().get(&id(2)).locked);
    assert_eq!(s.snapshot().document().bone(&id(4)).unwrap().length, 192.);
    s.redo(s.version()).unwrap();
    assert!(s.snapshot().document().editor_state().get(&id(2)).locked);
}

#[test]
fn unified_flags_are_atomic_sparse_metadata_with_history_and_cleanup() {
    let mut s = session();
    let frame = crate::support::frame(s.snapshot(), &Default::default()).unwrap();
    let baseline = s.snapshot().document().editor_state().clone();
    let mut state = baseline.clone();
    state.objects.insert(
        id(2),
        ObjectEditorState {
            hidden_in_editor: true,
            locked: true,
            display_color: None,
        },
    );
    state.objects.insert(id(3), ObjectEditorState::default());
    s.edit("Hide and lock", |e| e.replace_editor_state(state))
        .unwrap();
    assert_eq!(s.snapshot().document().editor_state().objects.len(), 1);
    assert_eq!(
        frame.drawables,
        crate::support::frame(s.snapshot(), &Default::default())
            .unwrap()
            .drawables
    );
    let bytes =
        archive::native_bytes_with_resources(s.snapshot().document(), s.snapshot().resources());
    let wire = archive::project_json(&bytes);
    assert_eq!(
        wire["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    assert!(wire["document"].get("object_locks").is_none());
    assert!(wire["document"].get("deformer_display").is_none());
    let loaded = archive::load_native(&bytes).unwrap();
    assert_eq!(
        loaded.editor_state(),
        s.snapshot().document().editor_state()
    );
    assert!(!loaded.part(&id(2)).unwrap().enabled);
    s.undo(s.version()).unwrap();
    assert_eq!(s.snapshot().document().editor_state(), &baseline);
    s.redo(s.version()).unwrap();
    assert_eq!(
        frame.drawables,
        crate::support::frame(s.snapshot(), &Default::default())
            .unwrap()
            .drawables
    );
    let history = {
        let history = s.history_state();
        (history.undo_steps, history.redo_steps)
    };
    let mut invalid = s.snapshot().document().editor_state().clone();
    invalid.objects.insert(
        id(99),
        ObjectEditorState {
            locked: true,
            ..Default::default()
        },
    );
    assert!(s
        .edit("Invalid", |e| e.replace_editor_state(invalid))
        .is_err());
    assert_eq!(
        {
            let history = s.history_state();
            (history.undo_steps, history.redo_steps)
        },
        history
    );
    assert_eq!(
        s.edit("Erase locked", |e| {
            let state = e.read_document()?;
            let target = state.deletion_target(
                if id(2) == id(2) {
                    zipzi_contract::authoring::ObjectKind::Part
                } else {
                    zipzi_contract::authoring::ObjectKind::Transform
                },
                &id(2),
            )?;
            e.edit_deletion(
                &zipzi_core::document::DeletionRequest {
                    roots: vec![target],
                    ..Default::default()
                },
                Default::default(),
                &Default::default(),
            )
            .map(|_| ())
        })
        .unwrap_err()
        .code
        .as_str(),
        "OBJECT_LOCKED"
    );
    let mut unlocked = s.snapshot().document().editor_state().clone();
    unlocked.objects.get_mut(&id(2)).unwrap().locked = false;
    s.edit("Unlock", |e| e.replace_editor_state(unlocked))
        .unwrap();
    s.edit("Erase", |e| {
        let state = e.read_document()?;
        let target = state.deletion_target(
            if id(2) == id(2) {
                zipzi_contract::authoring::ObjectKind::Part
            } else {
                zipzi_contract::authoring::ObjectKind::Transform
            },
            &id(2),
        )?;
        e.edit_deletion(
            &zipzi_core::document::DeletionRequest {
                roots: vec![target],
                ..Default::default()
            },
            Default::default(),
            &Default::default(),
        )
        .map(|_| ())
    })
    .unwrap();
    assert_eq!(s.snapshot().document().editor_state(), &baseline);
    s.undo(s.version()).unwrap();
    assert!(
        s.snapshot()
            .document()
            .editor_state()
            .get(&id(2))
            .hidden_in_editor
    );
    assert!(!s.snapshot().document().editor_state().get(&id(2)).locked);
}

#[test]
fn retired_fields_and_malformed_editor_state_are_rejected() {
    let s = session();
    let bytes = archive::native_bytes(s.snapshot().document());
    let mut wire = archive::project_json(&bytes);
    for (field, value) in [
        ("object_locks", serde_json::json!({"objects":[id(2)]})),
        ("deformer_display", serde_json::json!({"hidden":[id(3)]})),
    ] {
        wire["document"][field] = value;
        assert!(archive::load_native(&archive::replace_project_json(&bytes, &wire)).is_err());
        wire["document"].as_object_mut().unwrap().remove(field);
    }
    for invalid in [
        serde_json::json!({"rotation_bone_lengths":{id(3):192.}}),
        serde_json::json!({"rotation_bone_reference_scales":{id(3):2.}}),
        serde_json::json!({"rotation_bone_angle_offsets":{id(3):90.}}),
        serde_json::json!(null),
        serde_json::json!({"objects":{id(99):{"locked":true}}}),
        serde_json::json!({"objects":{id(2):{"enabled":false}}}),
        serde_json::json!({"objects":{id(2):{"hidden_in_editor":"false"}}}),
    ] {
        wire["document"]["editor_state"] = invalid;
        assert!(archive::load_native(&archive::replace_project_json(&bytes, &wire)).is_err());
    }
    wire["document"]["editor_state"] = serde_json::json!({"objects":{id(2):{"locked":true}}});
    wire["format_version"] = 9.into();
    assert!(archive::load_native(&archive::replace_project_json(&bytes, &wire)).is_err());
}

#[test]
fn noops_and_invalid_batches_preserve_redo_and_runtime_cache() {
    let mut s = session();
    let frame = crate::support::frame(s.snapshot(), &Default::default()).unwrap();
    let before = s.snapshot().content_id();
    let baseline = s.snapshot().document().editor_state().clone();
    let mut state = baseline.clone();
    state.objects.insert(
        id(2),
        ObjectEditorState {
            locked: true,
            hidden_in_editor: true,
            display_color: None,
        },
    );
    s.edit("Editor flags", |e| e.replace_editor_state(state.clone()))
        .unwrap();
    assert_ne!(s.snapshot().content_id(), before);
    s.undo(s.version()).unwrap();
    let history = {
        let history = s.history_state();
        (history.undo_steps, history.redo_steps)
    };
    let version = s.version();
    let mut invalid = state.clone();
    invalid.objects.insert(
        id(99),
        ObjectEditorState {
            locked: true,
            ..Default::default()
        },
    );
    assert!(s
        .edit("Invalid batch", |e| e.replace_editor_state(invalid))
        .is_err());
    assert_eq!(s.version(), version);
    assert_eq!(
        {
            let history = s.history_state();
            (history.undo_steps, history.redo_steps)
        },
        history
    );
    // Explicit defaults canonicalize to the same empty state and preserve redo.
    let defaults = EditorState {
        objects: [(id(2), ObjectEditorState::default())].into(),
        ..baseline
    };
    assert!(s
        .edit("No-op", |e| e.replace_editor_state(defaults))
        .unwrap()
        .1
        .writes
        .is_empty());
    assert_eq!(
        {
            let history = s.history_state();
            (history.undo_steps, history.redo_steps)
        },
        history
    );
    s.redo(s.version()).unwrap();
    let history = {
        let history = s.history_state();
        (history.undo_steps, history.redo_steps)
    };
    assert!(s
        .edit("No-op", |e| e.replace_editor_state(state))
        .unwrap()
        .1
        .writes
        .is_empty());
    assert_eq!(
        {
            let history = s.history_state();
            (history.undo_steps, history.redo_steps)
        },
        history
    );
    assert_eq!(
        frame.drawables,
        crate::support::frame(s.snapshot(), &Default::default())
            .unwrap()
            .drawables
    );
}

#[test]
fn saving_both_flags_roundtrips_and_establishes_history_clean_baseline() {
    struct Temp(std::path::PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = Temp(
        std::env::temp_dir().join(format!("zipzi-editor-state-{}-{nonce}", std::process::id())),
    );
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("state.zipzi");
    let mut s = session();
    let io = zipzi_project::ProjectIo::new(&dir.0, Default::default());
    s.save_as(&io, &path, None, || true).unwrap();
    assert!(!s.is_dirty());
    let state = EditorState {
        objects: [(
            id(3),
            ObjectEditorState {
                locked: true,
                hidden_in_editor: true,
                display_color: None,
            },
        )]
        .into(),
        ..s.snapshot().document().editor_state().clone()
    };
    s.edit("Editor state", |e| e.replace_editor_state(state.clone()))
        .unwrap();
    assert!(s.is_dirty());
    s.save(&io, || true).unwrap();
    assert!(!s.is_dirty());
    s.undo(s.version()).unwrap();
    assert!(s.is_dirty());
    s.redo(s.version()).unwrap();
    assert!(!s.is_dirty());
    let (reopened, _) = AuthoringSession::open(&io, &path, || true).unwrap();
    assert_eq!(reopened.snapshot().document().editor_state(), &state);
}

#[test]
fn zero_length_is_geometric_and_later_edits_roundtrip_without_display_fields() {
    use zipzi_core::skeleton::{Bone, BoneLocal, Inherit};
    let mut session = session();
    session
        .edit("Bone", |e| {
            e.create_bone(
                Some(id(2).into()),
                Bone {
                    id: id(4),
                    runtime_id: "Head".into(),
                    inherit: Inherit::Direction,
                    base_angle: 21.,
                    setup: BoneLocal {
                        x: 0.1250000001,
                        y: 14.,
                        rotation: -3.,
                        scale_x: 2.,
                        scale_y: 2.,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
        })
        .unwrap();
    let before = crate::support::frame(session.snapshot(), &Default::default()).unwrap();
    let mut bone = session.snapshot().document().bone(&id(4)).unwrap().clone();
    assert_eq!(bone.length, 0.);
    assert_ne!(before.bones[0].x_axis, [0., 0.]);
    bone.length = 192.;
    session
        .edit("Length", |e| e.set_bone_definition(bone.clone()))
        .unwrap();
    assert_eq!(
        crate::support::frame(session.snapshot(), &Default::default())
            .unwrap()
            .bones,
        before.bones
    );
    let saved = roundtrip(session.snapshot());
    assert_eq!(saved.document().bone(&id(4)), Some(&bone));
    let wire = archive::project_json(&archive::native_bytes(saved.document()));
    for field in [
        "rotation_bone_lengths",
        "rotation_bone_angle_offsets",
        "rotation_bone_reference_scales",
    ] {
        assert!(wire["document"]["editor_state"].get(field).is_none());
    }
    session.undo(session.version()).unwrap();
    assert_eq!(
        session.snapshot().document().bone(&id(4)).unwrap().length,
        0.
    );
    session.redo(session.version()).unwrap();
    assert_eq!(session.snapshot().document().bone(&id(4)), Some(&bone));
    let (copied, _) = session
        .edit("Copy", |e| e.duplicate_bone_subtree(&id(4)))
        .unwrap();
    let copied = session.snapshot().document().bone(&copied).unwrap();
    assert_eq!(
        (copied.length, copied.setup, copied.base_angle),
        (bone.length, bone.setup, bone.base_angle)
    );
}
