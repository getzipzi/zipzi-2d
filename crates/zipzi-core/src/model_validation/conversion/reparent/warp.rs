//! Re-express a Warp's lattice and controllers without flattening its subtree.
use super::*;
use crate::{DeltaKeyforms, SceneBinding};

pub(super) struct WarpChange {
    pub transforms: Vec<Transform>,
    pub bones: Vec<crate::skeleton::Bone>,
    pub bindings: Vec<SceneBinding>,
    pub blends: Vec<crate::BlendShapeBinding>,
    pub magnitude: f64,
    pub error: f64,
    pub axes: usize,
}

impl Model<'_> {
    pub(super) fn convert_warp_parent(
        &self,
        id: &str,
        parent: &str,
        old: ParentMap,
        new: ParentMap,
        control: &ConversionControl,
    ) -> Result<WarpChange, Status> {
        let mut error = 0.;
        let mut magnitude = 1.0f64;
        let mut convert = |points: &mut [Vec2], delta: bool| -> Result<(), Status> {
            let old = ParentMap {
                origin: if delta {
                    PreciseVec2::default()
                } else {
                    old.origin
                },
                ..old
            };
            let new = ParentMap {
                origin: if delta {
                    PreciseVec2::default()
                } else {
                    new.origin
                },
                ..new
            };
            for chunk in points.chunks_mut(256) {
                control.checkpoint()?;
                for point in chunk {
                    let before_linear = ParentMap {
                        origin: PreciseVec2::default(),
                        ..old
                    }
                    .point(*point);
                    let world = old.point(*point);
                    *point = new.inverse(world)?;
                    let after_linear = ParentMap {
                        origin: PreciseVec2::default(),
                        ..new
                    }
                    .point(*point);
                    keep_children::measure_error(&mut error, world, new.point(*point))?;
                    for p in [world, before_linear, after_linear] {
                        magnitude = magnitude.max(f64::from(p.x).abs() + f64::from(p.y).abs());
                    }
                }
            }
            Ok(())
        };
        let mut change =
            self.convert_warp_channels(id, parent, old.basis == new.basis, &mut convert)?;
        change.error = error;
        change.magnitude = magnitude;
        self.compensate_warp_bone_scale(id, old.scale, new.scale, &mut change, control)?;
        Ok(change)
    }

    pub(super) fn convert_warp_channels(
        &self,
        id: &str,
        parent: &str,
        same_basis: bool,
        convert: &mut impl FnMut(&mut [Vec2], bool) -> Result<(), Status>,
    ) -> Result<WarpChange, Status> {
        if !same_basis {
            for clip in self.motion_order() {
                let Some(motion) = &self.get_motion(clip).unwrap().skeletal else {
                    continue;
                };
                if let Some(t) = motion.channels.warps.get(id) {
                    return Err(Status::error("REPARENT_MOTION_SPACE",format!("{id} · WarpPoints: motion {clip}, track {} uses offsets in the previous parent space. Move the track or choose Keep Local Data.",t.id)));
                }
            }
        }
        let mut change = WarpChange {
            transforms: Vec::new(),
            bones: Vec::new(),
            bindings: Vec::new(),
            blends: Vec::new(),
            magnitude: 1.,
            error: 0.,
            axes: 0,
        };
        let mut transform = self.get_transform(id).unwrap().clone();
        let warp = &mut transform.warp;
        convert(&mut warp.points, false)?;
        keep_children::convert_controller(&mut warp.bezier, convert)?;
        transform.parent_id = self.resolve_space_parent(parent);
        self.validate_transform(&transform).into_result()?;
        change.transforms.push(transform);
        if let Some(binding) = self.warp_binding(id) {
            let mut binding = binding.clone();
            change.axes = binding
                .axes
                .iter()
                .filter(|a| !a.parameter_id.is_empty() && a.keys.len() > 1)
                .count();
            for row in binding
                .track
                .properties_mut()
                .unwrap()
                .lattices_mut()
                .unwrap()
            {
                let form = Arc::make_mut(row);
                convert(&mut form.positions, false)?;
                keep_children::convert_controller(&mut form.bezier, convert)?;
            }
            self.canonicalize_scene_binding(&mut binding)
                .into_result()?;
            change.bindings.push(binding);
        }
        for blend in self.blend_bindings_for_target(id) {
            let mut blend = blend.clone();
            if let DeltaKeyforms::Warp(forms) = &mut blend.keyforms {
                for form in forms {
                    convert(&mut form.points, true)?;
                }
            }
            self.validate_blend_binding(&blend).into_result()?;
            change.blends.push(blend);
        }
        Ok(change)
    }

    pub(super) fn compensate_warp_bone_scale(
        &self,
        id: &str,
        old_scale: f32,
        new_scale: f32,
        change: &mut WarpChange,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        // Restore the inherited scale once on each branch. Descendants
        // receive the compensated value from their first bone ancestor.
        if old_scale == new_scale {
            return Ok(());
        }
        for child in self.spatial_bone_ids() {
            control.checkpoint()?;
            let t = &self.content.bones.get(child).unwrap().bone;
            let mut ancestor = t.parent();
            while !ancestor.is_empty() && ancestor != id {
                let Some(t) = self.get_transform(ancestor) else {
                    break;
                };
                ancestor = t.parent();
            }
            if ancestor != id {
                continue;
            }
            let identity = ParentMap {
                warp: true,
                ..ParentMap::identity()
            };
            let converted = self.convert_bone_parent(
                child,
                t.parent(),
                ParentMap {
                    scale: old_scale,
                    ..identity
                },
                ParentMap {
                    scale: new_scale,
                    ..identity
                },
                control,
            )?;
            change.magnitude = change.magnitude.max(converted.magnitude);
            change.error = change.error.max(converted.error);
            change.axes = change.axes.max(converted.axes);
            change.bones.push(converted.bone);
            change.bindings.extend(converted.bindings);
            change.blends.extend(converted.blends);
        }
        Ok(())
    }
}
