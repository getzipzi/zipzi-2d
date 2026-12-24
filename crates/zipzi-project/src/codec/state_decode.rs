use std::sync::Arc;
use zipzi_core::document::MotionClipView;
use zipzi_core::state::{AssetContent, AssetRecord, OwnedDocument};
use zipzi_core::types::{
    Appearance, BindingAxis, BlendShapeBinding, BlendShapeConstraint, BlendShapeKeyTable,
    BlendShapeTargetKind, DeltaGlueKeyform, DeltaKeyforms, DeltaMeshKeyform, DeltaOffscreenKeyform,
    DeltaPartKeyform, DeltaRotationKeyform, DeltaWarpKeyform, Glue, GlueVertexPair, MeshBinding,
    Offscreen, OffscreenKeyform, SceneBinding, Status, TransformKind, Vec2,
};
use zipzi_core::{PartKeyform, RotationKeyform, SceneTrack, WarpKeyform};

use crate::resources::is_valid_asset_path;

use super::types::*;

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
}
pub(crate) fn decode_state(text: &str) -> Result<DecodedState, Status> {
    let version = super::decode::document_version(text)?;
    let decoded = match version {
        super::CURRENT_DOCUMENT_VERSION => super::functions::decode(text),
        22 => super::legacy_layout::decode::<super::v22::V22Motion>(text),
        23 | 24 => super::legacy_layout::decode::<super::legacy_motion::Clip>(text),
        47 | 48 => decode_wire(
            serde_json::from_str::<ProjectWire>(text)
                .map_err(|e| Status::error("INVALID_PROJECT", e.to_string()))?,
        ),
        _ => Err(Status::error(
            "UNSUPPORTED_VERSION",
            "Unsupported project document version",
        )),
    }?;
    if version != super::CURRENT_DOCUMENT_VERSION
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
    M: TryInto<MotionClipView, Error: std::fmt::Display>,
    G: Into<MeshWire>,
    B: Into<BlendShapeBindingWire>,
>(
    wire: ProjectWire<DocumentWire<M, G, B>>,
) -> Result<DecodedState, Status> {
    let version = wire.format_version;
    let grouped = version <= 24;
    if grouped && wire.document.skeletal != Default::default() {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Unexpected skeletal records",
        ));
    }
    let (doc, display_info) = super::decode::admit_wire(wire)?;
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
        if grouped && m.skinning.is_some() {
            return Err(Status::error(
                "INVALID_PROJECT",
                "Unexpected mesh skinning in grouped document",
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
    if version == 47 {
        let has_dark_slot = input
            .skeletal
            .slots
            .iter()
            .any(|slot| slot.dark_color.is_some());
        let has_dark_track = input
            .motions
            .iter()
            .chain(input.expressions.iter().filter_map(|e| e.source_scene()))
            .filter_map(|motion| motion.skeletal.as_ref())
            .flat_map(|s| &s.channels.scalars)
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
    if grouped
        && (!input.hierarchy_order.skeleton.is_empty()
            || !input.hierarchy_order.mesh_bone_owners.is_empty()
            || input
                .editor_state
                .objects
                .values()
                .any(|s| s.display_color.is_some())
            || input
                .motions
                .iter()
                .chain(input.expressions.iter().filter_map(|e| e.source_scene()))
                .any(|m| m.skeletal.is_some() || m.events.iter().any(|e| e.skeletal.is_some())))
    {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Unexpected skeletal or display data in grouped document",
        ));
    }
    for motion in input
        .motions
        .iter()
        .filter_map(|clip| clip.skeletal.as_ref())
    {
        if motion.channels.timeline_ids().any(str::is_empty) {
            return Err(Status::error(
                "INVALID_PROJECT",
                "Skeletal timeline IDs are required",
            ));
        }
    }
    for t in doc.transforms {
        input
            .transforms
            .push(super::decode::transform_from_wire(t, version)?);
    }
    let bones: std::collections::HashSet<_> = input
        .skeletal
        .bones
        .iter()
        .map(|record| record.bone.id.as_str())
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
        let bone = bones.contains(sb.target_id.as_str());
        if sb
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

    Ok(DecodedState {
        version,
        functions: None,
        model: input,
        images: doc.assets,
    })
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
