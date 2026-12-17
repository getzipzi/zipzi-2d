//! Cross-domain patches are composed against the frozen typed removal set.
//! None of these known references are converted to unresolved imported values.
use super::*;

impl Model<'_> {
    pub(crate) fn resolve_motion_registration_deletion(
        &self,
        removed: &mut BTreeMap<DeletionObject, DeletionReason>,
        report: &mut DeletionReport,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let mut by_clip: BTreeMap<&str, Vec<(&MotionRegistration, Option<&str>)>> = BTreeMap::new();
        for entry in self.motion_roots() {
            by_clip
                .entry(&entry.clip_id)
                .or_default()
                .push((entry, None));
        }
        for group in self.motion_groups() {
            for entry in &group.entries {
                by_clip
                    .entry(&entry.clip_id)
                    .or_default()
                    .push((entry, Some(&group.id)));
            }
        }
        let mut retained = BTreeSet::new();
        for (clip, entries) in by_clip {
            control.checkpoint()?;
            if removed.contains_key(&object(DeletionKind::Motion, clip))
                || !entries.iter().all(|(e, _)| {
                    removed.contains_key(&object(DeletionKind::MotionRegistration, &e.id))
                })
            {
                continue;
            }
            if let Some((entry, group)) = entries.iter().find(|(e, _)| {
                removed.get(&object(DeletionKind::MotionRegistration, &e.id))
                    == Some(&DeletionReason::Owned)
            }) {
                let key = object(DeletionKind::MotionRegistration, &entry.id);
                removed.remove(&key);
                retained.insert(key.clone());
                report.rewritten.push(DeletionRelation {
                    owner: key.clone(),
                    field: DeletionField::MotionRegistrationContainer,
                    target: object(DeletionKind::MotionGroup, group.unwrap()),
                });
                report
                    .effects
                    .push(DeletionEffect::MotionRegistrationMoved {
                        registration: key,
                        group: object(DeletionKind::MotionGroup, group.unwrap()),
                    });
            } else {
                report.decisions.push(DeletionDecision {
                    object: object(DeletionKind::Motion, clip),
                    reason: DeletionDecisionReason::InvalidContainer {
                        code: "LAST_MOTION_REGISTRATION".into(),
                    },
                    choices: vec![DeletionChoice::DeleteSubtree, DeletionChoice::Cancel],
                });
            }
        }
        report
            .relations
            .retain(|r| r.field != DeletionField::Owned || !retained.contains(&r.target));
        Ok(())
    }

    pub(crate) fn analyze_business_deletion(
        &self,
        request: &DeletionRequest,
        removed: &BTreeMap<DeletionObject, DeletionReason>,
        report: &mut DeletionReport,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let deleted = |kind, id: &str| removed.contains_key(&object(kind, id));
        for (id, &value) in &request.parameter_slices {
            let p = self
                .get_parameter(id)
                .ok_or_else(|| Status::error("MISSING_PARAMETER", id))?;
            if !value.is_finite() || value < p.minimum || value > p.maximum {
                return Err(Status::error("INVALID_PARAMETER_SLICE", id));
            }
        }
        let mut textures: BTreeMap<DeletionObject, Vec<&DeletionRelation>> = BTreeMap::new();
        for relation in report
            .rewritten
            .iter()
            .filter(|r| r.field == DeletionField::Texture)
        {
            textures
                .entry(relation.target.clone())
                .or_default()
                .push(relation);
        }
        for (texture, relations) in textures {
            let replacement = request.texture_replacements.get(&texture.id);
            let required = relations.iter().any(|r| {
                self.get_mesh(&r.owner.id)
                    .and_then(|m| m.sequence.as_ref())
                    .is_some_and(|s| s.frames.iter().any(|f| f.asset == texture.id))
            });
            let valid = replacement.is_some_and(|v| {
                (!required || v.is_some())
                    && v.as_ref().is_none_or(|id| {
                        self.content.assets.contains_key(id) && !deleted(DeletionKind::Texture, id)
                    })
            });
            if !valid {
                report.decisions.push(DeletionDecision {
                    object: texture,
                    reason: DeletionDecisionReason::TextureReplacementRequired,
                    choices: if required {
                        vec![DeletionChoice::ChooseTexture, DeletionChoice::Cancel]
                    } else {
                        vec![
                            DeletionChoice::ChooseTexture,
                            DeletionChoice::ClearTexture,
                            DeletionChoice::Cancel,
                        ]
                    },
                });
            } else {
                for relation in relations {
                    report.effects.push(DeletionEffect::ResourceReplaced {
                        object: relation.owner.clone(),
                        source: texture.clone(),
                        replacement: replacement
                            .unwrap()
                            .as_ref()
                            .map(|id| object(DeletionKind::Texture, id)),
                    });
                }
            }
        }
        for relation in &report.rewritten {
            if matches!(
                relation.field,
                DeletionField::AttachmentSound
                    | DeletionField::AttachmentUserData
                    | DeletionField::AttachmentMotionSync
            ) {
                report.effects.push(DeletionEffect::ResourceReplaced {
                    object: relation.owner.clone(),
                    source: relation.target.clone(),
                    replacement: None,
                });
            }
        }
        for relation in &report.relations {
            if matches!(
                relation.field,
                DeletionField::MotionParameter
                    | DeletionField::ExpressionParameter
                    | DeletionField::ExpressionSourceParameter
            ) {
                report
                    .effects
                    .push(DeletionEffect::ParameterAnimationRemoved(
                        relation.owner.clone(),
                    ));
            }
        }
        for removal in removed.keys().filter(|o| {
            matches!(
                o.kind,
                DeletionKind::BlendBinding
                    | DeletionKind::MeshBinding
                    | DeletionKind::SceneBinding
                    | DeletionKind::GlueBinding
            )
        }) {
            let host = self
                .get_blend_binding(&removal.id)
                .map(|b| b.target_id.as_str())
                .or_else(|| self.get_binding(&removal.id).map(|b| b.mesh_id.as_str()))
                .or_else(|| self.get_scene_binding(&removal.id).map(|b| b.target_id()))
                .or_else(|| {
                    (removal.kind == DeletionKind::GlueBinding).then_some(removal.id.as_str())
                });
            if let Some(host) = host
                .and_then(|id| self.deletion_scene_object(id))
                .filter(|o| !removed.contains_key(o))
            {
                report
                    .effects
                    .push(DeletionEffect::BindingContributionRemoved {
                        object: host,
                        binding: removal.clone(),
                    });
            }
        }
        for binding in removed
            .keys()
            .filter(|k| k.kind == DeletionKind::SceneBinding)
        {
            let b = self.get_scene_binding(&binding.id).unwrap();
            if deleted(DeletionKind::Part, b.target_id()) {
                continue;
            }
            if let Some(os) = self
                .offscreen_for_part(b.target_id())
                .filter(|o| !deleted(DeletionKind::Offscreen, &o.id))
            {
                let mapping = request
                    .offscreen_placements
                    .get(&os.id)
                    .filter(|p| p.part_id == os.part_id)
                    .and_then(|p| p.mapping.as_ref());
                let valid = mapping.is_some_and(|m| {
                    (m.is_empty() || m.len() == 1)
                        && m.iter().all(|&i| i < 0 || (i as usize) < os.keyforms.len())
                });
                if !valid {
                    report.decisions.push(DeletionDecision {
                        object: object(DeletionKind::Offscreen, &os.id),
                        reason: DeletionDecisionReason::OffscreenMappingRequired,
                        choices: vec![
                            DeletionChoice::SupplyOffscreenMapping,
                            DeletionChoice::DeleteSubtree,
                            DeletionChoice::Cancel,
                        ],
                    });
                } else {
                    let key = object(DeletionKind::Offscreen, &os.id);
                    report.rewritten.push(DeletionRelation {
                        owner: key.clone(),
                        field: DeletionField::ConvertedData,
                        target: binding.clone(),
                    });
                    report.effects.push(DeletionEffect::CompositionChanged(key));
                }
            }
        }
        let physics_ids: BTreeSet<_> = removed
            .keys()
            .filter(|k| {
                matches!(
                    k.kind,
                    DeletionKind::PhysicsInput
                        | DeletionKind::PhysicsOutput
                        | DeletionKind::PhysicsNode
                )
            })
            .map(|k| k.id.as_str())
            .collect();
        if let Some(asset) = self
            .physics()
            .as_ref()
            .filter(|p| !deleted(DeletionKind::Physics, &p.id))
        {
            for group in &asset.data.settings {
                control.checkpoint()?;
                if deleted(DeletionKind::PhysicsGroup, &group.id) {
                    continue;
                }
                if !group.entity_ids().any(|id| physics_ids.contains(id)) {
                    continue;
                }
                let mut proposed = group.as_ref().clone();
                proposed
                    .inputs
                    .retain(|c| !deleted(DeletionKind::PhysicsInput, &c.id));
                proposed
                    .outputs
                    .retain(|c| !deleted(DeletionKind::PhysicsOutput, &c.id));
                proposed
                    .vertices
                    .retain(|c| !deleted(DeletionKind::PhysicsNode, &c.id));
                let retained_nodes: BTreeSet<_> =
                    proposed.vertices.iter().map(|v| v.id.as_str()).collect();
                for output in &mut proposed.outputs {
                    if deleted(DeletionKind::PhysicsNode, &output.node_id) {
                        if let Some(replacement) = request
                            .physics_node_replacements
                            .get(&output.node_id)
                            .filter(|id| retained_nodes.contains(id.as_str()))
                        {
                            output.node_id = replacement.clone();
                        } else {
                            report.decisions.push(DeletionDecision {
                                object: object(DeletionKind::PhysicsNode, &output.node_id),
                                reason: DeletionDecisionReason::PhysicsNodeReplacementRequired,
                                choices: vec![
                                    DeletionChoice::ChoosePhysicsNode,
                                    DeletionChoice::Cancel,
                                ],
                            });
                        }
                    }
                }
                if proposed != **group {
                    for input in &group.inputs {
                        if deleted(DeletionKind::PhysicsInput, &input.id) {
                            report.effects.push(DeletionEffect::PhysicsChannelRemoved {
                                object: object(DeletionKind::PhysicsInput, &input.id),
                                group: object(DeletionKind::PhysicsGroup, &group.id),
                            });
                        }
                    }
                    for output in &group.outputs {
                        if deleted(DeletionKind::PhysicsOutput, &output.id) {
                            report.effects.push(DeletionEffect::PhysicsChannelRemoved {
                                object: object(DeletionKind::PhysicsOutput, &output.id),
                                group: object(DeletionKind::PhysicsGroup, &group.id),
                            });
                        }
                    }
                    let validity = if group
                        .vertices
                        .first()
                        .is_some_and(|v| deleted(DeletionKind::PhysicsNode, &v.id))
                    {
                        Err(Status::error("PHYSICS_ROOT_NODE", &group.id))
                    } else if proposed.vertices.len() < group.vertices.len()
                        && proposed.vertices.len() < 2
                    {
                        Err(Status::error("PHYSICS_CHAIN_TOO_SHORT", &group.id))
                    } else {
                        self.validate_native_physics_rig(&proposed)
                    };
                    if let Err(status) = validity {
                        report.decisions.push(DeletionDecision {
                            object: object(DeletionKind::PhysicsGroup, &group.id),
                            reason: DeletionDecisionReason::InvalidContainer { code: status.code },
                            choices: vec![DeletionChoice::DeleteSubtree, DeletionChoice::Cancel],
                        });
                    }
                }
            }
        }
        // Removing a drawing role never removes its Part or animation records.
        for key in removed
            .keys()
            .filter(|k| k.kind == DeletionKind::DrawingGroup && !deleted(DeletionKind::Part, &k.id))
        {
            if let Some(os) = self
                .offscreen_for_part(&key.id)
                .filter(|o| !deleted(DeletionKind::Offscreen, &o.id))
            {
                report.decisions.push(DeletionDecision {
                    object: object(DeletionKind::Offscreen, &os.id),
                    reason: DeletionDecisionReason::OffscreenOwnerUnavailable,
                    choices: vec![DeletionChoice::DeleteSubtree, DeletionChoice::Cancel],
                });
            }
        }
        Ok(())
    }

    pub(crate) fn install_business_deletion(
        &self,
        candidate: &mut DocumentBuilder,
        request: &DeletionRequest,
        report: &DeletionReport,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let mut display_info = (*candidate.content.display_info).clone();
        let mut editor_state = (*candidate.editor_state()).clone();
        let mut motion_groups = (*candidate.content.motion_groups).clone();
        let mut motion_roots = (*candidate.content.motion_roots).clone();
        let mut pose = (*candidate.pose()).clone();
        let mut physics = (*candidate.physics()).clone();
        let mut model3_settings = (*candidate.model3_settings()).clone();
        let mut package_attachments = (*candidate.content.package_attachments).clone();
        let removed: BTreeSet<_> = report.removed.iter().map(|r| r.object.clone()).collect();
        let deleted = |kind, id: &str| removed.contains(&object(kind, id));
        let scoped_deleted = |kind, id: &str, owner: &str| {
            removed.contains(&DeletionObject {
                kind,
                id: id.into(),
                owner_id: Some(owner.into()),
            })
        };
        for binding in removed
            .iter()
            .filter(|k| k.kind == DeletionKind::SceneBinding)
        {
            let b = self.get_scene_binding(&binding.id).unwrap();
            if let Some(os) = self.offscreen_for_part(b.target_id()) {
                if let Some(mapping) = request
                    .offscreen_placements
                    .get(&os.id)
                    .filter(|p| p.part_id == os.part_id)
                    .and_then(|p| p.mapping.clone())
                {
                    if let Some(retained) = candidate.offscreens_mut(&os.id) {
                        retained.part_keyform_indices = mapping;
                    }
                }
            }
        }
        let glue_ids = candidate
            .content
            .glues
            .order()
            .iter()
            .filter(|id| deleted(DeletionKind::GlueBinding, id))
            .cloned()
            .collect::<Vec<_>>();
        for id in glue_ids {
            candidate.glues_mut(&id).unwrap().binding = None;
        }
        candidate.retain_parameters(|id| !deleted(DeletionKind::Parameter, id));
        candidate.retain_assets(|id, _| !deleted(DeletionKind::Texture, id));
        let texture_users: Vec<_> = candidate
            .content
            .meshes
            .shared_map()
            .values()
            .filter(|mesh| {
                mesh.texture_asset_id
                    .resolved_id()
                    .is_some_and(|id| deleted(DeletionKind::Texture, id))
                    || mesh.sequence.as_ref().is_some_and(|s| {
                        s.frames
                            .iter()
                            .any(|f| deleted(DeletionKind::Texture, &f.asset))
                    })
            })
            .map(|mesh| mesh.id.clone())
            .collect();
        for id in texture_users {
            control.checkpoint()?;
            let mesh = candidate.meshes_mut(&id).unwrap();
            for frame in mesh.sequence.iter_mut().flat_map(|s| &mut s.frames) {
                if deleted(DeletionKind::Texture, &frame.asset) {
                    let asset = request
                        .texture_replacements
                        .get(&frame.asset)
                        .and_then(Option::as_ref)
                        .ok_or_else(|| Status::error("DELETION_DECISION_REQUIRED", &frame.asset))?;
                    frame.asset.clone_from(asset);
                }
            }
            if let Some(source) = mesh
                .texture_asset_id
                .resolved_id()
                .filter(|id| deleted(DeletionKind::Texture, id))
            {
                mesh.texture_asset_id = match request.texture_replacements.get(source) {
                    Some(Some(id)) => crate::SceneReference::Resolved {
                        object_id: id.clone(),
                    },
                    Some(None) => crate::SceneReference::Unspecified,
                    None => return Err(Status::error("DELETION_DECISION_REQUIRED", source)),
                };
            }
        }
        candidate.retain_blend_key_tables(|id, _| !deleted(DeletionKind::BlendKeyTable, id));
        candidate.retain_blend_constraints(|id, _| !deleted(DeletionKind::BlendConstraint, id));
        let constraint_users: Vec<_> = candidate
            .content
            .blend_bindings
            .shared_map()
            .values()
            .filter(|b| {
                b.constraint_ids
                    .iter()
                    .any(|id| deleted(DeletionKind::BlendConstraint, id))
            })
            .map(|b| b.id.clone())
            .collect();
        for id in constraint_users {
            let b = candidate.blend_bindings_mut(&id).unwrap();
            b.constraint_ids
                .retain(|id| !deleted(DeletionKind::BlendConstraint, id));
        }
        package_attachments.retain(|a| !deleted(DeletionKind::Attachment, &a.id));
        for relation in report
            .rewritten
            .iter()
            .filter(|r| r.field == DeletionField::MotionRegistrationContainer)
        {
            let (_, entry) = self.get_motion_registration(&relation.owner.id).unwrap();
            motion_roots.push(entry.clone());
        }
        motion_groups.retain(|g| !deleted(DeletionKind::MotionGroup, &g.id));
        for g in &mut motion_groups {
            g.entries
                .retain(|e| !deleted(DeletionKind::MotionRegistration, &e.id));
        }
        motion_roots.retain(|e| !deleted(DeletionKind::MotionRegistration, &e.id));
        for e in motion_groups
            .iter_mut()
            .flat_map(|g| &mut g.entries)
            .chain(&mut motion_roots)
        {
            if matches!(&e.sound,Some(AttachmentRef::Resolved {attachment_id}) if deleted(DeletionKind::Attachment,attachment_id))
            {
                e.sound = None;
            }
        }
        for reference in [
            &mut model3_settings.user_data,
            &mut model3_settings.motion_sync,
        ] {
            if matches!(reference, Some(AttachmentRef::Resolved { attachment_id }) if deleted(DeletionKind::Attachment, attachment_id))
            {
                *reference = None;
            }
        }
        candidate.retain_motions(|id, _| !deleted(DeletionKind::Motion, id));
        let clip_ids = candidate
            .content
            .motions
            .shared_map()
            .values()
            .filter(|clip| {
                clip.tracks
                    .iter()
                    .any(|t| deleted(DeletionKind::MotionTrack, &t.id))
                    || clip
                        .events
                        .iter()
                        .any(|e| deleted(DeletionKind::MotionEvent, &e.id))
            })
            .map(|c| c.id.clone())
            .collect::<Vec<_>>();
        for id in clip_ids {
            let clip = candidate.motions_mut(&id).unwrap();
            control.checkpoint()?;
            if clip
                .tracks
                .iter()
                .any(|t| deleted(DeletionKind::MotionTrack, &t.id))
                || clip
                    .events
                    .iter()
                    .any(|e| deleted(DeletionKind::MotionEvent, &e.id))
            {
                clip.retain_curve_tracks(|id| !deleted(DeletionKind::MotionTrack, id));
                clip.events
                    .retain(|e| !deleted(DeletionKind::MotionEvent, &e.id));
            }
        }
        candidate.retain_expressions(|id, _| !deleted(DeletionKind::Expression, id));
        let expression_ids = candidate
            .content
            .expressions
            .shared_map()
            .values()
            .filter(|e| {
                e.entries
                    .iter()
                    .any(|v| deleted(DeletionKind::ExpressionEntry, &v.id))
                    || removed.iter().any(|v| v.owner_id.as_deref() == Some(&e.id))
            })
            .map(|e| e.id.clone())
            .collect::<Vec<_>>();
        for id in expression_ids {
            let expression = candidate.expressions_mut(&id).unwrap();
            control.checkpoint()?;
            expression
                .entries
                .retain(|e| !deleted(DeletionKind::ExpressionEntry, &e.id));
            let scene_affected = expression.source_scene().is_some_and(|scene| {
                scene
                    .tracks
                    .iter()
                    .any(|track| scoped_deleted(DeletionKind::ExpressionTrack, &track.id, &id))
                    || scene
                        .events
                        .iter()
                        .any(|event| scoped_deleted(DeletionKind::MotionEvent, &event.id, &id))
            });
            if scene_affected {
                let scene = expression.source_scene_mut().unwrap();
                scene.retain_curve_tracks(|track| {
                    !scoped_deleted(DeletionKind::ExpressionTrack, track, &id)
                });
                scene
                    .events
                    .retain(|e| !scoped_deleted(DeletionKind::MotionEvent, &e.id, &id));
            }
        }
        let changed_ids: BTreeSet<_> = removed
            .iter()
            .filter(|k| k.owner_id.is_none())
            .map(|k| k.id.as_str())
            .collect();
        if candidate
            .pose()
            .as_ref()
            .is_some_and(|p| deleted(DeletionKind::Pose, &p.id))
        {
            pose = None;
        } else if let Some(pose) = &mut pose {
            if pose.entity_ids().any(|id| changed_ids.contains(id)) {
                let pose = Arc::make_mut(pose);
                pose.groups
                    .retain(|g| !deleted(DeletionKind::PoseGroup, &g.id));
                for group in &mut pose.groups {
                    group
                        .entries
                        .retain(|e| !deleted(DeletionKind::PoseEntry, &e.id));
                    for entry in &mut group.entries {
                        if let Some(links) = &mut entry.links {
                            links.retain(|l| !deleted(DeletionKind::PoseLink, &l.id));
                        }
                    }
                }
            }
        }
        if candidate
            .physics()
            .as_ref()
            .is_some_and(|p| deleted(DeletionKind::Physics, &p.id))
        {
            physics = None;
        } else if let Some(asset) = &mut physics {
            let changed = asset.entity_ids().any(|id| changed_ids.contains(id));
            if changed {
                let asset = Arc::make_mut(asset);
                asset
                    .data
                    .settings
                    .retain(|g| !deleted(DeletionKind::PhysicsGroup, &g.id));
                for group in &mut asset.data.settings {
                    if group.entity_ids().any(|id| changed_ids.contains(id)) {
                        let group = Arc::make_mut(group);
                        group
                            .inputs
                            .retain(|v| !deleted(DeletionKind::PhysicsInput, &v.id));
                        group
                            .outputs
                            .retain(|v| !deleted(DeletionKind::PhysicsOutput, &v.id));
                        group
                            .vertices
                            .retain(|v| !deleted(DeletionKind::PhysicsNode, &v.id));
                        for output in &mut group.outputs {
                            if let Some(replacement) = request
                                .physics_node_replacements
                                .get(&output.node_id)
                                .filter(|_| deleted(DeletionKind::PhysicsNode, &output.node_id))
                            {
                                output.node_id = replacement.clone();
                            }
                        }
                    }
                }
                asset
                    .data
                    .meta
                    .dictionary
                    .retain(|g| !deleted(DeletionKind::PhysicsGroup, &g.id));
                asset.reconcile_counts();
            }
        }
        let retained_folder = |parent: Option<&str>| {
            let mut parent = parent.map(str::to_owned);
            while let Some(id) = parent
                .as_ref()
                .filter(|id| deleted(DeletionKind::ParameterFolder, id))
            {
                parent = self
                    .get_parameter_group(id)
                    .and_then(|g| g.parent_id.clone());
            }
            parent
        };
        if let Some(groups) = &mut display_info.parameter_groups {
            groups.retain(|g| !deleted(DeletionKind::ParameterFolder, &g.id));
            for g in groups {
                g.parent_id = retained_folder(g.parent_id.as_deref());
            }
        }
        if let Some(entries) = &mut display_info.parts {
            entries.retain(|entry|!matches!(entry,CdiPartEntry::Resolved {part_id,..} if deleted(DeletionKind::Part,part_id)));
        }
        if let Some(entries) = &mut display_info.parameters {
            entries.retain(|e| !matches!(e,CdiParameterEntry::Resolved {parameter_id,..} if deleted(DeletionKind::Parameter,parameter_id)));
            for entry in entries {
                match entry {
                    CdiParameterEntry::Resolved { group_id, .. }
                    | CdiParameterEntry::Unresolved { group_id, .. } => {
                        *group_id = retained_folder(group_id.as_deref());
                    }
                }
            }
        }
        if let Some(sets) = &mut display_info.combined_parameters {
            sets.retain(|s| !deleted(DeletionKind::CdiCombinedSet, &s.id));
            for set in sets {
                set.members
                    .retain(|m| !deleted(DeletionKind::CdiCombinedMember, &m.id));
            }
        }
        if let Some(groups) = &mut model3_settings.groups {
            groups.retain(|g| !deleted(DeletionKind::ModelParameterGroup, &g.id));
            for group in groups {
                group
                    .parameters
                    .retain(|m| !deleted(DeletionKind::ModelParameterMember, &m.id));
            }
        }
        for key in &removed {
            if key.owner_id.is_none()
                && !matches!(
                    key.kind,
                    DeletionKind::DrawingGroup | DeletionKind::GlueBinding
                )
            {
                editor_state.objects.remove(&key.id);
                editor_state.rotation_bone_lengths.remove(&key.id);
                editor_state.rotation_bone_reference_scales.remove(&key.id);
                editor_state.rotation_bone_angle_offsets.remove(&key.id);
                if let Some(bindings) = &mut editor_state.cursor_preview_bindings {
                    bindings.remove(&key.id);
                }
                if let Some(parameters) = &mut editor_state.breath_preview_parameters {
                    parameters.retain(|id| id != &key.id);
                }
            }
        }
        if display_info != *candidate.content.display_info {
            *candidate.display_info_mut() = display_info;
        }
        if editor_state != *candidate.editor_state() {
            *candidate.editor_state_mut() = editor_state;
        }
        if motion_groups != *candidate.content.motion_groups {
            *candidate.motion_groups_mut() = motion_groups;
        }
        if motion_roots != *candidate.content.motion_roots {
            *candidate.motion_roots_mut() = motion_roots;
        }
        if pose != *candidate.pose() {
            *candidate.pose_mut() = pose;
        }
        if physics != *candidate.physics() {
            candidate.set_physics(physics)?;
        }
        if model3_settings != *candidate.model3_settings() {
            *candidate.model3_settings_mut() = model3_settings;
        }
        if package_attachments != *candidate.content.package_attachments {
            *candidate.package_attachments_mut() = package_attachments;
        }
        Ok(())
    }
}
