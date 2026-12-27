//! Ordinary property samples. The host selects a table once per call, then
//! passes the same selection to all its output columns and its range gate.
use crate::grid::{self, Selection};
use std::collections::BTreeMap;
use zipzi_contract::{
    document::MeshAppearanceChannel as Color,
    function::{Column, MixMode, ShapeSamples, APPEARANCE_PORTS, WARP_POINTS},
    model::{Appearance, DeltaBoneKeyform, Status, Vec2},
    skeleton::{Bone, BoneChannel as Channel, BoneLocal},
};

#[derive(Clone, Copy, Debug)]
pub struct ShapeColumns<'a> {
    pub domain: bool,
    pub ports: &'a BTreeMap<String, String>,
    pub outputs: &'a BTreeMap<String, Column>,
}

impl<'a> From<&'a ShapeSamples> for ShapeColumns<'a> {
    fn from(samples: &'a ShapeSamples) -> Self {
        Self {
            domain: samples.domain,
            ports: &samples.ports,
            outputs: &samples.outputs,
        }
    }
}

impl<'a> ShapeColumns<'a> {
    pub fn enabled(&self, s: &Selection) -> bool {
        !self.domain || s.enabled
    }
    pub fn column(&self, name: &str) -> Option<&'a Column> {
        self.outputs.get(self.ports.get(name)?)
    }
    /// Exact cells retain their authored pivot. Between samples, accumulate
    /// in the same arithmetic as the lattice geometry boundary.
    pub fn sample_bone(&self, s: &Selection, local: &mut BoneLocal) -> Result<(), Status> {
        if s.indices.is_empty() {
            return Ok(());
        }
        for ch in Channel::ALL {
            let Some(column) = self.column(ch.port()) else {
                continue;
            };
            if let (Column::Coordinate { values }, [i], [1.]) =
                (column, s.indices.as_slice(), s.weights.as_slice())
            {
                match ch {
                    Channel::X => local.x = values[*i],
                    Channel::Y => local.y = values[*i],
                    _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", ch.port())),
                }
                continue;
            }
            let v = match column {
                Column::Coordinate { values } if matches!(ch, Channel::X | Channel::Y) => s
                    .indices
                    .iter()
                    .zip(&s.weights)
                    .fold(0., |acc, (&i, &w)| acc + values[i] as f32 * w),
                Column::Scalar { values, unit } if !ch.discrete() && *unit == ch.unit() => {
                    grid::scalar_cell(s, values, false)
                }
                Column::Reflection { values } if ch.discrete() => f32::from(values[s.indices[0]]),
                _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", ch.port())),
            };
            ch.set(local, v);
        }
        if !local.is_finite() {
            return Err(Status::error(
                "INVALID_BONE_POSE",
                "Non-finite sampled pose",
            ));
        }
        Ok(())
    }
    pub fn sample_warp(
        &self,
        s: &Selection,
        points: &mut Vec<Vec2>,
        appearance: &mut Appearance,
    ) -> Result<(), Status> {
        if s.indices.is_empty() {
            return Ok(());
        }
        if let Some(Column::WarpPoints { values, .. }) = self.column(WARP_POINTS) {
            grid::blend_positions(s, |i| &values[i].positions, points)?;
        }
        self.sample_appearance(s, appearance);
        Ok(())
    }

    pub fn sample_appearance(&self, s: &Selection, appearance: &mut Appearance) {
        if s.indices.is_empty() {
            return;
        }
        for ch in Color::ALL {
            if let Some(Column::Scalar { values, .. }) = self.column(APPEARANCE_PORTS[ch as usize])
            {
                ch.set(appearance, grid::scalar_cell(s, values, false));
            }
        }
    }
}

/// Apply signed local deltas in binding order. In particular the scale delta
/// is additive, even though the direct scale animation channels multiply.
pub fn apply_bone_deltas<'a>(
    bone: &Bone,
    local: &mut BoneLocal,
    bindings: impl Iterator<Item = (&'a [DeltaBoneKeyform], &'a [(usize, f32)])>,
) {
    let mut present = false;
    for (rows, selection) in bindings {
        present = true;
        for &(i, w) in selection {
            let Some(row) = rows.get(i) else { continue };
            let apply = |v, d| MixMode::Additive.apply(v, d, w);
            if let Some(origin) = row.origin {
                local.x = f64::from(apply(local.x as f32, origin.x));
                local.y = f64::from(apply(local.y as f32, origin.y));
            }
            if let Some(angle) = row.angle {
                local.rotation = apply(local.rotation, angle);
            }
            if let Some(scale) = row.scale {
                local.scale_x = apply(local.scale_x, scale);
                local.scale_y = apply(local.scale_y, scale);
            }
            grid::add_delta(
                &mut local.appearance,
                row.opacity,
                row.multiply,
                row.screen,
                w,
            );
        }
    }
    if present {
        clamp_uniform(bone, local);
        grid::clamp_blend(&mut local.appearance);
    }
}

/// The direct layer inherits the angular and uniform-scale limits of
/// direction bones. Keep untouched ordinary samples (including zero) intact.
/// Matrix-inheriting bones retain the native signed-scale contract.
pub fn finish_direct(bone: &Bone, local: &mut BoneLocal) {
    if bone.inherit == zipzi_contract::skeleton::Inherit::Direction {
        clamp_uniform(bone, local);
    }
    grid::clamp_blend(&mut local.appearance);
}

fn clamp_uniform(bone: &Bone, local: &mut BoneLocal) {
    local.rotation = local.rotation.clamp(-3600., 3600.);
    let (lo, hi) = bone.scale_bounds();
    local.scale_x = local.scale_x.clamp(lo, hi);
    local.scale_y = local.scale_y.clamp(lo, hi);
}

/// Geometry edges alone carry appearance and enablement. A Part can be
/// purely organizational for native rigs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Branch {
    pub enabled: bool,
    pub appearance: Appearance,
    pub scale: f32,
}

impl Default for Branch {
    fn default() -> Self {
        Self {
            enabled: true,
            appearance: Default::default(),
            scale: 1.,
        }
    }
}
impl Branch {
    pub fn bone(
        bone: &Bone,
        local: BoneLocal,
        part_enabled: bool,
        in_domain: bool,
        world: crate::BoneWorld,
        parent: Self,
    ) -> Self {
        let mut appearance = local.appearance;
        grid::inherit_appearance(&mut appearance, &parent.appearance);
        Self {
            enabled: bone.enabled
                && in_domain
                && parent.enabled
                && (!bone.part_visibility || part_enabled),
            appearance,
            scale: world.uniform_scale(),
        }
    }
}

use zipzi_contract::{
    document::MeshAppearanceChannel,
    function::{PropertyKey, Unit},
    model::SpaceParentId,
    skeleton::BoneChannel,
};
pub fn validate_shape_column(
    key: &PropertyKey,
    column: &Column,
    warp_size: Option<(u32, u32)>,
) -> Result<(), Status> {
    let invalid = || Status::error("INCOMPATIBLE_FUNCTION_TARGET", format!("{key:?}"));
    let color = match (key, column) {
        (
            PropertyKey::Bone {
                channel: BoneChannel::X | BoneChannel::Y,
                ..
            },
            Column::Coordinate { .. },
        ) => return Ok(()),
        (PropertyKey::Bone { channel, .. }, Column::Reflection { .. }) if channel.discrete() => {
            return Ok(())
        }
        (PropertyKey::Bone { channel, .. }, Column::Scalar { unit, .. })
            if !matches!(channel, BoneChannel::X | BoneChannel::Y)
                && !channel.discrete()
                && *unit == channel.unit() =>
        {
            channel.appearance()
        }
        (
            PropertyKey::WarpAppearance { channel, .. },
            Column::Scalar {
                unit: Unit::Ratio, ..
            },
        ) => Some(*channel),
        (PropertyKey::WarpPoints { .. }, Column::WarpPoints { rows, columns, .. }) => {
            if warp_size != Some((*rows, *columns)) {
                return Err(Status::error(
                    "INCOMPATIBLE_WARP_LAYOUT",
                    key.object().unwrap(),
                ));
            }
            return Ok(());
        }
        _ => return Err(invalid()),
    };
    if let (Some(ch), Column::Scalar { values, .. }) = (color, column) {
        if values
            .iter()
            .any(|&v| v < 0. || (ch != MeshAppearanceChannel::Opacity && v > 1.))
        {
            return Err(Status::error("INVALID_APPEARANCE", format!("{key:?}")));
        }
    }
    Ok(())
}

pub fn validate_shape_samples(
    id: &str,
    samples: &ShapeSamples,
    warp_size: Option<(u32, u32)>,
) -> Result<(), Status> {
    if samples.target.as_str().is_empty()
        || (matches!(samples.target, SpaceParentId::Warp(_)) != warp_size.is_some())
        || (samples.ports.is_empty() && !samples.domain)
    {
        return Err(Status::error("INVALID_SHAPE_TARGET", id));
    }
    for (field, port) in &samples.ports {
        let key = samples
            .property(field)
            .ok_or_else(|| Status::error("INVALID_SHAPE_PROPERTY", field))?;
        let column = samples
            .outputs
            .get(port)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", port))?;
        validate_shape_column(&key, column, warp_size)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BoneWorld;
    use zipzi_contract::function::{ShapeValue, WarpShape};
    fn select(t: f32) -> Selection {
        let mut result = Selection::default();
        grid::select_grid(std::iter::once((&[0., 1.][..], t, 1e-6)), &mut result);
        result
    }
    #[test]
    fn absolute_columns_are_local_and_discrete_switches_follow_the_first_cell() {
        let poses = [
            BoneLocal {
                x: 10.,
                y: 4.,
                scale_x: -1.,
                scale_y: -1.,
                rotation: -720.,
                reflect_x: true,
                appearance: Appearance {
                    opacity: 0.,
                    ..Default::default()
                },
                ..Default::default()
            },
            BoneLocal {
                x: 20.,
                y: 8.,
                scale_x: 1.,
                scale_y: 1.,
                rotation: 720.,
                reflect_y: true,
                shear_x: 40.,
                shear_y: 45.,
                ..Default::default()
            },
        ];
        let table = ShapeSamples::bone("b".into(), true, &Channel::ALL, &poses);
        assert_eq!(table.ports.len(), 16);
        let cols = ShapeColumns::from(&table);
        let mut pose = BoneLocal::default();
        cols.sample_bone(&select(0.75), &mut pose).unwrap();
        assert!(pose.reflect_x && !pose.reflect_y);
        assert_eq!(
            (pose.x, pose.y, pose.rotation, pose.shear_x, pose.shear_y),
            (17.5, 7., 360., 30., 33.75)
        );
        cols.sample_bone(&select(0.5), &mut pose).unwrap();
        assert_eq!((pose.scale_x, pose.scale_y), (0., 0.));
        assert!(!cols.enabled(&select(2.)));
        let b = Bone::default();
        let root = Branch::bone(
            &b,
            pose,
            false,
            true,
            BoneWorld::skin_reference([0., 0., 1., 0., 0., 1.]),
            Branch::default(),
        );
        let child = Branch::bone(
            &b,
            pose,
            false,
            true,
            BoneWorld::skin_reference([0., 0., 1., 0., 0., 1.]),
            root,
        );
        assert_eq!(child.appearance.opacity, 0.25);
        assert!(child.enabled);
        let hidden = Branch::bone(
            &Bone {
                part_visibility: true,
                ..b
            },
            pose,
            false,
            true,
            BoneWorld::skin_reference([0., 0., 1., 0., 0., 1.]),
            root,
        );
        assert!(!hidden.enabled);
        let partial = ShapeSamples::bone("b".into(), false, &[Channel::X], &poses);
        ShapeColumns::from(&partial)
            .sample_bone(&select(1.), &mut pose)
            .unwrap();
        assert_eq!((pose.x, pose.y), (20., 6.));
        assert!(ShapeColumns::from(&partial).enabled(&select(2.)));
        let uniform = ShapeSamples::uniform_bone("b".into(), &poses);
        assert_eq!(uniform.ports["scale_x"], uniform.ports["scale_y"]);
        assert!(!uniform.outputs.contains_key("scale_y"));
    }
    #[test]
    fn opacity_does_not_touch_warp_points_or_controllers() {
        let mut samples = ShapeSamples::warp(
            "w".into(),
            1,
            1,
            [0., 1.].map(|t| {
                (
                    WarpShape {
                        positions: vec![Vec2::new(t, 0.); 4],
                        bezier: None,
                    },
                    Appearance {
                        opacity: t,
                        ..Default::default()
                    },
                )
            }),
        );
        let old = samples.clone();
        let key = samples.property("opacity").unwrap();
        samples
            .set(1, &key, ShapeValue::Scalar { value: 0.5 })
            .unwrap();
        assert!(std::sync::Arc::ptr_eq(
            &samples.lattices().unwrap()[1],
            &old.lattices().unwrap()[1]
        ));
        let mut points = Vec::new();
        let mut app = Appearance::default();
        ShapeColumns::from(&samples)
            .sample_warp(&select(0.5), &mut points, &mut app)
            .unwrap();
        assert_eq!(points, [Vec2::new(0.5, 0.); 4]);
        assert_eq!(app.opacity, 0.25);
        samples.ports.remove(WARP_POINTS);
        samples.outputs.remove(WARP_POINTS);
        ShapeColumns::from(&samples)
            .sample_warp(&select(1.), &mut points, &mut app)
            .unwrap();
        assert_eq!(points, [Vec2::new(0.5, 0.); 4]);
        assert_eq!(app.opacity, 0.5);
    }
    #[test]
    fn direct_limits_are_local_to_the_modified_direction_bone() {
        let local = BoneLocal {
            rotation: 7201.,
            scale_x: -1.,
            scale_y: 0.,
            ..Default::default()
        };
        let mut p = local;
        finish_direct(&Bone::default(), &mut p);
        assert_eq!(p, local);
        let bone = Bone {
            inherit: zipzi_contract::skeleton::Inherit::Direction,
            scale_unit: 5.,
            ..Default::default()
        };
        apply_bone_deltas(&bone, &mut p, std::iter::empty());
        assert_eq!(p, local);
        finish_direct(&bone, &mut p);
        assert_eq!(p.rotation, 3600.);
        assert_eq!(
            (p.scale_x, p.scale_y),
            (bone.scale_bounds().0, bone.scale_bounds().0)
        );
    }
    #[test]
    fn deltas_accumulate_before_clamping_and_motion_scale_remains_multiplicative() {
        let bone = Bone {
            scale_unit: 2.,
            ..Default::default()
        };
        let mut p = BoneLocal {
            scale_x: -1.,
            scale_y: 0.,
            rotation: 3700.,
            ..Default::default()
        };
        apply_bone_deltas(&bone, &mut p, std::iter::empty());
        assert_eq!((p.scale_x, p.scale_y, p.rotation), (-1., 0., 3700.));
        p.scale_x = 1.;
        p.scale_y = 1.;
        Channel::ScaleX.apply(&mut p, 3.);
        let deltas = [1., -1.].map(|v| DeltaBoneKeyform {
            opacity: Some(v),
            scale: Some(v * 500.),
            angle: Some(v * 500.),
            ..Default::default()
        });
        let sel = [(0, 1.)];
        apply_bone_deltas(
            &bone,
            &mut p,
            deltas.iter().map(|d| (std::slice::from_ref(d), &sel[..])),
        );
        assert_eq!(
            (p.scale_x, p.scale_y, p.rotation, p.appearance.opacity),
            (3., 1., 3600., 1.)
        );
        apply_bone_deltas(&bone, &mut p, std::iter::once((&deltas[1..], &sel[..])));
        assert_eq!(p.scale_x, 0.0002);
    }
    #[test]
    fn five_axes_use_three_tables_and_independent_sampling_preserves_intervals() {
        let forms = |n: usize| {
            (0..n)
                .map(|i| BoneLocal {
                    rotation: 5. * i as f32,
                    x: i as f64,
                    y: 2. * i as f64,
                    scale_x: i as f32 - 1.,
                    scale_y: i as f32 - 1.,
                    ..Default::default()
                })
                .collect::<Vec<_>>()
        };
        let angle = ShapeSamples::bone("b".into(), true, &[Channel::Rotation], &forms(9));
        let position = ShapeSamples::bone("b".into(), false, &[Channel::X, Channel::Y], &forms(9));
        let mut scale = ShapeSamples::bone("b".into(), false, &[Channel::ScaleX], &forms(3));
        scale.ports.insert("scale_y".into(), "scale_x".into());
        assert_eq!(angle.len() + position.len() + scale.len(), 21);
        let isolate = |field: &str| {
            let mut samples = ShapeSamples::empty(position.target.clone(), false);
            samples.insert(field, position.column(field).unwrap().clone());
            samples
        };
        let (x, y) = (isolate("x"), isolate("y"));
        let grid = |values: &[f32]| {
            let mut s = Selection::default();
            grid::select_grid(
                values.iter().map(|&v| (&[-1., 0., 1.][..], v, 1e-6)),
                &mut s,
            );
            s
        };
        for t in [-2., -1., -0.3, 0., 0.25, 0.5, 1., 1.5] {
            let (a, p, s) = (grid(&[t, 0.5]), grid(&[-0.25, t]), grid(&[-t]));
            let mut shared = BoneLocal::default();
            let mut separate = BoneLocal::default();
            for pose in [&mut shared, &mut separate] {
                ShapeColumns::from(&angle).sample_bone(&a, pose).unwrap();
                ShapeColumns::from(&scale).sample_bone(&s, pose).unwrap();
            }
            ShapeColumns::from(&position)
                .sample_bone(&p, &mut shared)
                .unwrap();
            ShapeColumns::from(&x)
                .sample_bone(&p, &mut separate)
                .unwrap();
            ShapeColumns::from(&y)
                .sample_bone(&p, &mut separate)
                .unwrap();
            assert_eq!(shared, separate);
            assert_eq!(shared.scale_x, shared.scale_y);
            assert_eq!(shared.y, 2. * shared.x);
            assert_eq!(ShapeColumns::from(&angle).enabled(&a), t.abs() <= 1.);
            assert!(ShapeColumns::from(&x).enabled(&p));
        }
    }
}
