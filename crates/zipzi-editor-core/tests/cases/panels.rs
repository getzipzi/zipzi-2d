use super::support;
use std::sync::Arc;
use uuid::Uuid;
use zipzi_core::{
    BindingAxis, Canvas, Parameter, Part, PartKeyform, RotationTransform, SceneBinding, SceneTrack,
    Transform, TransformData,
};
use zipzi_editor_core::{Document, EditorCommand, ObjectKind as K, ObjectRef, RelationKind as R};
fn id() -> String {
    Uuid::new_v4().to_string()
}

#[test]
fn parameter_focus_and_binding_navigation_preserve_target_and_preview() -> anyhow::Result<()> {
    let (mut doc, _assets) = support::sample_document_with_binding(true)?;
    let mesh = doc.context().selection.clone().unwrap();
    let p = doc.parameters()[0].id.clone();
    let binding = doc.object_index().bindings[0].reference.clone();
    doc.set_preview_parameter(&p, 0.4)?;
    let index = doc.object_index();
    let history = doc.history_lengths();
    doc.focus_parameter(&p)?;
    assert_eq!(doc.context().selection.as_ref(), Some(&mesh));
    assert_eq!(
        doc.context().inspected,
        Some(ObjectRef::new(K::Parameter, &p))
    );
    doc.navigate(binding.clone())?;
    assert_eq!(doc.context().active_binding.as_ref(), Some(&binding));
    assert_eq!(doc.parameters()[0].value, 0.4);
    doc.preview_keyform(&binding, 1)?;
    assert_eq!(doc.parameters()[0].value, 1.);
    doc.navigate_back()?;
    assert_eq!(doc.context().selection.as_ref(), Some(&mesh));
    assert_eq!(
        doc.context().inspected,
        Some(ObjectRef::new(K::Parameter, &p))
    );
    assert_eq!(doc.parameters()[0].value, 1.);
    assert_eq!(doc.history_lengths(), history);
    assert!(Arc::ptr_eq(&index, &doc.object_index()));
    Ok(())
}
#[test]
fn changing_target_clears_incompatible_binding_without_resetting_parameters() -> anyhow::Result<()>
{
    let (mut doc, _) = support::sample_document_with_bound_and_unbound_layers()?;
    let index = doc.object_index();
    let b = &index.bindings[0];
    let other = doc
        .layers()
        .into_iter()
        .find(|m| m.id != b.target.id)
        .unwrap();
    doc.open_binding(b.reference.clone())?;
    doc.set_preview_parameter(&b.axes[0].parameter_id, 0.7)?;
    doc.select(&other.id)?;
    assert!(doc.context().active_binding.is_none());
    assert_eq!(doc.parameters()[0].value, 0.7);
    assert!(doc.preview_keyform(&b.reference, 0).is_err());
    Ok(())
}
#[test]
fn stored_combinations_and_precision_come_from_one_binding() -> anyhow::Result<()> {
    let (mut doc, _) = support::sample_document_with_nonuniform_parameter_keys()?;
    let index = doc.object_index();
    let b = &index.bindings[0];
    assert_eq!(b.axes.len(), 2);
    assert_eq!(b.points.len(), 9);
    doc.open_binding(b.reference.clone())?;
    doc.preview_keyform(&b.reference, 4)?;
    assert!(doc.parameters().iter().all(|p| p.value == 0.375));
    assert_eq!(doc.context().selection, Some(b.target.clone()));
    assert!(doc.selected_layer().is_none());
    Ok(())
}
#[test]
fn independent_parameter_bindings_stay_separate_and_target_counts_are_deduplicated()
-> anyhow::Result<()> {
    let out = tempfile::tempdir()?;
    let mut sdk = crate::support::fixture_session(
        &id(),
        Canvas::new(256., 256., zipzi_core::Vec2::new(0., 0.), 1.),
    )?;
    let params = [id(), id()];
    let targets = [id(), id()];
    crate::support::publish_fixture(&mut sdk, "independent bindings", |edit| {
        for i in 0..2 {
            edit.create_parameter(Parameter {
                id: params[i].clone(),
                ..Default::default()
            })?;
            crate::support::insert_fixture_part(
                edit,
                Part {
                    id: targets[i].clone(),
                    ..Default::default()
                },
            )?;
            edit.create_scene_binding(SceneBinding {
                id: id(),
                axes: vec![BindingAxis {
                    id: Default::default(),
                    samples: Default::default(),
                    parameter_id: params[i].clone(),
                    keys: vec![-1., 1.],
                }],
                track: SceneTrack::Part {
                    target_id: targets[i].clone().into(),
                    keyforms: vec![
                        PartKeyform {
                            samples: Default::default(),
                            keys: vec![-1.],
                            draw_order: 0.,
                        },
                        PartKeyform {
                            samples: Default::default(),
                            keys: vec![1.],
                            draw_order: 1.,
                        },
                    ],
                },
            })?;
        }
        Ok(())
    })?;
    let saved = crate::support::save_fixture(&mut sdk, &out.path().join("model"))?;
    let mut doc = Document::open(&saved.path)?;
    let index = doc.object_index();
    assert_eq!(index.bindings.len(), 2);
    for (i, p) in params.iter().enumerate() {
        let summary = index.parameter(p);
        assert_eq!(summary.direct_count(&index), 1);
        assert_eq!(
            index.binding(&summary.regular[0]).unwrap().target.id,
            targets[i]
        );
        assert_eq!(index.binding(&summary.regular[0]).unwrap().axes.len(), 1);
    }
    doc.focus_parameter(&params[0])?;
    assert!(doc.context().active_binding.is_none());
    Ok(())
}
#[test]
fn inherited_influences_are_paths_not_direct_mesh_bindings() -> anyhow::Result<()> {
    let out = tempfile::tempdir()?;
    let (mut source, _assets) = support::sample_document_with_two_layers()?;
    let saved = source.save(&out.path().join("model"))?;
    let mut sdk = crate::support::open_fixture(&saved.path)?;
    let parent = id();
    let child = id();
    let p = id();
    let binding = id();
    let mesh = sdk.snapshot().document().mesh_order()[0].clone();
    crate::support::publish_fixture(&mut sdk, "deformer chain", |edit| {
        edit.create_parameter(Parameter {
            id: p.clone(),
            ..Default::default()
        })?;
        for (r, ancestor) in [(&parent, None), (&child, Some(parent.clone().into()))] {
            crate::support::insert_transform(
                edit,
                Transform {
                    id: r.clone(),
                    parent_id: ancestor,
                    data: TransformData::Rotation(RotationTransform::default()),
                    ..Default::default()
                },
            )?;
        }
        crate::support::reparent_local(edit, &mesh, &child)?;
        edit.create_scene_binding(SceneBinding {
            id: binding.clone(),
            axes: vec![BindingAxis {
                id: Default::default(),
                samples: Default::default(),
                parameter_id: p.clone(),
                keys: vec![-1., 1.],
            }],
            track: SceneTrack::Rotation {
                target_id: parent.clone().into(),
                keyforms: vec![
                    zipzi_core::RotationKeyform {
                        samples: Default::default(),
                        keys: vec![-1.],
                        rotation: Default::default(),
                        appearance: Default::default(),
                    },
                    zipzi_core::RotationKeyform {
                        samples: Default::default(),
                        keys: vec![1.],
                        rotation: Default::default(),
                        appearance: Default::default(),
                    },
                ],
            },
        })
    })?;
    crate::support::save_fixture(&mut sdk, &saved.path)?;
    let mut doc = Document::open(&saved.path)?;
    let view = doc.view();
    let index = view.object_index();
    let summary = index.parameter(&p);
    let deformer = index.get(&ObjectRef::new(K::Deformer, &parent)).unwrap();
    // Inspector fields retain the actual empty name, while row labels can fall back to IDs.
    assert_eq!(
        view.object_details_json(&deformer.reference).unwrap()["name"].as_str(),
        Some("")
    );
    assert_eq!(summary.direct_count(&index), 1);
    assert_eq!(summary.indirect_count(), 2);
    assert_eq!(
        index.binding(&summary.regular[0]).unwrap().target,
        ObjectRef::new(K::Deformer, &parent)
    );
    let path = summary
        .indirect
        .iter()
        .find(|p| p.target.id == mesh)
        .unwrap();
    assert_eq!(
        path.path,
        vec![
            ObjectRef::new(K::Parameter, &p),
            ObjectRef::new(K::SceneBinding, &binding),
            ObjectRef::new(K::Deformer, &parent),
            ObjectRef::new(K::Deformer, &child),
            ObjectRef::new(K::Mesh, &mesh)
        ]
    );
    assert!(
        index
            .outgoing(&ObjectRef::new(K::Mesh, &mesh))
            .any(|e| e.kind == R::DeformParent && e.target.id == child)
    );
    assert!(
        doc.part_tree()
            .iter()
            .any(|n| n.kind == zipzi_editor_core::TreeNodeKind::Group)
    );
    doc.select_object(ObjectRef::new(K::Deformer, &parent))?;
    doc.set_preview_parameter(&p, 0.)?;
    doc.edit_selected_parameter_keyforms(
        &p,
        zipzi_editor_core::ParameterKeyformAction::AddCurrent,
    )?;
    let updated = doc.object_index();
    assert!(std::ptr::eq(
        summary.indirect.as_slice(),
        updated.parameter(&p).indirect.as_slice()
    ));

    doc.select_object(ObjectRef::new(K::Deformer, &child))?;
    doc.edit_selected_parameter_keyforms(
        &p,
        zipzi_editor_core::ParameterKeyformAction::AddCurrent,
    )?;
    let extended = doc.object_index();
    assert_eq!(extended.parameter(&p).direct_count(&extended), 2);
    let rebuilt = zipzi_editor_core::ObjectIndex::build(&doc.skeletal_document());
    assert_eq!(
        extended.parameter(&p).indirect,
        rebuilt.parameter(&p).indirect
    );
    Ok(())
}
#[test]
fn context_navigation_is_per_document_and_does_not_reevaluate_scene() -> anyhow::Result<()> {
    let (doc, _) = support::sample_document_with_binding(true)?;
    let binding = doc.object_index().bindings[0].reference.clone();
    let p = doc.parameters()[0].id.clone();
    let mut editor = crate::support::editor_from_document(doc);
    let original = editor.active_id().unwrap();
    editor.preview()?;
    let count = editor.evaluation_count();
    let revision = editor.tree_revision();
    editor.execute(EditorCommand::FocusParameter(p.clone()))?;
    editor.execute(EditorCommand::OpenBinding(binding.clone()))?;
    // Opening a binding now focuses its target; parameter inspection can then
    // be restored independently and must survive switching documents.
    assert!(
        editor
            .document()
            .unwrap()
            .context()
            .parameter_focus
            .is_none()
    );
    editor.execute(EditorCommand::FocusParameter(p.clone()))?;
    editor.preview()?;
    assert_eq!(editor.evaluation_count(), count);
    assert_eq!(editor.tree_revision(), revision);
    let other = editor.new_document()?;
    assert!(
        editor
            .document()
            .unwrap()
            .context()
            .active_binding
            .is_none()
    );
    editor.activate(original)?;
    assert_eq!(
        editor.document().unwrap().context().active_binding,
        Some(binding)
    );
    assert_eq!(
        editor.document().unwrap().context().parameter_focus,
        Some(ObjectRef::new(K::Parameter, p))
    );
    editor.activate(other)?;
    Ok(())
}
#[test]
fn scalar_property_edits_invalidate_projection_and_use_sdk_history() -> anyhow::Result<()> {
    let (mut doc, _) = support::sample_document_with_nonuniform_parameter_keys()?;
    let index = doc.object_index();
    let b = index.bindings[0].clone();
    doc.open_binding(b.reference.clone())?;
    let before = doc.history_lengths();
    doc.set_object_property(&b.target, "name", serde_json::json!("New Part"))?;
    assert_eq!(doc.object_index().name(&b.target), "New Part");
    assert!(!Arc::ptr_eq(&index, &doc.object_index()));
    assert_eq!(doc.history_lengths().0, before.0 + 1);
    doc.undo()?;
    assert_eq!(doc.context().active_binding, Some(b.reference));
    assert_eq!(doc.history_lengths().0, before.0);
    assert!(
        doc.set_object_property(&b.target, "draw_order", serde_json::json!(50000))
            .is_err()
    );
    assert_eq!(doc.history_lengths().0, before.0);
    Ok(())
}

#[test]
fn cancelled_candidates_never_reuse_stale_projection_content() -> anyhow::Result<()> {
    let (mut doc, _) = support::sample_document()?;
    let mesh = doc.context().selection.clone().unwrap();
    doc.preview_name("First candidate")?;
    let first_view = doc.view();
    let first = first_view.object_index();
    assert_eq!(first.name(&mesh), "First candidate");
    doc.cancel_edit();
    doc.preview_name("Second candidate")?;
    let second = doc.object_index();
    assert_eq!(second.name(&mesh), "Second candidate");
    assert!(!Arc::ptr_eq(&first, &second));
    doc.cancel_edit();
    assert_eq!(doc.object_index().name(&mesh), "Diamond");
    assert_eq!(first_view.layers()[0].name, "First candidate");
    assert_eq!(first_view.object_index().name(&mesh), "First candidate");
    let mesh_node = |view: &zipzi_editor_core::DocumentView| {
        fn name(nodes: &[zipzi_editor_core::TreeNode], id: &str) -> Option<String> {
            nodes.iter().find_map(|node| {
                if node.id == id {
                    Some(node.name.clone())
                } else {
                    name(&node.children, id)
                }
            })
        }
        name(
            &view.structure_tree(zipzi_editor_core::HierarchyKind::Part),
            &mesh.id,
        )
        .unwrap()
    };
    assert_eq!(mesh_node(&first_view), "First candidate");
    assert_eq!(mesh_node(&doc.view()), "Diamond");
    Ok(())
}

#[test]
fn special_content_keeps_typed_forward_reverse_and_unresolved_references() -> anyhow::Result<()> {
    use zipzi_core::{
        BlendShapeBinding, BlendShapeConstraint, BlendShapeKeyTable, BlendShapeTargetKind,
        DeltaKeyforms, DeltaMeshKeyform, Glue, GlueBinding, GlueKeyform, GlueVertexPair, Offscreen,
        OffscreenKeyform, ParameterKind,
    };
    let out = tempfile::tempdir()?;
    let (mut source, _assets) = support::sample_document_with_two_layers()?;
    let saved = source.save(&out.path().join("model"))?;
    let mut sdk = crate::support::open_fixture(&saved.path)?;
    let meshes = sdk.snapshot().document().mesh_order().to_vec();
    let parameters = [id(), id(), id()];
    let parts = [id(), id()];
    let glue = id();
    let offscreen = id();
    let table = id();
    let unused_table = id();
    let constraint = id();
    let blend = id();
    let motion = id();
    let expression = id();
    let physics = id();
    let pose = id();
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/animation_cpu");
    let motion_text = std::fs::read_to_string(fixture.join("minimal.motion3.json"))?;
    let physics_text = std::fs::read_to_string(fixture.join("thirty.physics3.json"))?;
    crate::support::publish_fixture(&mut sdk, "special content", |edit| {
        for (i, r) in parameters.iter().enumerate() {
            edit.create_parameter(Parameter {
                id: r.clone(),
                runtime_id: format!("Param{}", ["X", "Y", "Blend"][i]),
                kind: if i == 2 {
                    ParameterKind::BlendShape
                } else {
                    ParameterKind::Normal
                },
                ..Default::default()
            })?;
        }
        for (i, r) in parts.iter().enumerate() {
            crate::support::insert_fixture_part(
                edit,
                Part {
                    id: r.clone(),
                    runtime_id: format!("Part{i}"),
                    ..Default::default()
                },
            )?;
        }
        crate::support::organize_mesh(edit, &meshes[0], &parts[0])?;
        crate::support::insert_glue(
            edit,
            Glue {
                id: glue.clone(),
                runtime_id: glue.clone(),
                name: "Seam".into(),
                mesh_a_id: (meshes[0].clone()).into(),
                mesh_b_id: (meshes[1].clone()).into(),
                intensity: 0.,
                pairs: vec![GlueVertexPair {
                    vertex_a: Some(0),
                    vertex_b: Some(0),
                    weight_a: 1.,
                    weight_b: 1.,
                    ..Default::default()
                }],
                binding: Some(GlueBinding {
                    axes: vec![BindingAxis {
                        id: Default::default(),
                        samples: Default::default(),
                        parameter_id: parameters[0].clone(),
                        keys: vec![-1., 1.],
                    }],
                    keyforms: vec![
                        GlueKeyform {
                            samples: Default::default(),
                            intensity: 0.,
                        },
                        GlueKeyform {
                            samples: Default::default(),
                            intensity: 1.,
                        },
                    ],
                }),
            },
        )?;
        crate::support::insert_offscreen(
            edit,
            Offscreen {
                enabled: true,
                id: offscreen.clone(),
                runtime_id: offscreen.clone(),
                name: "Composition".into(),
                part_id: parts[0].clone(),
                blend_mode: 0,
                flags: 0,
                masks: vec![meshes[1].clone()],
                part_keyform_indices: vec![],
                keyforms: vec![OffscreenKeyform {
                    opacity: 1.,
                    ..Default::default()
                }],
            },
        )?;
        for r in [&table, &unused_table] {
            crate::support::insert_blend_table(
                edit,
                BlendShapeKeyTable {
                    samples: Default::default(),
                    base_sample_id: Default::default(),
                    id: r.clone(),
                    parameter_id: parameters[2].clone(),
                    keys: vec![-1., 1.],
                    base_key_idx: 0,
                },
            )?;
        }
        edit.edit_blend_shape(
            zipzi_sdk::BlendAuthoringEdit::CreateConstraint {
                constraint: BlendShapeConstraint {
                    samples: Default::default(),
                    id: constraint.clone(),
                    parameter_id: parameters[1].clone(),
                    keys: vec![-1., 1.],
                    weights: vec![1., 1.],
                },
            },
            Default::default(),
            &Default::default(),
        )?;
        crate::support::insert_blend_binding(
            edit,
            BlendShapeBinding {
                constraint_mix: Default::default(),
                id: blend.clone(),
                target_id: meshes[0].clone(),
                target_kind: BlendShapeTargetKind::Mesh,
                key_table_id: table.clone(),
                constraint_ids: vec![constraint.clone()],
                keyforms: DeltaKeyforms::Mesh(vec![
                    DeltaMeshKeyform {
                        positions: vec![zipzi_core::Vec2::default(); 4],
                        ..Default::default()
                    };
                    2
                ]),
            },
        )?;
        {
            let imported = zipzi_project::import_motion3(
                &edit.read_document()?,
                &motion,
                "Idle",
                &motion_text,
            )
            .map_err(|error| zipzi_sdk::Status::error(error.code.clone(), error.to_string()))?;
            edit.create_motion(imported.candidate.motion(&motion).unwrap().clone())
        }?;
        {
            let imported = zipzi_project::import_expression3(&edit.read_document()?, &expression,"Smile",r#"{"Type":"Live2D Expression","Parameters":[{"Id":"ParamX","Value":0.4,"Blend":"Add"},{"Id":"UnknownParameter","Value":1,"Blend":"Multiply"}]}"#).map_err(|error| zipzi_sdk::Status::error(error.code.clone(), error.to_string()))?;
            edit.create_expression(imported.candidate.expression(&expression).unwrap().clone())
        }?;
        {
            let imported =
                zipzi_project::import_physics3(&edit.read_document()?, &physics, &physics_text)
                    .map_err(|error| {
                        zipzi_sdk::Status::error(error.code.clone(), error.to_string())
                    })?;
            edit.replace_physics(imported.candidate.physics().as_deref().cloned())
        }?;
        {
            let imported = zipzi_project::import_pose3(&edit.read_document()?, &pose,r#"{"Type":"Live2D Pose","Groups":[[{"Id":"Part0","Link":["Part1"]},{"Id":"Part1"}]]}"#).map_err(|error| zipzi_sdk::Status::error(error.code.clone(), error.to_string()))?;
            edit.replace_pose(imported.candidate.pose().as_deref().cloned())
        }?;
        use zipzi_core::document::{AttachmentEdit, PackageAttachment};
        let id = uuid::Uuid::new_v4().to_string();
        let path = "notes.txt".to_owned();
        edit.edit_attachment(AttachmentEdit::Create {
            id: id.clone(),
            path: path.clone(),
        })?;
        let expected = PackageAttachment {
            id,
            path,
            bytes: None,
        };
        edit.edit_attachment(AttachmentEdit::Replace {
            expected: expected.clone(),
            attachment: PackageAttachment {
                bytes: Some(std::sync::Arc::new(b"Unused attachment".to_vec())),
                ..expected
            },
        })?;
        Ok(())
    })?;
    crate::support::save_fixture(&mut sdk, &saved.path)?;
    let mut doc = Document::open(&saved.path)?;
    let marks = doc.parameter_visuals_for_targets(&[ObjectRef::new(K::Mesh, &meshes[0])]);
    for axis in &parameters[1..] {
        assert!(marks[axis].directly_related && marks[axis].matches_filter());
        assert_eq!(marks[axis].keys.iter().filter(|k| k.selected).count(), 2);
    }
    assert_eq!(
        marks[&parameters[0]].indirect_source,
        Some(ObjectRef::new(K::Glue, &glue))
    );
    let unused =
        doc.parameter_visuals_for_targets(&[ObjectRef::new(K::BlendKeyTable, &unused_table)]);
    assert!(!unused[&parameters[2]].matches_filter());
    let view = doc.view();
    let index = view.object_index();
    let contains_edge = |source: ObjectRef, kind: R, target: ObjectRef| {
        index
            .outgoing(&source)
            .any(|e| e.kind == kind && e.target == target)
            && index
                .incoming(&target)
                .any(|e| e.kind == kind && e.source == source)
    };
    assert!(contains_edge(
        ObjectRef::new(K::Glue, &glue),
        R::GlueA,
        ObjectRef::new(K::Mesh, &meshes[0])
    ));
    assert!(contains_edge(
        ObjectRef::new(K::Glue, &glue),
        R::GlueB,
        ObjectRef::new(K::Mesh, &meshes[1])
    ));
    assert_eq!(index.parameter(&parameters[0]).indirect_count(), 2);
    assert!(contains_edge(
        ObjectRef::new(K::BlendBinding, &blend),
        R::KeyTable,
        ObjectRef::new(K::BlendKeyTable, &table)
    ));
    assert!(contains_edge(
        ObjectRef::new(K::BlendBinding, &blend),
        R::Constraint,
        ObjectRef::new(K::BlendConstraint, &constraint)
    ));
    assert!(
        index
            .incoming(&ObjectRef::new(K::BlendKeyTable, &unused_table))
            .all(|e| e.kind != R::KeyTable)
    );
    assert!(index.objects.iter().any(|i| {
        i.reference.kind == K::MotionTrack
            && index
                .outgoing(&i.reference)
                .any(|e| e.kind == R::MotionWrites && e.target.id == parameters[0])
    }));
    assert!(contains_edge(
        ObjectRef::new(K::Expression, &expression),
        R::ExpressionWrites,
        ObjectRef::new(K::Parameter, &parameters[0])
    ));
    assert!(
        index
            .relations()
            .any(|e| e.kind == R::PhysicsInput && e.target.id == parameters[0])
    );
    assert!(
        index
            .relations()
            .any(|e| e.kind == R::PhysicsOutput && e.target.id == parameters[1])
    );
    assert!(
        index
            .relations()
            .any(|e| e.kind == R::PoseLink && e.target.id == parts[1])
    );
    let unknown = index
        .objects
        .iter()
        .find(|i| i.reference.kind == K::Unresolved && i.name == "UnknownParameter")
        .unwrap();
    assert!(unknown.diagnostic.is_some());
    for info in &index.objects {
        if zipzi_editor_core::editable_property(info.reference.kind, "name") {
            assert!(
                view.object_details_json(&info.reference).unwrap()["name"].is_string(),
                "{:?}",
                info.reference
            );
        }
    }
    assert!(
        view.object_details_json(&ObjectRef::new(K::Mesh, id()))
            .is_none()
    );
    assert_eq!(
        view.object_details_json(&unknown.reference).unwrap()["runtime_id"],
        "UnknownParameter"
    );
    doc.navigate(unknown.reference.clone())?;
    assert_eq!(doc.context().inspected.as_ref(), Some(&unknown.reference));
    let attachment = index
        .objects
        .iter()
        .find(|o| o.reference.kind == K::Attachment && o.name == "notes.txt")
        .unwrap()
        .reference
        .clone();
    assert!(index.get(&attachment).is_some());
    assert_eq!(index.incoming(&attachment).count(), 0);
    assert!(
        doc.part_tree()
            .iter()
            .any(|p| p.id == parts[0] && p.offscreen)
    );
    assert!(
        index
            .get(&ObjectRef::new(K::Offscreen, &offscreen))
            .is_some()
    );
    Ok(())
}

#[test]
fn repeated_keyform_preview_and_unchanged_scalar_edits_are_noops() -> anyhow::Result<()> {
    let (doc, _) = support::sample_document_with_binding(true)?;
    let binding = doc.object_index().bindings[0].reference.clone();
    let mut editor = crate::support::editor_from_document(doc);
    editor.execute(EditorCommand::OpenBinding(binding.clone()))?;
    editor.execute(EditorCommand::PreviewKeyform {
        binding: binding.clone(),
        point: 1,
    })?;
    editor.preview()?;
    let evaluations = editor.evaluation_count();
    editor.execute(EditorCommand::PreviewKeyform { binding, point: 1 })?;
    editor.preview()?;
    assert_eq!(editor.evaluation_count(), evaluations);
    let mut blank = Document::new_blank()?;
    let index = blank.object_index();
    let object = index.objects[0].reference.clone();
    blank.set_object_property(
        &object,
        "export_settings.padding_pixels",
        serde_json::json!(blank.export_settings().padding_pixels),
    )?;
    assert!(!blank.modified());
    assert_eq!(blank.history_lengths(), (0, 0));
    assert!(Arc::ptr_eq(&index, &blank.object_index()));
    Ok(())
}
