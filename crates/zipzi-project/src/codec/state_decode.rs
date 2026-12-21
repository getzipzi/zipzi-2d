use std::sync::Arc;
use zipzi_core::document::MotionClip;
use zipzi_core::state::{AssetContent, AssetRecord, OwnedDocument};
use zipzi_core::types::{
    Appearance, BindingAxis, BlendShapeBinding, BlendShapeConstraint, BlendShapeKeyTable,
    BlendShapeTargetKind, DeltaGlueKeyform, DeltaKeyforms, DeltaMeshKeyform, DeltaOffscreenKeyform,
    DeltaPartKeyform, DeltaRotationKeyform, DeltaWarpKeyform, Glue, GlueVertexPair, MeshBinding,
    Offscreen, OffscreenKeyform, SceneBinding, Status, TransformKind, Vec2,
};
use zipzi_core::{PartKeyform, RotationKeyform, SceneTrack, WarpKeyform};

use crate::resources::is_valid_asset_path;

use super::{
    legacy_skeleton::{self, LegacyMigration, LegacyRig},
    types::*,
};

/// Decoded owned content plus stored image descriptors, before resource acquisition.
pub(crate) struct DecodedState {
    pub version: u64,
    /// Native documents always carry both the ordinary and stage graphs.
    pub functions: Option<(
        zipzi_core::state::FunctionData,
        zipzi_core::function::FunctionGraph,
    )>,
    pub model: OwnedDocument,
    pub images: Vec<zipzi_core::ImageAsset>,
    pub migration: Option<LegacyMigration>,
}
pub(crate) fn decode_state(text: &str) -> Result<DecodedState, Status> {
    let version = super::decode::document_version(text)?;
    let decoded = match version {
        super::CURRENT_DOCUMENT_VERSION => super::functions::decode(text),
        22 => super::legacy_layout::decode::<super::v22::V22Motion>(text),
        23..=38 => super::legacy_layout::decode::<super::legacy_motion::Clip>(text),
        39 | 41..=42 => decode_wire(
            serde_json::from_str::<ProjectWire<DocumentWire<super::legacy_motion::Clip>>>(text)
                .map_err(|e| Status::error("INVALID_PROJECT", e.to_string()))?,
        ),
        43..=super::LAST_LEGACY_DOCUMENT_VERSION => decode_wire(
            serde_json::from_str::<ProjectWire>(text)
                .map_err(|e| Status::error("INVALID_PROJECT", e.to_string()))?,
        ),
        _ => Err(Status::error(
            "UNSUPPORTED_VERSION",
            "Unsupported project document version",
        )),
    }?;
    if version <= super::LAST_LEGACY_DOCUMENT_VERSION
        && (decoded.model.editor_state.breath_preset.is_some()
            || decoded.model.editor_state.blink_timing.is_some())
    {
        return Err(Status::error(
            "PROJECT_VERSION_REQUIRED",
            "Interactive presets require a Function document",
        ));
    }
    Ok(decoded)
}

pub(super) fn decode_wire<
    M: TryInto<MotionClip, Error: std::fmt::Display>,
    G: Into<MeshWire>,
    B: Into<BlendShapeBindingWire>,
>(
    wire: ProjectWire<DocumentWire<M, G, B>>,
) -> Result<DecodedState, Status> {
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
    if version < 38
        && (wire
            .document
            .skeletal
            .slots
            .iter()
            .any(|s| !s.members.is_empty())
            || legacy_rig
                .is_some_and(|rig| rig.skeleton.slots.iter().any(|s| !s.members.is_empty())))
    {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Slot members require document v38",
        ));
    }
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
    let (doc, display_info) = super::decode::admit_wire(wire)?;
    let mut rig = match doc.rig {
        Present::Present(value) => value,
        Present::Absent => None,
    };
    let mut input = OwnedDocument {
        id: doc.id,
        skeletal: zipzi_core::skeleton::SkeletalRecords {
            bones: doc.skeletal.bones,
            skins: doc.skeletal.skins,
            skin_settings: doc.skeletal.skin_settings,
            skeletal_constraints: doc.skeletal.skeletal_constraints,
            slots: vec![],
        },
        setup: zipzi_core::ModelSetup {
            export: doc.export_settings,
            source_canvas: doc.source_canvas,
        },
        parts: doc.parts,
        parameters: doc.parameters,
        draw_order_groups: doc.draw_order_groups,
        hierarchy_order: doc.hierarchy_order,
        display_info,
        editor_state: match doc.editor_state {
            Present::Present(value) => value,
            Present::Absent => Default::default(),
        },
        expressions: doc
            .expressions
            .into_iter()
            .map(|payload| super::motion_tracks::decode_expression(payload, version))
            .collect::<Result<_, _>>()?,
        motions: doc
            .motions
            .into_iter()
            .map(|motion| {
                motion
                    .try_into()
                    .map_err(|e| Status::error("INVALID_PROJECT", e.to_string()))
            })
            .collect::<Result<_, _>>()?,
        motion_groups: doc.motion_groups,
        motion_roots: doc.motion_roots,
        pose: doc.pose.map(Arc::new),
        physics: doc.physics.map(Arc::new),
        missing_attachments: doc.missing_attachments,
        package_attachments: doc.package_attachments,
        model3_settings: serde_json::from_value(doc.model3_settings)
            .map_err(|e| Status::error("INVALID_PROJECT", e.to_string()))?,
        ..Default::default()
    };
    for m in doc.meshes {
        let m = m.into();
        if version < 33 && m.skinning.is_some() {
            return Err(Status::error(
                "INVALID_PROJECT",
                "Mesh skinning requires document v33",
            ));
        }
        input
            .meshes
            .push(super::decode::mesh_from_wire(m, version)?);
    }
    input.skeletal.slots = super::sequence::decode(doc.skeletal.slots, &mut input.meshes)?;
    // Legacy UVs measured V from the bottom. Reflect only texture coordinates,
    // after slot sequences have been attached. Faces retain their model winding.
    for mesh in &mut input.meshes {
        for uv in mesh.uvs.iter_mut().chain(
            mesh.sequence
                .iter_mut()
                .flat_map(|s| &mut s.frames)
                .flat_map(|f| &mut f.uvs),
        ) {
            uv.y = 1. - uv.y;
        }
        if let Some(meshing) = &mut mesh.meshing {
            // Preserve the canonical first ID and positive signed UV area.
            if let Some((_, rest)) = meshing.boundary.split_first_mut() {
                rest.reverse();
            }
        }
    }
    if version < 48 {
        let slots = rig
            .as_ref()
            .map_or(&input.skeletal.slots, |rig| &rig.skeleton.slots);
        let has_dark_slot = slots.iter().any(|slot| slot.dark_color.is_some());
        let has_dark_track = input
            .motions
            .iter()
            .chain(input.expressions.iter().filter_map(|e| e.source_scene()))
            .filter_map(|motion| motion.skeletal.as_ref())
            .flat_map(|s| &s.channels.scalars)
            .chain(
                rig.iter()
                    .flat_map(|r| r.clips.values())
                    .flat_map(|c| &c.scalars),
            )
            .any(|track| {
                matches!(
                    track.channel,
                    zipzi_core::skeleton::Channel::SlotDarkRed
                        | zipzi_core::skeleton::Channel::SlotDarkGreen
                        | zipzi_core::skeleton::Channel::SlotDarkBlue
                )
            });
        if has_dark_slot || has_dark_track {
            return Err(Status::error(
                "INVALID_RIG",
                "Slot dark tint requires document v48",
            ));
        }
    }
    if version < 47
        && input
            .editor_state
            .objects
            .values()
            .any(|state| state.display_color.is_some())
    {
        return Err(Status::error(
            "INVALID_EDITOR_STATE",
            "Object display colors require document v47",
        ));
    }
    if version < 43 {
        let slots = rig
            .as_ref()
            .map_or(&input.skeletal.slots, |rig| &rig.skeleton.slots);
        if slots
            .iter()
            .any(|slot| input.editor_state.objects.contains_key(&slot.id))
        {
            return Err(Status::error(
                "INVALID_EDITOR_STATE",
                "Slot editor state requires document v43",
            ));
        }
    }
    if version < 44 {
        let bone_ids: std::collections::HashSet<_> = input
            .skeletal
            .bones
            .iter()
            .map(|r| r.bone.id.as_str())
            .chain(
                rig.iter()
                    .flat_map(|r| r.skeleton.bones.iter().map(|b| b.id.as_str())),
            )
            .collect();
        if !input.hierarchy_order.skeleton.is_empty()
            || input
                .hierarchy_order
                .organization
                .iter()
                .chain(&input.hierarchy_order.deformation)
                .any(|id| bone_ids.contains(id.as_str()))
        {
            return Err(Status::error(
                "INVALID_PROJECT",
                "Skeletal sibling ranks require document v44",
            ));
        }
    }
    if version < 37 {
        let slots = match &mut rig {
            Some(rig) => &mut rig.skeleton.slots,
            None => &mut input.skeletal.slots,
        };
        for (rank, slot) in slots.iter_mut().enumerate() {
            slot.draw_order = rank as i32;
        }
        let slot_count = slots.len();
        let legacy = rig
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
    if version >= 28 && rig.as_ref().is_some_and(|rig| !rig.clips.is_empty()) {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Skeletal channels must belong to a motion in document v28",
        ));
    }
    let motions = input
        .motions
        .iter()
        .filter_map(|clip| clip.skeletal.as_ref());
    if version < 42 {
        let has_mesh_orders = |motion: &zipzi_core::skeleton::SkeletalMotion| {
            motion
                .channels
                .draw_order
                .keys
                .iter()
                .any(|k| !k.mesh_values.is_empty())
        };
        if !input.hierarchy_order.mesh_bone_owners.is_empty()
            || motions.clone().any(has_mesh_orders)
            || rig
                .iter()
                .flat_map(|rig| rig.clips.values())
                .flat_map(|clip| &clip.draw_order)
                .any(|key| !key.mesh_values.is_empty())
            || input
                .expressions
                .iter()
                .filter_map(|e| e.source_scene())
                .any(|scene| scene.skeletal.as_ref().is_some_and(has_mesh_orders))
        {
            return Err(Status::error(
                "INVALID_PROJECT",
                "Mesh draw-order targets and bone-tree owners require document v42",
            ));
        }
    }
    if version < 41 && contains_spine_bezier(&input, rig.as_ref()) {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Spine Bezier controls require document v41",
        ));
    }
    if version < 38
        && motions
            .clone()
            .any(|m| !m.channels.source_deforms.is_empty())
    {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Geometry source deforms require document v38",
        ));
    }
    if version < 33 {
        let keys = motions
            .clone()
            .flat_map(|motion| motion.channels.deforms.values())
            .flat_map(|track| track.keys.iter());
        let legacy_keys = rig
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
        if version < 32 && rig.is_none() {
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
    let bones: std::collections::HashSet<_> = rig
        .iter()
        .flat_map(|rig| rig.skeleton.bones.iter().map(|b| b.id.as_str()))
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
    input.assets = asset_records(&doc.assets)?;
    for b in doc.bindings {
        let axes: Vec<_> = b.axes.into_iter().map(BindingAxis::from).collect();
        let layout = zipzi_core::function::GridLayout::new(&axes);
        if layout.row_count()? != b.keyforms.len() {
            return Err(Status::error("INCOMPLETE_KEYFORMS", &b.id));
        }
        let mut rows: Vec<_> = (0..b.keyforms.len()).map(|_| None).collect();
        for f in b.keyforms {
            let slot = layout
                .column_slot(&f.samples)
                .ok_or_else(|| Status::error("INVALID_KEY_COMBINATION", &b.id))?;
            if rows[slot].replace(f).is_some() {
                return Err(Status::error("DUPLICATE_KEYFORM", &b.id));
            }
        }
        let columns = rows
            .into_iter()
            .flatten()
            .map(|f| {
                (
                    f.positions
                        .into_iter()
                        .map(|p| Vec2::new(p[0], p[1]))
                        .collect(),
                    f.appearance.map(Appearance::from).unwrap_or_default(),
                    f.draw_order,
                )
            })
            .collect();
        input.bindings.push(MeshBinding {
            id: b.id,
            mesh_id: b.mesh_id,
            axes,
            columns,
        });
    }

    for sb in doc.scene_bindings {
        let axes = sb.axes.into_iter().map(BindingAxis::from).collect();
        let bone = rig
            .as_ref()
            .is_some_and(|rig| rig.skeleton.bone(&sb.target_id).is_some())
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
        let b = b.into();
        let valid = zipzi_core::document::valid_uuid;
        let (target_kind, invalid) = match &b.keyforms {
            DeltaKeyformsWire::Mesh(f) => (
                BlendShapeTargetKind::Mesh,
                f.iter().any(|f| !valid(&f.sample_id)),
            ),
            DeltaKeyformsWire::Warp(f) => (
                BlendShapeTargetKind::Warp,
                f.iter().any(|f| !valid(&f.sample_id)),
            ),
            DeltaKeyformsWire::Rotation(f) => (
                BlendShapeTargetKind::Rotation,
                f.iter().any(|f| !valid(&f.sample_id)),
            ),
            DeltaKeyformsWire::Part(f) => (
                BlendShapeTargetKind::Part,
                f.iter().any(|f| !valid(&f.sample_id)),
            ),
            DeltaKeyformsWire::Glue(f) => (
                BlendShapeTargetKind::Glue,
                f.iter().any(|f| !valid(&f.sample_id)),
            ),
            DeltaKeyformsWire::Offscreen(f) => (
                BlendShapeTargetKind::Offscreen,
                f.iter().any(|f| !valid(&f.sample_id)),
            ),
        };
        if invalid {
            return Err(Status::error(
                "INVALID_SAMPLE_REFERENCE",
                "Native delta sample identity is required",
            ));
        }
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
            constraint_mix: Default::default(),
            id: b.id,
            target_id: b.target_id,
            target_kind,
            key_table_id: b.key_table_id,
            constraint_ids: b.constraint_ids,
            keyforms,
        });
    }

    let migration = rig
        .map(|rig| legacy_skeleton::migrate(rig, &mut input))
        .transpose()?;
    Ok(DecodedState {
        version,
        functions: None,
        model: input,
        images: doc.assets,
        migration,
    })
}

fn contains_spine_bezier(input: &OwnedDocument, rig: Option<&LegacyRig>) -> bool {
    let legacy = rig.iter().flat_map(|rig| rig.clips.values());
    let mut legacy_curves = legacy
        .clone()
        .flat_map(|clip| clip.scalars.iter().map(|t| &t.curve))
        .chain(legacy.flat_map(|clip| {
            clip.deforms
                .values()
                .flatten()
                .filter_map(|key| key.interpolation.as_ref())
        }));
    let has_controls = |curve: &zipzi_core::skeleton::ScalarCurve| {
        curve.segments.iter().any(|s| s.spine_bezier.is_some())
    };
    let has_motion_controls = |motion: &zipzi_core::skeleton::SkeletalMotion| {
        let channels = &motion.channels;
        channels
            .scalars
            .iter()
            .map(|t| &t.curve)
            .chain(
                channels
                    .deforms
                    .values()
                    .chain(channels.source_deforms.values())
                    .flat_map(|t| t.keys.iter().filter_map(|k| k.interpolation.as_ref())),
            )
            .any(has_controls)
    };
    input
        .motions
        .iter()
        .filter_map(|clip| clip.skeletal.as_ref())
        .any(has_motion_controls)
        || legacy_curves.any(has_controls)
        || input
            .expressions
            .iter()
            .filter_map(|expression| expression.source_scene())
            .any(|scene| scene.skeletal.as_ref().is_some_and(has_motion_controls))
}

pub(super) fn asset_records(images: &[zipzi_core::ImageAsset]) -> Result<Vec<AssetRecord>, Status> {
    let mut records = Vec::with_capacity(images.len());
    for asset in images {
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
        records.push(AssetRecord {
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
    Ok(records)
}
