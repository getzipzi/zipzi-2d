//! Receipts drive the same projection updates for commands and history.
use super::*;
use zipzi_core::document::MotionRegistration;
use zipzi_core::state::{DocumentState, RecordChange, RecordDomain, RootDomain, WriteSet};

impl Document {
    pub(in crate::document) fn invalidate_expression_projection(&mut self) {
        self.invalidate_projection(false);
        self.animation_catalog.get_mut().unwrap().take();
    }

    pub(in crate::document) fn refresh_expression_index(
        &self,
        before: impl Into<super::view::IndexInput>,
        after: &zipzi_sdk::SourcedSnapshot,
        owner: &str,
    ) {
        self.update_object_index(before, after, |index, model| {
            crate::ObjectIndex::update_shared(index, |index| index.refresh_expression(model, owner))
        });
    }

    pub(in crate::document) fn writes_only_editor_state(writes: &WriteSet) -> bool {
        writes.root_changed(RootDomain::EditorState)
            && !writes.animation_inputs_changed()
            && writes.records().is_empty()
            && !writes.setup_changed()
            && !ALL_RECORD_DOMAINS.iter().any(|d| writes.order_changed(*d))
            && !ALL_CONTENT_ROOTS.iter().any(|d| writes.root_changed(*d))
    }

    /// Published writes are the shared input for native edits, history and
    /// remote clients. They describe persistent records, not obsolete field logs.
    pub(in crate::document) fn consume_authoring_receipt(
        &mut self,
        receipt: &Publication,
        before: Option<&DocumentState>,
    ) {
        if receipt.kind == zipzi_sdk::PublicationKind::Unchanged {
            return;
        }
        if receipt.kind == zipzi_sdk::PublicationKind::Replace {
            self.animation_catalog.get_mut().unwrap().take();
            self.after_history(true);
            return;
        }
        let writes = &receipt.writes;
        if Self::writes_only_editor_state(writes) {
            self.invalidate_editor_state_projection();
            self.session.acknowledge_receipts();
            return;
        }
        let after = self.session.document();
        let rig_topology_changed =
            before.is_none_or(|old| old.canvas_topology_id() != after.canvas_topology_id());
        let scene = writes.records().iter().any(|r| match r.domain {
            RecordDomain::Mesh | RecordDomain::Slot | RecordDomain::Bone => rig_topology_changed,
            domain => scene_record(domain),
        }) || writes.order_changed(RecordDomain::Bone)
            || ALL_RECORD_DOMAINS
                .iter()
                .any(|d| scene_record(*d) && writes.order_changed(*d))
            || writes.root_changed(RootDomain::SkinSettings)
            || writes.root_changed(RootDomain::DrawOrderGroups)
            || writes.root_changed(RootDomain::HierarchyOrder);
        if scene {
            // The topology builder compares captured immutable records and
            // reuses unchanged geometry, including label-only replacements.
            let meshes = writes
                .records()
                .iter()
                .filter(|r| r.domain == RecordDomain::Mesh)
                .map(|r| r.id.clone())
                .collect();
            self.invalidate_canvas_topology(Some(meshes));
        }
        if writes
            .records()
            .iter()
            .any(|r| matches!(r.domain, RecordDomain::Expression | RecordDomain::Motion))
            || writes.order_changed(RecordDomain::Expression)
            || writes.order_changed(RecordDomain::Motion)
            || writes.root_changed(RootDomain::MotionGroups)
            || writes.root_changed(RootDomain::MotionRoots)
        {
            self.animation_catalog.get_mut().unwrap().take();
        }
        let animation_revision = self.animation_input_revision;
        self.after_history(false);
        if !writes.animation_inputs_changed() {
            self.animation_input_revision = animation_revision;
        }
    }
}

pub(in crate::document) fn keeps_hierarchy_trees(
    writes: &WriteSet,
    before: &DocumentState,
    after: &DocumentState,
) -> bool {
    !writes.setup_changed()
        && !ALL_CONTENT_ROOTS.iter().any(|r| writes.root_changed(*r))
        && writes.records().iter().all(|record| match record.domain {
            RecordDomain::Mesh => before
                .mesh(&record.id)
                .zip(after.mesh(&record.id))
                .is_some_and(|(old, new)| old.name == new.name && old.masks == new.masks),
            RecordDomain::Slot => before
                .slot(&record.id)
                .zip(after.slot(&record.id))
                .is_some_and(|(old, new)| old.setup_placeholder_id == new.setup_placeholder_id),
            RecordDomain::Binding => true,
            _ => false,
        })
}

/// Refresh only the rows whose published records changed. Unsupported writes
/// require a rebuild of the index.
pub(in crate::document) fn refresh_index(
    index: &mut crate::ObjectIndex,
    writes: &WriteSet,
    before: &DocumentState,
    after: &DocumentState,
) -> bool {
    if ALL_RECORD_DOMAINS
        .iter()
        .any(|domain| writes.order_changed(*domain))
        || writes.root_changed(RootDomain::EditorState)
    {
        return false;
    }

    for root in ALL_CONTENT_ROOTS
        .iter()
        .copied()
        .filter(|root| writes.root_changed(*root))
    {
        if !refresh_root(index, root, before, after) {
            return false;
        }
    }
    writes.records().iter().all(|record| {
        if record.change != RecordChange::Replaced {
            return false;
        }
        let id = &record.id;
        match record.domain {
            RecordDomain::Bone => before
                .bone_record(id)
                .zip(after.bone_record(id))
                .is_some_and(|(old, new)| {
                    old.part_id == new.part_id
                        && old.bone.parent_id == new.bone.parent_id
                        && old.skin_required == new.skin_required
                        && (old.bone.name == new.bone.name
                            || index
                                .set_name(&ObjectRef::new(ObjectKind::Bone, id), &new.bone.name))
                }),
            RecordDomain::Slot => before
                .slot(id)
                .zip(after.slot(id))
                .is_some_and(|(old, new)| {
                    if old.bone_id != new.bone_id
                        || old.setup_placeholder_id != new.setup_placeholder_id
                        || old.legacy_attachment_ties != new.legacy_attachment_ties
                        || old.placeholders != new.placeholders
                        || old.members != new.members
                    {
                        return false;
                    }
                    if old.draw_order != new.draw_order {
                        index.refresh_draw_groups(after);
                    }
                    old.name == new.name
                        || index.set_name(&ObjectRef::new(ObjectKind::Slot, id), &new.name)
                }),
            RecordDomain::Asset => {
                before
                    .asset(id)
                    .zip(after.asset(id))
                    .is_some_and(|(old, new)| {
                        old.content == new.content
                            && (old.name == new.name
                                || index
                                    .set_name(&ObjectRef::new(ObjectKind::Texture, id), &new.name))
                    })
            }
            RecordDomain::Expression => before
                .expression(id)
                .zip(after.expression(id))
                .is_some_and(|(old, new)| {
                    old.entries.len() == new.entries.len()
                        && old
                            .entries
                            .iter()
                            .zip(&new.entries)
                            .all(|(a, b)| a.id == b.id && a.target == b.target)
                        && index.refresh_expression(after, id)
                }),
            RecordDomain::Motion => before
                .motion(id)
                .is_some_and(|old| index.refresh_motion_clip(after, old)),
            RecordDomain::Parameter => {
                before
                    .parameter(id)
                    .zip(after.parameter(id))
                    .is_some_and(|(old, new)| {
                        old.runtime_id == new.runtime_id
                            && old.kind == new.kind
                            && (old.name == new.name
                                || index.set_name(
                                    &ObjectRef::new(ObjectKind::Parameter, id),
                                    &new.name,
                                ))
                    })
            }
            RecordDomain::Part => before
                .part(id)
                .zip(after.part(id))
                .is_some_and(|(old, new)| {
                    if old.parent_id != new.parent_id {
                        return false;
                    }
                    if old.draw_order != new.draw_order {
                        index.refresh_draw_groups(after);
                    }
                    if !index.set_presentation(
                        &ObjectRef::new(ObjectKind::Part, id),
                        &new.name,
                        Some(new.enabled),
                    ) {
                        return false;
                    }
                    let group = ObjectRef::new(ObjectKind::DrawOrderGroup, id);
                    old.name == new.name
                        || index.get(&group).is_none()
                        || index.set_name(&group, &new.name)
                }),
            RecordDomain::Mesh => before
                .mesh(id)
                .zip(after.mesh(id))
                .is_some_and(|(old, new)| index.refresh_mesh_fields(after, old, new)),
            RecordDomain::Binding => {
                before
                    .binding(id)
                    .zip(after.binding(id))
                    .is_some_and(|(old, new)| {
                        let preserve = old.mesh_id == new.mesh_id
                            && old.axes == new.axes
                            && old.keyforms.len() == new.keyforms.len()
                            && old
                                .keyforms
                                .iter()
                                .zip(&new.keyforms)
                                .all(|(a, b)| a.keys == b.keys && a.samples == b.samples);
                        if preserve
                            && old
                                .keyforms
                                .iter()
                                .zip(&new.keyforms)
                                .any(|(a, b)| a.draw_order != b.draw_order)
                        {
                            index.refresh_draw_groups(after);
                        }
                        preserve
                    })
            }
            RecordDomain::Transform => {
                before
                    .transform(id)
                    .zip(after.transform(id))
                    .is_some_and(|(old, new)| {
                        old.part_id == new.part_id
                            && old.parent_id == new.parent_id
                            && index.set_presentation(
                                &ObjectRef::new(ObjectKind::Deformer, id),
                                &new.name,
                                Some(new.enabled),
                            )
                    })
            }
            RecordDomain::Offscreen => {
                before
                    .offscreen(id)
                    .zip(after.offscreen(id))
                    .is_some_and(|(old, new)| {
                        old.part_id == new.part_id
                            && old.masks == new.masks
                            && index.set_presentation(
                                &ObjectRef::new(ObjectKind::Offscreen, id),
                                &new.name,
                                Some(new.enabled),
                            )
                    })
            }
            RecordDomain::Glue => before
                .glue(id)
                .zip(after.glue(id))
                .is_some_and(|(old, new)| {
                    old.mesh_a_id == new.mesh_a_id
                        && old.mesh_b_id == new.mesh_b_id
                        && old.binding.as_ref().map(|binding| &binding.axes)
                            == new.binding.as_ref().map(|binding| &binding.axes)
                        && old.pairs.len() == new.pairs.len()
                        && old.pairs.iter().zip(&new.pairs).all(|(a, b)| {
                            a.id == b.id && a.vertex_a == b.vertex_a && a.vertex_b == b.vertex_b
                        })
                        && (old.name == new.name
                            || index.set_name(&ObjectRef::new(ObjectKind::Glue, id), &new.name))
                }),
            _ => false,
        }
    })
}

fn refresh_root(
    index: &mut crate::ObjectIndex,
    root: RootDomain,
    before: &DocumentState,
    after: &DocumentState,
) -> bool {
    match root {
        RootDomain::DisplayInfo => {
            let old = before.display_info();
            let new = after.display_info();
            let old_groups = old.parameter_groups.as_deref().unwrap_or_default();
            let new_groups = new.parameter_groups.as_deref().unwrap_or_default();
            if old.parameters != new.parameters
                || old_groups.len() != new_groups.len()
                || !old_groups.iter().zip(new_groups).all(|(a, b)| {
                    a.id == b.id
                        && a.parent_id == b.parent_id
                        && (a.name == b.name
                            || index.set_name(
                                &ObjectRef::new(ObjectKind::ParameterGroup, &b.id),
                                &b.name,
                            ))
                })
            {
                return false;
            }
            if old.combined_parameters != new.combined_parameters {
                index.refresh_combined_parameter_rows(after, &after.reference_projection());
            }
            true
        }
        RootDomain::MotionGroups => {
            let old = before.motion_groups();
            let new = after.motion_groups();
            old.len() == new.len()
                && old.iter().zip(new).all(|(a, b)| {
                    a.id == b.id
                        && same_motion_registrations(&a.entries, &b.entries)
                        && (a.name == b.name
                            || index
                                .set_name(&ObjectRef::new(ObjectKind::MotionGroup, &b.id), &b.name))
                })
        }
        RootDomain::MotionRoots => {
            same_motion_registrations(before.motion_roots(), after.motion_roots())
        }
        RootDomain::Pose => before
            .pose()
            .as_deref()
            .zip(after.pose().as_deref())
            .is_some_and(|(old, new)| {
                old.id == new.id
                    && old.groups.len() == new.groups.len()
                    && old.groups.iter().zip(&new.groups).all(|(a, b)| {
                        a.id == b.id
                            && a.entries == b.entries
                            && (a.name == b.name
                                || index.set_name(
                                    &ObjectRef::new(ObjectKind::PoseGroup, &b.id),
                                    &b.name,
                                ))
                    })
            }),
        RootDomain::Physics => before
            .physics()
            .as_deref()
            .is_some_and(|old| index.refresh_physics_asset(after, old)),
        RootDomain::Model3Settings => {
            let old = before.model3_settings();
            let new = after.model3_settings();
            let old_groups = old.groups.as_deref().unwrap_or_default();
            let new_groups = new.groups.as_deref().unwrap_or_default();
            let old_areas = old.hit_areas.as_deref().unwrap_or_default();
            let new_areas = new.hit_areas.as_deref().unwrap_or_default();
            old.runtime_attachment_refs()
                .eq(new.runtime_attachment_refs())
                && old_groups.len() == new_groups.len()
                && old_areas.len() == new_areas.len()
                && old_groups.iter().zip(new_groups).all(|(a, b)| {
                    a.id == b.id
                        && a.parameters == b.parameters
                        && (a.name == b.name
                            || index.set_name(
                                &ObjectRef::new(ObjectKind::ModelParameterGroup, &b.id),
                                &b.name,
                            ))
                })
                && old_areas.iter().zip(new_areas).all(|(a, b)| {
                    a.id == b.id
                        && a.mesh == b.mesh
                        && (a.name == b.name
                            || index.set_name(
                                &ObjectRef::new(ObjectKind::ModelHitArea, &b.id),
                                &b.name,
                            ))
                })
        }
        _ => false,
    }
}

fn same_motion_registrations(before: &[MotionRegistration], after: &[MotionRegistration]) -> bool {
    before.len() == after.len()
        && before.iter().zip(after).all(|(old, new)| {
            old.id == new.id && old.clip_id == new.clip_id && old.sound == new.sound
        })
}

const ALL_RECORD_DOMAINS: &[RecordDomain] = &[
    RecordDomain::Asset,
    RecordDomain::Parameter,
    RecordDomain::Part,
    RecordDomain::Transform,
    RecordDomain::Mesh,
    RecordDomain::Binding,
    RecordDomain::SceneBinding,
    RecordDomain::BlendKeyTable,
    RecordDomain::BlendConstraint,
    RecordDomain::BlendBinding,
    RecordDomain::Glue,
    RecordDomain::Offscreen,
    RecordDomain::Expression,
    RecordDomain::Motion,
    RecordDomain::Bone,
    RecordDomain::Slot,
    RecordDomain::Skin,
    RecordDomain::SkeletalConstraint,
    RecordDomain::DrawingGroup,
];
const ALL_CONTENT_ROOTS: &[RootDomain] = &[
    RootDomain::SkinSettings,
    RootDomain::DrawOrderGroups,
    RootDomain::DisplayInfo,
    RootDomain::HierarchyOrder,
    RootDomain::MotionGroups,
    RootDomain::MotionRoots,
    RootDomain::Pose,
    RootDomain::Physics,
    RootDomain::MissingAttachments,
    RootDomain::Model3Settings,
    RootDomain::PackageAttachments,
];
fn scene_record(domain: RecordDomain) -> bool {
    matches!(
        domain,
        RecordDomain::Mesh
            | RecordDomain::Part
            | RecordDomain::Transform
            | RecordDomain::Binding
            | RecordDomain::SceneBinding
            | RecordDomain::BlendBinding
            | RecordDomain::BlendKeyTable
            | RecordDomain::BlendConstraint
            | RecordDomain::Glue
            | RecordDomain::Offscreen
            | RecordDomain::Slot
            | RecordDomain::Skin
            | RecordDomain::SkeletalConstraint
            | RecordDomain::DrawingGroup
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_contract::document::DocumentAuthoringEdit;
    use zipzi_contract::document::DocumentValue;
    use zipzi_contract::document::SceneEdit;
    use zipzi_contract::document::SceneFieldValue;
    use zipzi_core::Vec2;

    #[test]
    fn manual_mesh_constraint_only_receipt_invalidates_canvas_topology_through_history()
    -> anyhow::Result<()> {
        let mut document = Document::new_blank()?;
        let id = Uuid::new_v4().to_string();
        let other = Uuid::new_v4().to_string();
        document.session.edit("Mesh", None, |edit| {
            crate::test_sdk::insert_fixture_mesh(
                edit,
                zipzi_core::Mesh {
                    id: id.clone(),
                    vertex_ids: vec![0, 1, 2, 3],
                    base_positions: vec![
                        Vec2::new(0., 0.),
                        Vec2::new(1., 0.),
                        Vec2::new(1., 1.),
                        Vec2::new(0., 1.),
                    ],
                    uvs: vec![
                        Vec2::new(0., 0.),
                        Vec2::new(1., 0.),
                        Vec2::new(1., 1.),
                        Vec2::new(0., 1.),
                    ],
                    triangles: vec![[0, 1, 2], [0, 2, 3]],
                    meshing: Some(zipzi_core::MeshMeshing {
                        boundary: vec![0, 1, 2, 3],
                        constraints: vec![],
                    }),
                    ..Default::default()
                },
            )?;
            crate::test_sdk::insert_fixture_mesh(
                edit,
                zipzi_core::Mesh {
                    id: other.clone(),
                    vertex_ids: vec![10, 11, 12],
                    base_positions: vec![Vec2::new(2., 0.), Vec2::new(3., 0.), Vec2::new(2., 1.)],
                    uvs: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
                    triangles: vec![[10, 11, 12]],
                    ..Default::default()
                },
            )
        })?;
        document.after_history(true);
        let before = document.canvas_topology();
        assert_eq!(before.meshes[&id].automatic_edges.len(), 1);
        let before_frame = document.snapshot()?.viewport_frame;
        assert!(
            document
                .validate_mesh_grid(
                    &ObjectRef::new(ObjectKind::Mesh, &id),
                    crate::MeshGridOptions {
                        columns: 1,
                        rows: 1
                    },
                )
                .unwrap_err()
                .to_string()
                .contains("modeling topology")
        );
        let mut mesh = document.session.document().mesh(&id).unwrap().clone();
        mesh.meshing
            .as_mut()
            .unwrap()
            .constraints
            .push(zipzi_core::MeshConstraint {
                endpoints: [0, 2],
                kind: zipzi_core::MeshConstraintKind::User,
            });
        let (_, receipt) = document
            .session
            .edit("Constrain", None, |edit| edit.replace_mesh(mesh))?;
        document.consume_authoring_receipt(&receipt, None);
        let constrained = document.canvas_topology();
        assert!(!Arc::ptr_eq(&before, &constrained));
        assert!(!Arc::ptr_eq(&before.meshes[&id], &constrained.meshes[&id]));
        assert!(Arc::ptr_eq(
            &before.meshes[&other],
            &constrained.meshes[&other]
        ));
        assert_eq!(constrained.meshes[&id].user_edges.len(), 1);
        assert!(constrained.meshes[&id].automatic_edges.is_empty());
        assert_eq!(
            document.snapshot()?.viewport_frame.drawables,
            before_frame.drawables
        );
        document.undo()?;
        assert!(!Arc::ptr_eq(&constrained, &document.canvas_topology()));
        assert!(
            document
                .model()
                .mesh(&id)
                .unwrap()
                .meshing
                .as_ref()
                .unwrap()
                .constraints
                .is_empty()
        );
        document.redo()?;
        assert_eq!(
            document
                .model()
                .mesh(&id)
                .unwrap()
                .meshing
                .as_ref()
                .unwrap()
                .constraints
                .len(),
            1
        );
        assert_eq!(
            document.snapshot()?.viewport_frame.drawables,
            before_frame.drawables
        );
        let before_position = document.canvas_topology();
        let before_source = *document.canvas_topology_source.lock().unwrap();
        let (_, receipt) = document.session.edit("Position", None, |edit| {
            edit.set_vertex_positions(&id, &[(0, Vec2::new(0.05, 0.05))])
        })?;
        document.consume_authoring_receipt(&receipt, None);
        let after_position = document.canvas_topology();
        assert_ne!(
            before_source,
            *document.canvas_topology_source.lock().unwrap()
        );
        assert!(Arc::ptr_eq(
            &before_position.meshes[&id],
            &after_position.meshes[&id]
        ));
        Ok(())
    }

    #[test]
    fn mixed_document_and_scene_labels_refresh_canvas_through_history() -> anyhow::Result<()> {
        let mut document = Document::new_blank()?;
        let id = Uuid::new_v4().to_string();
        document.session.edit("Mesh", None, |edit| {
            crate::test_sdk::insert_fixture_mesh(
                edit,
                zipzi_core::Mesh {
                    id: id.clone(),
                    name: "Before".into(),
                    ..Default::default()
                },
            )
        })?;
        document.after_history(true);
        let object = ObjectRef::new(ObjectKind::Mesh, &id);
        let before = document.canvas_topology();
        let index = document.object_index();
        let (_, receipt) = document.session.edit("Layout and label", None, |edit| {
            edit.edit_document(DocumentAuthoringEdit::Patch {
                expected: DocumentValue::Layout(None),
                value: DocumentValue::Layout(Some(std::collections::BTreeMap::from([(
                    "CenterX".into(),
                    3.,
                )]))),
            })?;
            edit.edit_scene(
                SceneEdit::Patch {
                    id: id.clone(),
                    expected: SceneFieldValue::Label("Before".into()),
                    value: SceneFieldValue::Label("After".into()),
                    clear_glue_pairs: false,
                },
                Default::default(),
                &Default::default(),
            )
            .map(|_| ())
        })?;
        document.consume_authoring_receipt(&receipt, None);
        assert_eq!(document.canvas_topology().index.name(&object), "After");
        assert_eq!(document.object_index().get(&object).unwrap().name, "After");
        assert_eq!(before.index.name(&object), "Before");
        assert_eq!(index.get(&object).unwrap().name, "Before");
        assert!(before.same_geometry(&document.canvas_topology()));
        document.undo()?;
        assert_eq!(document.canvas_topology().index.name(&object), "Before");
        document.redo()?;
        assert_eq!(document.canvas_topology().index.name(&object), "After");
        assert!(before.same_geometry(&document.canvas_topology()));
        assert!(document.session.acknowledge_receipts().is_empty());
        Ok(())
    }

    #[test]
    fn mixed_metadata_and_organization_move_refresh_canvas_parentage() -> anyhow::Result<()> {
        let mut document = Document::new_blank()?;
        let mesh = Uuid::new_v4().to_string();
        let part = Uuid::new_v4().to_string();
        document.session.edit("Scene", None, |edit| {
            crate::test_sdk::insert_fixture_part(
                edit,
                zipzi_core::Part {
                    id: part.clone(),
                    ..Default::default()
                },
            )?;
            crate::test_sdk::insert_fixture_mesh(
                edit,
                zipzi_core::Mesh {
                    id: mesh.clone(),
                    ..Default::default()
                },
            )
        })?;
        document.after_history(true);
        let object = ObjectRef::new(ObjectKind::Mesh, &mesh);
        let previous = document.canvas_topology();
        let (_, receipt) = document.session.edit("Move and layout", None, |edit| {
            edit.edit_document(DocumentAuthoringEdit::Patch {
                expected: DocumentValue::Layout(None),
                value: DocumentValue::Layout(Some(Default::default())),
            })?;
            edit.edit_organization(zipzi_contract::document::OrganizationEdit::Move {
                ids: vec![mesh.clone()],
                destination: zipzi_contract::document::OrganizationCollection::PartMembers {
                    part_id: Some(part.clone()),
                },
                before: None,
            })
        })?;
        document.consume_authoring_receipt(&receipt, None);
        assert_eq!(
            document
                .canvas_topology()
                .index
                .get(&object)
                .unwrap()
                .part_id,
            part
        );
        assert!(previous.index.get(&object).unwrap().part_id.is_empty());
        document.undo()?;
        assert!(
            document
                .canvas_topology()
                .index
                .get(&object)
                .unwrap()
                .part_id
                .is_empty()
        );
        document.redo()?;
        assert_eq!(
            document
                .canvas_topology()
                .index
                .get(&object)
                .unwrap()
                .part_id,
            part
        );
        Ok(())
    }

    #[test]
    fn physics_topology_does_not_rebuild_canvas_geometry() -> anyhow::Result<()> {
        let mut document = Document::new_blank()?;
        let topology = document.canvas_topology();
        let plan =
            document.plan_physics_authoring(zipzi_core::document::PhysicsEdit::CreateGroup {
                asset_id: Uuid::new_v4().to_string(),
                id: Uuid::new_v4().to_string(),
                name: "Physics".into(),
                before: None,
            })?;
        let result = document.execute_physics_authoring(&plan)?;
        assert!(result.receipt.writes.root_changed(RootDomain::Physics));
        assert!(Arc::ptr_eq(&topology, &document.canvas_topology()));
        document.undo()?;
        assert!(Arc::ptr_eq(&topology, &document.canvas_topology()));
        document.redo()?;
        assert!(Arc::ptr_eq(&topology, &document.canvas_topology()));
        Ok(())
    }
}
