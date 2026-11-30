use std::sync::Arc;
use zipzi_core::document::MotionClip;
use zipzi_core::state::{AssetContent, AssetRecord, OwnedDocument};
use zipzi_core::types::{
    Appearance, BindingAxis, BlendShapeBinding, BlendShapeConstraint, BlendShapeKeyTable,
    DeltaGlueKeyform, DeltaKeyforms, DeltaMeshKeyform, DeltaOffscreenKeyform, DeltaPartKeyform,
    DeltaRotationKeyform, DeltaWarpKeyform, Glue, GlueVertexPair, MeshBinding, MeshKeyform,
    Offscreen, OffscreenKeyform, SceneBinding, Status, TransformKind, Vec2,
};
use zipzi_core::{PartKeyform, RotationKeyform, SceneTrack, WarpKeyform};

use crate::resources::is_valid_asset_path;

use super::types::*;

/// Decoded owned content plus stored image descriptors, before resource acquisition.
pub(crate) struct DecodedState {
    pub model: OwnedDocument,
    pub images: Vec<zipzi_core::ImageAsset>,
}
pub(crate) fn decode_state(text: &str) -> Result<DecodedState, Status> {
    match super::decode::document_version(text)? {
        22 => decode_wire::<super::v22::V22Motion>(text),
        23..=super::CURRENT_DOCUMENT_VERSION => decode_wire::<MotionClip>(text),
        _ => Err(Status::error(
            "UNSUPPORTED_VERSION",
            "Unsupported project document version",
        )),
    }
}

fn decode_wire<M: serde::de::DeserializeOwned + Into<MotionClip>>(
    text: &str,
) -> Result<DecodedState, Status> {
    let wire: ProjectWire<M> =
        serde_json::from_str(text).map_err(|e| Status::error("INVALID_PROJECT", e.to_string()))?;
    let version = wire.format_version;
    let legacy_rig = match &wire.document.rig {
        Present::Present(_) if version >= 35 => {
            return Err(Status::error(
                "INVALID_PROJECT",
                "Document v35 does not accept the legacy rig field",
            ));
        }
        Present::Present(rig) => rig.as_ref(),
        Present::Absent => None,
    };
    if version < 25 && legacy_rig.is_some() {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Skeletal data requires document v25",
        ));
    }
    if version < 35 && wire.document.skeletal != Default::default() {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Native skeletal records require document v35",
        ));
    }
    if version < 33
        && wire
            .document
            .meshes
            .iter()
            .any(|mesh| mesh.skinning.is_some())
    {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Mesh skinning requires document v33",
        ));
    }
    if version >= 33
        && legacy_rig
            .into_iter()
            .flat_map(|rig| rig.attachments.iter())
            .any(|attachment| !attachment.mesh_id.is_empty() && attachment.weights.is_some())
    {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Renderable weights belong to Mesh skinning",
        ));
    }
    if let Some(rig) = legacy_rig {
        if version < 34
            && rig
                .controls
                .values()
                .any(|shape| shape.skinning.is_some() || !shape.vertex_ids.is_empty())
        {
            return Err(Status::error(
                "INVALID_PROJECT",
                "Control shape vertex IDs and skinning require document v34",
            ));
        }
        if version >= 34 && rig.attachments.iter().any(|a| a.weights.is_some()) {
            return Err(Status::error(
                "INVALID_PROJECT",
                "Control weights belong to the control shape",
            ));
        }
    }
    let implicit_slot_parents = version < 27;
    let (doc, display_info, animation_assets) = super::decode::admit_wire(wire)?;
    let mut input = OwnedDocument {
        id: doc.id,
        rig: match doc.rig {
            Present::Present(value) => value,
            Present::Absent => None,
        },
        skeletal: doc.skeletal,
        setup: zipzi_core::ModelSetup {
            export: doc.export_settings,
            source_canvas: doc.source_canvas,
        },
        parts: doc.parts,
        parameters: doc.parameters,
        draw_order_groups: doc.draw_order_groups,
        hierarchy_order: doc.hierarchy_order,
        display_info: display_info.expect("admitted display info"),
        editor_state: match doc.editor_state {
            Present::Present(value) => value,
            Present::Absent => Default::default(),
        },
        expressions: animation_assets.expressions,
        motions: animation_assets
            .motions
            .into_iter()
            .map(Into::into)
            .collect(),
        motion_groups: animation_assets.motion_groups,
        motion_roots: animation_assets.motion_roots,
        pose: animation_assets.pose.map(Arc::new),
        physics: animation_assets.physics.map(Arc::new),
        missing_attachments: animation_assets.missing_attachments,
        package_attachments: animation_assets.package_attachments,
        model3_settings: serde_json::from_value(animation_assets.model3_settings)
            .map_err(|e| Status::error("INVALID_PROJECT", e.to_string()))?,
        ..Default::default()
    };
    if version < 37 {
        let slots = match &mut input.rig {
            Some(rig) => &mut rig.slots,
            None => &mut input.skeletal.slots,
        };
        for (rank, slot) in slots.iter_mut().enumerate() {
            slot.draw_order = rank as i32;
        }
        let slot_count = slots.len();
        let legacy = input
            .rig
            .iter()
            .flat_map(|rig| rig.clips.values())
            .flat_map(|clip| &clip.draw_order);
        let keys = input
            .motions
            .iter()
            .filter_map(|clip| clip.skeletal.as_ref())
            .flat_map(|s| s.channels.draw_order.keys.iter());
        if keys
            .chain(legacy)
            .any(|k| !k.values.is_empty() && k.values.len() != slot_count)
        {
            return Err(Status::error(
                "INVALID_DRAW_ORDER",
                "Incomplete legacy slot permutation",
            ));
        }
    }
    if version < 28
        && input.motions.iter().any(|motion| {
            motion.skeletal.is_some() || motion.events.iter().any(|event| event.skeletal.is_some())
        })
    {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Motion-owned skeletal channels require document v28",
        ));
    }
    if version >= 28 && input.rig.as_ref().is_some_and(|rig| !rig.clips.is_empty()) {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Skeletal channels must belong to a motion in document v28",
        ));
    }
    let motions = input
        .motions
        .iter()
        .filter_map(|clip| clip.skeletal.as_ref());
    if version < 33 {
        let keys = motions
            .clone()
            .flat_map(|motion| motion.channels.deforms.values())
            .flat_map(|track| track.keys.iter());
        let legacy_keys = input
            .rig
            .iter()
            .flat_map(|rig| rig.clips.values())
            .flat_map(|clip| clip.deforms.values())
            .flatten();
        for key in keys.chain(legacy_keys) {
            if key.influence_offsets.is_some() {
                return Err(Status::error(
                    "INVALID_PROJECT",
                    "Influence-addressed Mesh deform keys require document v33",
                ));
            }
            if version < 32 && key.vertex_offsets.is_some() {
                return Err(Status::error(
                    "INVALID_PROJECT",
                    "Vertex-addressed Mesh deform keys require document v32",
                ));
            }
        }
    }
    for motion in motions {
        if version < 32 && input.rig.is_none() {
            return Err(Status::error(
                "MISSING_RIG",
                "Skeletal motion requires a skeleton",
            ));
        }
        let missing_id = match version {
            29 => motion
                .channels
                .scalar_and_attachment_ids()
                .any(str::is_empty),
            30.. => motion.channels.timeline_ids().any(str::is_empty),
            _ => false,
        };
        if missing_id {
            return Err(Status::error(
                "INVALID_PROJECT",
                format!("Skeletal timeline IDs are required in document v{version}"),
            ));
        }
    }
    for t in doc.transforms {
        input
            .transforms
            .push(super::decode::transform_from_wire(t, version)?);
    }
    for m in doc.meshes {
        input
            .meshes
            .push(super::decode::mesh_from_wire(m, version)?);
    }
    if version < 37 {
        preserve_interleaved_attachment_ties(&mut input);
    }
    let bones: std::collections::HashSet<_> = input
        .rig
        .iter()
        .flat_map(|rig| rig.bones.iter().map(|b| b.id.as_str()))
        .chain(
            input
                .skeletal
                .bones
                .iter()
                .map(|record| record.bone.id.as_str()),
        )
        .collect();
    for parent in input
        .meshes
        .iter()
        .filter_map(|m| m.parent_id.as_ref())
        .chain(input.transforms.iter().filter_map(|t| t.parent_id.as_ref()))
    {
        let id = parent.as_str();
        if id.is_empty()
            || matches!(parent, zipzi_core::SpaceParentId::Bone(_)) != bones.contains(id)
        {
            return Err(Status::error(
                "INVALID_PROJECT",
                format!("Invalid geometry parent: {id}"),
            ));
        }
    }
    for asset in &doc.assets {
        if let Some(content) = &asset.content {
            if !is_valid_asset_path(&content.source)
                || content.sha256.len() != 64
                || !content
                    .sha256
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                || !content.is_valid()
            {
                return Err(Status::error("INVALID_PROJECT", "Invalid image descriptor"));
            }
        }
        input.assets.push(AssetRecord {
            id: asset.id.clone(),
            name: asset.name.clone(),
            content: match asset
                .content
                .as_ref()
                .map(|c| &c.source)
                .or(asset.unresolved_source.as_ref())
            {
                Some(source) => AssetContent::Unresolved {
                    source: source.clone(),
                },
                None => AssetContent::Empty,
            },
        });
    }
    for b in doc.bindings {
        let axes = b.axes.into_iter().map(BindingAxis::from).collect();
        let keyforms = b
            .keyforms
            .into_iter()
            .map(|f| MeshKeyform {
                samples: f.samples,
                keys: vec![],
                positions: f.positions.iter().map(|p| Vec2::new(p[0], p[1])).collect(),
                appearance: f.appearance.map(Appearance::from).unwrap_or_default(),
                draw_order: f.draw_order,
            })
            .collect();
        input.bindings.push(MeshBinding {
            id: b.id,
            mesh_id: b.mesh_id,
            axes,
            keyforms,
        });
    }

    for sb in doc.scene_bindings {
        let axes = sb.axes.into_iter().map(BindingAxis::from).collect();
        let bone = input
            .rig
            .as_ref()
            .is_some_and(|rig| rig.bone(&sb.target_id).is_some())
            || input
                .skeletal
                .bones
                .iter()
                .any(|record| record.bone.id == sb.target_id);
        if (bone && version < 31)
            || sb
                .keyforms
                .iter()
                .any(|form| form.bone_local.is_some() != bone)
        {
            return Err(Status::error(
                "INVALID_PROJECT",
                format!("Invalid bone keyforms for {}", sb.target_id),
            ));
        }
        let track = match input
            .transforms
            .iter()
            .find(|t| t.id == sb.target_id)
            .map(|t| t.kind())
        {
            Some(TransformKind::Warp) => SceneTrack::Warp {
                target_id: sb.target_id.into(),
                keyforms: sb
                    .keyforms
                    .into_iter()
                    .map(|f| WarpKeyform {
                        samples: f.samples,
                        bezier: f.bezier.clone(),
                        keys: vec![],
                        positions: f
                            .positions
                            .into_iter()
                            .map(|p| Vec2::new(p[0], p[1]))
                            .collect(),
                        appearance: f.appearance.map(Appearance::from).unwrap_or_default(),
                    })
                    .collect(),
            },
            Some(TransformKind::Rotation) => SceneTrack::Rotation {
                target_id: sb.target_id.into(),
                keyforms: sb
                    .keyforms
                    .into_iter()
                    .map(|f| RotationKeyform {
                        samples: f.samples,
                        keys: vec![],
                        rotation: f.rotation.into(),
                        appearance: f.appearance.map(Appearance::from).unwrap_or_default(),
                    })
                    .collect(),
            },
            None if bone => SceneTrack::Bone {
                target_id: sb.target_id,
                keyforms: sb
                    .keyforms
                    .into_iter()
                    .map(|form| zipzi_core::BoneKeyform {
                        samples: form.samples,
                        keys: vec![],
                        local: form.bone_local.expect("admitted bone keyform"),
                    })
                    .collect(),
            },
            None => SceneTrack::Part {
                target_id: sb.target_id.into(),
                keyforms: sb
                    .keyforms
                    .into_iter()
                    .map(|f| PartKeyform {
                        samples: f.samples,
                        keys: vec![],
                        draw_order: f.draw_order,
                    })
                    .collect(),
            },
        };
        input.scene_bindings.push(SceneBinding {
            id: sb.id,
            axes,
            track,
        });
    }

    for t in doc.blend_key_tables {
        input.blend_key_tables.push(BlendShapeKeyTable {
            samples: t.samples,
            base_sample_id: t.base_sample_id,
            id: t.id,
            parameter_id: t.parameter_id,
            keys: vec![],
            base_key_idx: 0,
        });
    }

    for c in doc.blend_constraints {
        input.blend_constraints.push(BlendShapeConstraint {
            samples: c.samples,
            id: c.id,
            parameter_id: c.parameter_id,
            keys: vec![],
            weights: vec![],
        });
    }

    for g in doc.glues {
        if g.binding_id.is_some() {
            return Err(Status::error(
                "INVALID_GLUE_BINDING",
                "Legacy MeshBinding references cannot represent Glue intensity",
            ));
        }
        let pairs = g
            .pairs
            .into_iter()
            .map(|p| GlueVertexPair {
                id: p.id,
                vertex_a: p.vertex_a,
                vertex_b: p.vertex_b,
                weight_a: p.weight_a,
                weight_b: p.weight_b,
            })
            .collect();
        input.glues.push(Glue {
            id: g.id,
            runtime_id: g.runtime_id,
            name: g.name,
            mesh_a_id: g.mesh_a_id,
            mesh_b_id: g.mesh_b_id,
            pairs,
            intensity: g.intensity,
            binding: g.binding,
        });
    }

    for o in doc.offscreens {
        let keyforms = o.keyforms.into_iter().map(OffscreenKeyform::from).collect();
        input.offscreens.push(Offscreen {
            id: o.id,
            runtime_id: o.runtime_id,
            name: o.name,
            part_id: o.part_id,
            enabled: o.enabled,
            blend_mode: o.blend_mode,
            flags: o.flags,
            masks: o.masks,
            part_keyform_indices: o.part_keyform_indices,
            keyforms,
        });
    }

    for b in doc.blend_bindings {
        let keyforms = match b.keyforms {
            DeltaKeyformsWire::Mesh(forms) => DeltaKeyforms::Mesh(
                forms
                    .into_iter()
                    .map(|f| DeltaMeshKeyform {
                        sample_id: f.sample_id,
                        positions: f
                            .positions
                            .into_iter()
                            .map(|p| Vec2::new(p[0], p[1]))
                            .collect(),
                        opacity: f.opacity,
                        draw_order: f.draw_order,
                        multiply: f.multiply,
                        screen: f.screen,
                    })
                    .collect(),
            ),
            DeltaKeyformsWire::Warp(forms) => DeltaKeyforms::Warp(
                forms
                    .into_iter()
                    .map(|f| DeltaWarpKeyform {
                        sample_id: f.sample_id,
                        points: f
                            .points
                            .into_iter()
                            .map(|p| Vec2::new(p[0], p[1]))
                            .collect(),
                        opacity: f.opacity,
                        multiply: f.multiply,
                        screen: f.screen,
                    })
                    .collect(),
            ),
            DeltaKeyformsWire::Rotation(forms) => DeltaKeyforms::Rotation(
                forms
                    .into_iter()
                    .map(|f| DeltaRotationKeyform {
                        sample_id: f.sample_id,
                        origin: f.origin.map(|p| Vec2::new(p[0], p[1])),
                        angle: f.angle,
                        scale: f.scale,
                        opacity: f.opacity,
                        multiply: f.multiply,
                        screen: f.screen,
                    })
                    .collect(),
            ),
            DeltaKeyformsWire::Part(forms) => DeltaKeyforms::Part(
                forms
                    .into_iter()
                    .map(|f| DeltaPartKeyform {
                        sample_id: f.sample_id,
                        draw_order: f.draw_order,
                    })
                    .collect(),
            ),
            DeltaKeyformsWire::Glue(forms) => DeltaKeyforms::Glue(
                forms
                    .into_iter()
                    .map(|f| DeltaGlueKeyform {
                        sample_id: f.sample_id,
                        intensity: f.intensity,
                    })
                    .collect(),
            ),
            DeltaKeyformsWire::Offscreen(forms) => DeltaKeyforms::Offscreen(
                forms
                    .into_iter()
                    .map(|f| DeltaOffscreenKeyform {
                        sample_id: f.sample_id,
                        opacity: f.opacity,
                        multiply: f.multiply,
                        screen: f.screen,
                    })
                    .collect(),
            ),
        };
        input.blend_bindings.push(BlendShapeBinding {
            id: b.id,
            target_id: b.target_id,
            target_kind: b.target_kind,
            key_table_id: b.key_table_id,
            constraint_ids: b.constraint_ids,
            keyforms,
        });
    }

    if implicit_slot_parents {
        upgrade_slot_parents(&mut input)?;
    }
    Ok(DecodedState {
        model: input,
        images: doc.assets,
    })
}

/// v25 and v26 stored rigid attachment vertices in slot-bone space with an empty mesh parent.
fn upgrade_slot_parents(doc: &mut OwnedDocument) -> Result<(), Status> {
    use std::collections::{HashMap, HashSet};
    let Some(rig) = &doc.rig else { return Ok(()) };
    let attachments: HashSet<_> = rig.attachments.iter().map(|a| a.mesh_id.as_str()).collect();
    let active = |parameter: &str, keys: usize| !parameter.is_empty() && keys != 0;
    let tables: HashSet<_> = doc
        .blend_key_tables
        .iter()
        .filter(|t| active(&t.parameter_id, t.keys.len()))
        .map(|t| t.id.as_str())
        .collect();
    let constraints: HashSet<_> = doc
        .blend_constraints
        .iter()
        .filter(|c| active(&c.parameter_id, c.keys.len()))
        .map(|c| c.id.as_str())
        .collect();
    if doc
        .bindings
        .iter()
        .any(|b| attachments.contains(b.mesh_id.as_str()))
        || doc.blend_bindings.iter().any(|b| {
            attachments.contains(b.target_id.as_str())
                && tables.contains(b.key_table_id.as_str())
                && b.constraint_ids
                    .iter()
                    .all(|id| constraints.contains(id.as_str()))
        })
    {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Legacy slot geometry has a conflicting mesh binding",
        ));
    }
    let slots: HashMap<_, _> = rig.slots.iter().map(|s| (&s.id, &s.bone_id)).collect();
    let mut meshes: HashMap<_, _> = doc
        .meshes
        .iter_mut()
        .map(|m| (m.id.as_str(), &mut m.parent_id))
        .collect();
    for a in &rig.attachments {
        if let Some(parent) = meshes.get_mut(a.mesh_id.as_str()) {
            if parent.is_some() {
                return Err(Status::error(
                    "INVALID_PROJECT",
                    "Legacy slot attachment has an explicit geometry parent",
                ));
            }
            if a.weights.is_none() {
                let bone = slots
                    .get(&a.slot_id)
                    .ok_or_else(|| Status::error("INVALID_RIG", &a.slot_id))?;
                **parent = Some(zipzi_core::SpaceParentId::Bone((*bone).clone()));
            }
        }
    }
    Ok(())
}

// Before v37 each attachment used its own Mesh position to break equal-priority ties.
// Only a slot with another drawing member between its alternatives can affect visible stacking.
fn preserve_interleaved_attachment_ties(input: &mut OwnedDocument) {
    use std::collections::{HashMap, HashSet};
    let (slots, attachments): (_, Vec<_>) = match &mut input.rig {
        Some(rig) => (
            &mut rig.skeleton.slots,
            rig.skeleton.attachments.iter().collect(),
        ),
        None => (
            &mut input.skeletal.slots,
            input
                .skeletal
                .attachments
                .iter()
                .map(|r| &r.attachment)
                .collect(),
        ),
    };
    if slots.is_empty() {
        return;
    }
    let owners: HashMap<_, _> = attachments
        .into_iter()
        .filter(|a| !a.mesh_id.is_empty())
        .map(|a| (a.mesh_id.as_str(), a.slot_id.as_str()))
        .collect();
    let mut interleaved = HashSet::new();
    let mut seen = HashMap::new();
    let mut visit = |position: usize, id: &str| {
        if let Some(&slot) = owners.get(id) {
            if seen
                .insert(slot, position)
                .is_some_and(|last| last + 1 != position)
            {
                interleaved.insert(slot);
            }
        }
    };
    if let Some(groups) = &input.draw_order_groups {
        for group in groups {
            for (position, id) in group.items.iter().enumerate() {
                visit(position, id);
            }
        }
    } else {
        let mut counts = HashMap::new();
        for mesh in &input.meshes {
            let position = counts.entry(&mesh.part_id).or_insert(0);
            visit(*position, &mesh.id);
            *position += 1;
        }
    }
    for slot in slots {
        slot.legacy_attachment_ties = interleaved.contains(slot.id.as_str());
    }
}
