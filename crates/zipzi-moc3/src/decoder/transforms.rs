//! The global deformer index and the two per-kind indices are independent.
//! Resolve all three before using a parent, Mesh attachment or BlendShape.
use super::context::Moc3DecoderContext;
use super::helpers::{
    checked_reference, checked_window, parent_order, read_f32, read_i32, read_string, stable_id,
};
use crate::schema::section;
use zipzi_core::{
    skeleton::{Bone, BoneDisplay, BoneLocal, BoneRecord, Inherit, SkeletalRecords},
    PartId, SceneBinding, SceneTrack, ShapeSamples, SpaceParentId, Status, Transform, WarpShape,
    WarpTransform,
};

pub(super) type DecodedTransforms = (Vec<SceneBinding>, Vec<String>, Vec<String>);

impl Moc3DecoderContext<'_> {
    pub(super) fn decode_transforms(&mut self) -> Result<DecodedTransforms, Status> {
        let n = &self.inspection.counts;
        let offsets = &self.inspection.section_offsets;
        let bytes = self.bytes;
        let integer = |section: usize, i: usize| read_i32(bytes, offsets[section] as usize + i * 4);
        let scalar = |section: usize, i: usize| read_f32(bytes, offsets[section] as usize + i * 4);
        let mut parents = Vec::with_capacity(n.deformers as usize);
        let mut warps = vec![String::new(); n.warps as usize];
        let mut rotations = vec![String::new(); n.rotations as usize];
        for (d, target) in self.mapping.deformer_by_index.iter().enumerate() {
            parents.push(integer(section::DEFORMER_SRC_PARENT_DEFORMER_IDX, d)?);
            let index = integer(section::DEFORMER_SRC_LOCAL_IDX, d)? as usize;
            let table = match target {
                SpaceParentId::Warp(_) => &mut warps,
                SpaceParentId::Bone(_) => &mut rotations,
            };
            let slot = table.get_mut(index).ok_or_else(|| {
                Status::error(
                    "INDEX_OUT_OF_BOUNDS",
                    format!("deformer {d}: local index {index}"),
                )
            })?;
            if !slot.is_empty() {
                return Err(Status::error(
                    "DUPLICATE_DEFORMER_INDEX",
                    format!("deformer {d}: local index {index}"),
                ));
            }
            *slot = target.as_str().to_owned();
        }
        if warps.iter().chain(&rotations).any(String::is_empty) {
            return Err(Status::error(
                "MISSING_DEFORMER_INDEX",
                "Incomplete local deformer table",
            ));
        }
        let order = parent_order(&parents, "Deformer")?;
        let mut bindings = Vec::new();
        let mut rig = SkeletalRecords::default();
        let mut has_bone = vec![false; parents.len()];
        for d in order {
            let target = &self.mapping.deformer_by_index[d];
            let id = target.as_str().to_owned();
            let local = integer(section::DEFORMER_SRC_LOCAL_IDX, d)? as usize;
            let mut runtime_id = read_string(
                bytes,
                offsets[section::DEFORMER_SRC_ID] as usize + d * 64,
                64,
            );
            if runtime_id.is_empty() {
                runtime_id = format!("Deformer{d}");
            }
            let enabled = integer(section::DEFORMER_SRC_ENABLE, d)? != 0;
            let part = integer(section::DEFORMER_SRC_PARENT_PART_IDX, d)?;
            let part_id = if part == -1 {
                None
            } else {
                PartId::optional(
                    checked_reference(&self.mapping.part_by_index, part as usize, "deformer.part")?
                        .clone(),
                )
            };
            let parent_id = self.parent_space(parents[d])?;
            let inherited = parents[d] >= 0 && has_bone[parents[d] as usize];
            has_bone[d] = inherited || matches!(target, SpaceParentId::Bone(_));
            let axes = self.get_binding_axes(integer(section::DEFORMER_SRC_BINDING_IDX, d)?)?;
            let count = axes
                .iter()
                .try_fold(1usize, |n, a| n.checked_mul(a.keys.len()))
                .filter(|n| *n > 0)
                .ok_or_else(|| Status::error("INVALID_BINDING", &id))?;
            let setup = self.setup_selection(&axes)?;
            let group = match target {
                SpaceParentId::Warp(_) => {
                    let first = integer(section::WARP_SRC_KEYFORM_OFF, local)? as usize;
                    checked_window(first, count, n.warp_keyforms as usize, "warp.keyforms")?;
                    let rows = integer(section::WARP_SRC_ROW, local)? as u32;
                    let columns = integer(section::WARP_SRC_COL, local)? as u32;
                    if !(1..=1024).contains(&rows) || !(1..=1024).contains(&columns) {
                        return Err(Status::error("INVALID_WARP_GRID", &id));
                    }
                    let quad = self.inspection.version_number >= 2
                        && integer(section::WARP_SRC_QUAD_TRANSFORM, local)? != 0;
                    let size = ((rows + 1) * (columns + 1)) as usize;
                    let mut forms = Vec::with_capacity(count);
                    for k in 0..count {
                        let start = integer(section::WARP_KEY_SRC_KEY_POS_OFF, first + k)? as usize;
                        checked_window(start, size * 2, n.keyform_pos as usize, "warp.points")?;
                        let mut positions = Vec::with_capacity(size);
                        for i in 0..size {
                            let at = start + 2 * i;
                            positions.push(self.import_point(
                                parent_id.as_ref(),
                                scalar(section::KEY_POS_SRC_XY, at)?,
                                scalar(section::KEY_POS_SRC_XY, at + 1)?,
                            ));
                        }
                        let mut appearance =
                            self.get_colors(section::WARP_SRC_KEY_COLOR_OFF, local, k)?;
                        appearance.opacity = scalar(section::WARP_KEY_SRC_OPACITY, first + k)?;
                        forms.push((
                            WarpShape {
                                positions,
                                bezier: None,
                            },
                            appearance,
                        ));
                    }
                    let mut points = Vec::new();
                    zipzi_eval::grid::blend_positions(
                        &setup,
                        |i| &forms[i].0.positions,
                        &mut points,
                    )?;
                    self.doc.create_transform(Transform {
                        id: id.clone(),
                        name: runtime_id.clone(),
                        runtime_id,
                        part_id,
                        parent_id,
                        enabled,
                        appearance: zipzi_eval::grid::blend_appearance(&setup, |i| forms[i].1),
                        warp: WarpTransform {
                            rows,
                            columns,
                            quad,
                            points,
                            bezier: None,
                        },
                        ..Default::default()
                    })?;
                    (!axes.is_empty()).then(|| ShapeSamples::warp(id.clone(), rows, columns, forms))
                }
                SpaceParentId::Bone(_) => {
                    let first = integer(section::ROTATION_SRC_KEYFORM_OFF, local)? as usize;
                    checked_window(
                        first,
                        count,
                        n.rotation_keyforms as usize,
                        "rotation.keyforms",
                    )?;
                    let base_angle = self.import_base_angle(
                        parent_id.as_ref(),
                        scalar(section::ROTATION_SRC_BASE_ANGLE, local)?,
                    );
                    // Only the first bone on the branch carries PPU, across any number of Warps.
                    let scale_unit = if inherited {
                        1.
                    } else {
                        self.inspection.canvas.pixels_per_unit
                    };
                    let mut forms = Vec::with_capacity(count);
                    for k in 0..count {
                        let i = first + k;
                        let mut appearance =
                            self.get_colors(section::ROTATION_SRC_KEY_COLOR_OFF, local, k)?;
                        appearance.opacity = scalar(section::ROTATION_KEY_SRC_OPACITY, i)?;
                        let p = self.import_origin(
                            parent_id.as_ref(),
                            scalar(section::ROTATION_KEY_SRC_ORIGIN_X, i)?.into(),
                            scalar(section::ROTATION_KEY_SRC_ORIGIN_Y, i)?.into(),
                        );
                        let scale = scalar(section::ROTATION_KEY_SRC_SCALE, i)? * scale_unit;
                        forms.push(BoneLocal {
                            x: p.x,
                            y: p.y,
                            rotation: self
                                .import_angle(scalar(section::ROTATION_KEY_SRC_ANGLE, i)?),
                            scale_x: scale,
                            scale_y: scale,
                            appearance,
                            ..Default::default()
                        });
                    }
                    let mut local = BoneLocal {
                        appearance: zipzi_eval::grid::blend_appearance(&setup, |i| {
                            forms[i].appearance
                        }),
                        scale_x: 0.,
                        ..Default::default()
                    };
                    for (&i, &weight) in setup.indices.iter().zip(&setup.weights) {
                        local.x += forms[i].x * f64::from(weight);
                        local.y += forms[i].y * f64::from(weight);
                        local.rotation += forms[i].rotation * weight;
                        local.scale_x += forms[i].scale_x * weight;
                    }
                    local.scale_y = local.scale_x;
                    rig.bones.push(BoneRecord {
                        part_id,
                        skin_required: false,
                        // Cubism's handle points up at zero. Keep the authored
                        // axes unchanged for children, skinning and export.
                        display: Some(BoneDisplay {
                            icon_rotation: 90.,
                            ..Default::default()
                        }),
                        bone: Bone {
                            id: id.clone(),
                            name: runtime_id.clone(),
                            runtime_id,
                            parent_id,
                            enabled,
                            part_visibility: true,
                            scale_unit,
                            base_angle,
                            inherit: Inherit::Direction,
                            length: 0.,
                            setup: local,
                            ..Default::default()
                        },
                    });
                    (!axes.is_empty()).then(|| ShapeSamples::uniform_bone(id.clone(), &forms))
                }
            };
            if let Some(group) = group {
                bindings.push(SceneBinding {
                    id: stable_id(&self.doc_id, "deformer_binding", d, &id),
                    axes,
                    track: SceneTrack::Properties(group),
                });
            }
        }
        if !rig.bones.is_empty() {
            self.doc.admit_skeletal_records(rig)?;
        }
        Ok((bindings, warps, rotations))
    }
}
