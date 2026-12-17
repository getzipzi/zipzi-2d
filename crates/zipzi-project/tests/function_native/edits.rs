//! Check cross-call edits at the native archive boundary.
use super::*;
use zipzi_core::document::{
    DeletionKind, DeletionObject, DeletionRequest, DeletionTarget, MotionEdit, MotionSourceRange,
};

fn linked_pair() -> (
    zipzi_project::LoadedProject,
    DocumentState,
    String,
    &'static str,
) {
    let base = load_native_with_resources(BLINK).unwrap();
    let (state, happy) = duplicate_blink(&base.document);
    let idle = base.document.motion_order()[0].clone();
    let source = &state.motion(&idle).unwrap().tracks[0].id;
    let other = &state.motion(happy).unwrap().tracks[0].id;
    let linked = prepare(&state, |b| b.link_motion_curve(happy, other, Some(source)));
    (base, linked, idle, happy)
}

#[test]
fn removed_caller_does_not_limit_the_remaining_curve() {
    let (base, linked, idle, happy) = linked_pair();
    let state = prepare(&linked, |b| {
        b.edit_motion(MotionEdit::DeleteClip { id: idle.clone() })
    });
    let mut clip = state.motion(happy).unwrap().clone();
    let end = clip.duration + 2.;
    clip.duration = end;
    std::sync::Arc::make_mut(&mut clip.tracks[0].segments)[0]
        .end
        .time = end;
    let edited = prepare(&state, |b| b.replace_authored_motion(clip));
    verify_function_archive(&edited, &base.resources);
}

#[test]
fn deleting_an_imported_motion_preserves_keys_outside_playback() {
    let base = load_native_with_resources(BLINK).unwrap();
    let idle = base.document.motion_order()[0].clone();
    let mut clip = base.document.motion(&idle).unwrap().clone();
    clip.set_source_key_range(MotionSourceRange {
        start: -1.,
        end: clip.duration + 1.,
    });
    clip.tracks[0].initial.time = -0.5;
    std::sync::Arc::make_mut(&mut clip.tracks[0].segments)[0]
        .end
        .time = clip.duration + 0.5;
    let state = prepare(&base.document, |b| b.replace_authored_motion(clip));
    let base =
        load_native_with_resources(&native_bytes_with_resources(&state, &base.resources)).unwrap();
    let state = &base.document;
    let edited = prepare(state, |b| {
        b.edit_motion(MotionEdit::DeleteClip { id: idle.clone() })
    });
    verify_function_archive(&edited, &base.resources);
}

fn delete_key(id: String) -> DeletionRequest {
    DeletionRequest {
        roots: vec![DeletionTarget::Record(DeletionObject {
            kind: DeletionKind::MotionKey,
            id,
            owner_id: None,
        })],
        ..Default::default()
    }
}

#[test]
fn deleting_a_shared_key_reports_and_edits_both_local_keys() {
    let (base, linked, idle, happy) = linked_pair();
    let keys = [idle.as_str(), happy].map(|id| {
        linked.motion(id).unwrap().tracks[0].segments[0]
            .end
            .id
            .clone()
    });
    for key in &keys {
        let request = delete_key(key.clone());
        let mut draft = linked.builder();
        let result = draft
            .edit_deletion(&request, Default::default(), &Default::default())
            .unwrap();
        assert_eq!(result.report.requested.len(), 1);
        for local in &keys {
            assert!(result.report.removed.iter().any(|r| r.object.id == *local));
        }
        let frozen = draft.freeze().unwrap();
        for id in [idle.as_str(), happy] {
            assert!(frozen.writes.records().iter().any(|r| r.id == id));
            assert!(frozen.state.motion(id).unwrap().tracks[0]
                .segments
                .is_empty());
        }
        verify_function_archive(&frozen.state, &base.resources);
    }
}

#[test]
fn a_locked_peer_blocks_both_transfer_and_deletion() {
    let (_, linked, idle, happy) = linked_pair();
    let key = linked.motion(&idle).unwrap().tracks[0].segments[0]
        .end
        .id
        .clone();
    let peer = &linked.motion(happy).unwrap().tracks[0];
    let mut editor = linked.editor_state().clone();
    let locked = &peer.segments[0].end.id;
    editor.objects.entry(locked.clone()).or_default().locked = true;
    let state = prepare(&linked, |b| b.set_editor_state(editor));
    let request = delete_key(key.clone());
    let report = state
        .analyze_deletion(&request, Default::default(), &Default::default())
        .unwrap();
    assert!(report.blockers.iter().any(|b| &b.source_id == locked));
    let mut draft = state.builder();
    assert_eq!(
        draft
            .edit_deletion(&request, Default::default(), &Default::default())
            .unwrap_err()
            .code,
        "OBJECT_LOCKED"
    );
    assert!(draft.freeze().is_err());
    let mut draft = state.builder();
    assert_eq!(
        draft
            .edit_motion(MotionEdit::TransferKeys {
                ids: vec![key],
                destination_track: peer.id.clone(),
                time_offset: -0.5,
                copy: false,
            })
            .unwrap_err()
            .code,
        "OBJECT_LOCKED"
    );
    assert!(draft.freeze().is_err());
}

#[test]
fn moving_between_linked_tracks_retimes_once_in_either_id_order() {
    let (base, linked, idle, happy) = linked_pair();
    for (from, to) in [(idle.as_str(), happy), (happy, idle.as_str())] {
        let source = &linked.motion(from).unwrap().tracks[0];
        let dest = &linked.motion(to).unwrap().tracks[0];
        let state = prepare(&linked, |b| {
            b.edit_motion(MotionEdit::TransferKeys {
                ids: vec![source.segments[0].end.id.clone()],
                destination_track: dest.id.clone(),
                time_offset: -0.5,
                copy: false,
            })
        });
        let reopened = load_native(&upgrade(&state, &base.resources)).unwrap();
        for id in [from, to] {
            let track = &reopened.motion(id).unwrap().tracks[0];
            assert_eq!(track.segments.len(), 1);
            assert_eq!(track.segments[0].end.time, 0.5);
            assert_eq!(
                track.segments[0].end.id,
                linked.motion(id).unwrap().tracks[0].segments[0].end.id
            );
            assert_eq!(reopened.motion_curve_users(&track.id).unwrap().len(), 2);
        }
    }
}

#[test]
fn v48_expression_track_ids_are_local_to_the_private_scene() {
    let mut legacy = project_json(BLINK);
    let mut scene = legacy["document"]["motions"][0].clone();
    scene["tracks"][0]["id"] = json!("81000000-0000-4000-8000-000000000010");
    scene["tracks"][0]["initial"]["id"] = json!("81000000-0000-4000-8000-000000000011");
    scene["tracks"][0]["segments"] = json!([]);
    let expressions = (1..=2)
        .map(|i| {
            let id = format!("81000000-0000-4000-8000-00000000000{i}");
            scene["id"] = json!(id);
            scene["name"] = json!(format!("scene{i}"));
            json!({
                "id": id,
                "name": format!("exp{i}"),
                "file_type": null, "fade_in": null, "fade_out": null,
                "entries": [],
                "extensions": {"ZipziSourceScene": scene},
                "opaque_source_ids": null
            })
        })
        .collect::<Vec<_>>();
    legacy["document"]["expressions"] = json!(expressions);
    let base = load_native_with_resources(&replace_project_json(BLINK, &legacy)).unwrap();
    let doc = &base.document;
    let definitions: Vec<_> = doc
        .expression_order()
        .iter()
        .map(|id| {
            &doc.expression_motion_source(id)
                .unwrap()
                .curves
                .iter()
                .next()
                .unwrap()
                .call
                .function_id
        })
        .collect();
    assert_ne!(definitions[0], definitions[1]);
    verify_function_archive(doc, &base.resources);

    // Early v53 writers coalesced these exact local IDs. The old file should
    // open, and editing one expression must not affect the other one.
    let bytes = upgrade(doc, &base.resources);
    let mut wire = project_json(&bytes);
    let graph = &mut wire["document"]["function_graph"];
    let local = "curve/81000000-0000-4000-8000-000000000010";
    graph["functions"][local] = graph["functions"][definitions[0]].clone();
    for (id, def) in doc.expression_order().iter().zip(definitions) {
        graph["functions"].as_object_mut().unwrap().remove(def);
        let root = graph["instances"][id]["function_id"]
            .as_str()
            .unwrap()
            .to_owned();
        graph["functions"][root]["calls"][0]["function_id"] = json!(local);
    }
    let recovered = load_native_with_resources(&replace_project_json(&bytes, &wire)).unwrap();
    let first = &doc.expression_order()[0];
    let second = &doc.expression_order()[1];
    let mut changed = recovered.document.expression(second).unwrap().clone();
    changed.source_scene_mut().unwrap().tracks[0].initial.value = 0.125;
    let edited = prepare(&recovered.document, |b| b.replace_expression(changed));
    assert_eq!(edited.expression(first), doc.expression(first));
    assert_ne!(edited.expression(second), doc.expression(second));
    verify_function_archive(&edited, &recovered.resources);
}

#[test]
fn blend_interpolation_is_read_only_even_near_a_unique_sample() {
    use zipzi_core::evaluation::*;
    let mut wire = project_json(SHARED);
    wire["document"]["parameters"][1]["decimal_places"] = json!(7);
    wire["document"]["blend_key_tables"][0]["samples"][1]["value"] = json!(0.000002);
    let doc = load_native(&replace_project_json(SHARED, &wire)).unwrap();
    let binding = doc.blend_binding(&doc.blend_binding_order()[0]).unwrap();
    let table = doc.blend_key_table(&binding.key_table_id).unwrap();
    let resolve = |v| {
        let preview = zipzi_core::PreviewValues::from([(table.parameter_id.clone(), v)]);
        let pose = authoring_parameter_values(&doc, &preview).unwrap();
        resolve_blend_edit_target(&doc, &binding.target_id, &pose, Some(&binding.id), None)
    };
    assert!(resolve(0.).unwrap().is_none());
    assert_eq!(resolve(0.000002).unwrap().unwrap().1, 1);
    for v in [0.0000005, 0.0000015] {
        assert_eq!(resolve(v).unwrap_err().code, "BLEND_SAMPLE_REQUIRED");
    }
}

#[test]
fn v53_rejects_numeric_coordinates_beside_sample_ids() {
    let base = load_native_with_resources(BLINK).unwrap();
    let bytes = upgrade(&base.document, &base.resources);
    let name = &base
        .document
        .mesh_grid(&base.document.binding_order()[0])
        .unwrap()
        .call
        .function_id;
    let mut wire = project_json(&bytes);
    wire["document"]["function_graph"]["functions"][name]["keyforms"][0]["keys"] = json!([0.78]);
    assert_eq!(
        load_native(&replace_project_json(&bytes, &wire))
            .unwrap_err()
            .code,
        "INVALID_PROJECT"
    );
}

#[test]
fn conflicting_removals_from_two_calls_do_not_overwrite_each_other() {
    use zipzi_core::document::MotionContainer;
    let (base, linked, idle, happy) = linked_pair();
    let third = "30000000-0000-4000-8000-000000000100";
    let state = prepare(&linked, |b| {
        b.edit_motion(MotionEdit::DuplicateClip {
            source: idle.clone(),
            id: third.into(),
            name: "Separate".into(),
            registration_id: "30000000-0000-4000-8000-000000000101".into(),
            destination: MotionContainer::Root,
        })
    });
    let track = |id: &str| &state.motion(id).unwrap().tracks[0];
    let mut draft = state.builder();
    let result = draft.edit_motion(MotionEdit::TransferKeys {
        ids: vec![
            track(&idle).initial.id.clone(),
            track(happy).segments[0].end.id.clone(),
        ],
        destination_track: track(third).id.clone(),
        time_offset: 0.25,
        copy: false,
    });
    assert_eq!(result.unwrap_err().code, "CONFLICTING_FUNCTION");
    assert!(draft.freeze().is_err());
    verify_function_archive(&state, &base.resources);
}

#[test]
fn deleting_every_key_only_unbinds_the_selected_track() {
    let (base, linked, idle, happy) = linked_pair();
    let request = DeletionRequest {
        roots: linked.motion(&idle).unwrap().tracks[0]
            .keys()
            .flat_map(|key| delete_key(key.id.clone()).roots)
            .collect(),
        ..Default::default()
    };
    let state = prepare(&linked, |b| {
        b.edit_deletion(&request, Default::default(), &Default::default())
            .map(|_| ())
    });
    assert!(state.motion(&idle).unwrap().tracks.is_empty());
    assert_eq!(state.motion(happy), linked.motion(happy));
    verify_function_archive(&state, &base.resources);
}

#[test]
fn delta_mix_defaults_to_minimum_and_multiply_requires_v59() {
    use zipzi_core::BlendConstraintMix::{Minimum, Multiply};
    let source = load_native_with_resources(SHARED).unwrap();
    let doc = &source.document;
    let id = &doc.blend_binding_order()[0];
    let mut binding = doc.blend_binding(id).unwrap().clone();
    assert_eq!(binding.constraint_mix, Minimum);
    let old = upgrade(doc, &source.resources);
    let mut old_wire = project_json(&old);
    old_wire["format_version"] = json!(58);
    assert_eq!(
        load_native(&replace_project_json(&old, &old_wire))
            .unwrap()
            .blend_binding(id)
            .unwrap()
            .constraint_mix,
        Minimum
    );
    binding.constraint_mix = Multiply;
    let changed = prepare(doc, |b| b.replace_blend_binding(binding.clone()));
    let bytes = upgrade(&changed, &source.resources);
    let reopened = load_native(&bytes).unwrap();
    assert_eq!(reopened.blend_binding(id), Some(&binding));
    let mut wire = project_json(&bytes);
    // This document uses the v59 delta rule and no later optional fields.
    wire["format_version"] = json!(59);
    let v59 = load_native_with_resources(&replace_project_json(&bytes, &wire)).unwrap();
    assert_eq!(v59.document_version, 59);
    assert_eq!(v59.document.blend_binding(id), Some(&binding));
    v56::check_copy(&v59);
    for v in 53..=58 {
        wire["format_version"] = json!(v);
        let error = load_native(&replace_project_json(&bytes, &wire)).unwrap_err();
        // v53–55 reject the staged envelope before decoding the graph.
        if v >= 56 {
            assert_eq!(error.code, "PROJECT_VERSION_REQUIRED", "v{v}: {error:?}");
        }
    }
}
