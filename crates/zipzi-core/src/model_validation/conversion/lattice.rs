use super::*;
use crate::{Appearance, BindingSample, RotationPose, WarpBezier};

pub use zipzi_contract::document::GridOperation;

use super::grid_plan::{edit_axes, Change, GridEditPlan};
use crate::function::GridLayout;

pub(crate) struct BindingConversion {
    pub plan: GridEditPlan<BindingAxis>,
    pub cost: ConversionWork,
    pub guarantee: GridGuarantee,
}
pub(super) fn active(axes: &[BindingAxis]) -> impl Iterator<Item = &BindingAxis> {
    GridLayout::new(axes).active()
}

impl BindingConversion {
    pub(crate) fn convert<'a>(
        parameter: impl Fn(&str) -> Option<&'a Parameter>,
        old: &[BindingAxis],
        op: GridOperation,
        bytes_per_form: usize,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<Self, Status> {
        let mut axes = old.to_vec();
        let mut removed = None;
        let mut guarantee = GridGuarantee::PreservedOnDomain;
        let axis_index = |id: &str| {
            old.iter()
                .position(|a| a.id == id)
                .ok_or_else(|| Status::error("MISSING_AXIS", id))
        };
        let reduce = |a: &BindingAxis, policy: Option<AxisReduction>| -> Result<f32, Status> {
            let policy = policy.ok_or_else(|| Status::error("AXIS_REDUCTION_REQUIRED", &a.id))?;
            let value = match policy {
                AxisReduction::Slice(v) | AxisReduction::Resample(v) => v,
            };
            if !value.is_finite()
                || a.samples.first().is_none_or(|s| value < s.value)
                || a.samples.last().is_none_or(|s| value > s.value)
            {
                return Err(Status::error("OUTSIDE_GRID_DOMAIN", &a.id));
            }
            if matches!(policy, AxisReduction::Slice(_))
                && !a.samples.iter().any(|s| s.value == value)
            {
                return Err(Status::error("MISSING_SAMPLE", &a.id));
            }
            Ok(value)
        };
        match op {
            GridOperation::AddAxis { mut axis } => {
                identity::normalize_axes(std::slice::from_mut(&mut axis))?;
                axes.push(axis);
            }
            GridOperation::RemapParameter {
                axis_id,
                parameter_id,
                policy,
            } => {
                let i = axis_index(&axis_id)?;
                let previous = parameter(&axes[i].parameter_id)
                    .ok_or_else(|| Status::error("MISSING_PARAMETER", &axes[i].parameter_id))?;
                let next = parameter(&parameter_id)
                    .ok_or_else(|| Status::error("MISSING_PARAMETER", &parameter_id))?;
                if policy == ParameterRangePolicy::MapKeyValues {
                    for s in &mut axes[i].samples {
                        s.value = super::range::map_value(
                            s.value,
                            previous.minimum,
                            previous.maximum,
                            next.minimum,
                            next.maximum,
                        );
                    }
                }
                axes[i].parameter_id = parameter_id;
                guarantee = GridGuarantee::ParameterPlacementChanged;
            }
            GridOperation::SetParameter {
                axis_id,
                parameter_id,
                reduction,
            } => {
                let i = axis_index(&axis_id)?;
                if parameter_id.is_empty() && !axes[i].parameter_id.is_empty() {
                    let value = reduce(&axes[i], reduction)?;
                    removed = Some((axis_id.clone(), value));
                    guarantee = GridGuarantee::DimensionRemoved {
                        parameter_id: axes[i].parameter_id.clone(),
                        value,
                    };
                }
                if !axes[i].parameter_id.is_empty()
                    && !parameter_id.is_empty()
                    && axes[i].parameter_id != parameter_id
                {
                    guarantee = GridGuarantee::ParameterPlacementChanged;
                }
                axes[i].parameter_id = parameter_id;
                if !axes[i].parameter_id.is_empty() && axes[i].samples.is_empty() {
                    let p = parameter(&axes[i].parameter_id)
                        .ok_or_else(|| Status::error("MISSING_PARAMETER", &axes[i].parameter_id))?;
                    let mut keys = vec![p.minimum, p.default_value, p.maximum];
                    keys.dedup();
                    axes[i].samples = keys
                        .iter()
                        .map(|&value| BindingSample {
                            id: uuid::Uuid::new_v4().to_string(),
                            value,
                        })
                        .collect();
                    axes[i].keys = keys;
                }
            }
            GridOperation::RemoveAxis {
                axis_id,
                reduction,
                keep_pending,
            } => {
                let i = axis_index(&axis_id)?;
                if !axes[i].parameter_id.is_empty() {
                    let value = reduce(&axes[i], reduction)?;
                    removed = Some((axis_id, value));
                    guarantee = GridGuarantee::DimensionRemoved {
                        parameter_id: axes[i].parameter_id.clone(),
                        value,
                    };
                }
                if keep_pending {
                    axes[i].parameter_id.clear();
                } else {
                    axes.remove(i);
                }
            }
            shared => {
                guarantee = match edit_axes(&mut axes, shared)? {
                    Change::Reorder => GridGuarantee::PreservedOnDomain,
                    Change::Move => GridGuarantee::ParameterPlacementChanged,
                    Change::Insert(i, value) => GridGuarantee::InterpolantPreserved {
                        parameter_id: axes[i].parameter_id.clone(),
                        value,
                    },
                    Change::Delete(i, value) => GridGuarantee::SamplesRemoved {
                        parameter_id: axes[i].parameter_id.clone(),
                        value,
                    },
                };
            }
        }
        let mut ids = std::collections::HashSet::new();
        let mut parameters = std::collections::HashSet::new();
        if axes.len() > 16 {
            return Err(Status::error("INVALID_BINDING", "At most 16 axes"));
        }
        for a in &mut axes {
            if !ids.insert(a.id.clone()) {
                return Err(Status::error("DUPLICATE_AXIS", &a.id));
            }
            a.keys = a.samples.iter().map(|s| s.value).collect();
            if !a.parameter_id.is_empty() {
                let p = parameter(&a.parameter_id)
                    .ok_or_else(|| Status::error("MISSING_PARAMETER", &a.parameter_id))?;
                if p.kind != ParameterKind::Normal {
                    return Err(Status::error("INVALID_PARAMETER_KIND", &p.id));
                }
                if !parameters.insert(&p.id) {
                    return Err(Status::error("DUPLICATE_AXIS", &p.id));
                }
                check_keys(p, &a.keys)?;
            }
        }
        let (plan, cost) = GridEditPlan::ordinary(old, axes, removed, bytes_per_form, limits)?;
        control.checkpoint()?;
        Ok(Self {
            plan,
            cost,
            guarantee,
        })
    }
}

impl<A: crate::function::GridDimension> GridEditPlan<A> {
    pub(crate) fn mesh_forms<'a>(
        &self,
        form: impl Fn(usize) -> &'a MeshKeyform,
        fallback: f32,
        control: &ConversionControl,
    ) -> Result<Vec<MeshKeyform>, Status> {
        let mut forms = Vec::with_capacity(self.count);
        for (slot, source) in self.sources().enumerate() {
            let weights = source.weights();
            let w = weights.slice();
            control.checkpoint()?;
            let f = if w.len() == 1 {
                let old = form(w[0].0);
                MeshKeyform {
                    positions: old.positions.clone(),
                    appearance: old.appearance,
                    draw_order: old.draw_order,
                    ..Default::default()
                }
            } else {
                MeshKeyform {
                    positions: points(w, |i| form(i).positions.as_slice())?,
                    appearance: appearance(w, |i| form(i).appearance),
                    draw_order: if w.iter().all(|(i, _)| form(*i).draw_order.is_none()) {
                        None
                    } else {
                        Some(
                            w.iter()
                                .map(|(i, w)| form(*i).draw_order.unwrap_or(fallback) * w)
                                .sum(),
                        )
                    },
                    ..Default::default()
                }
            };
            forms.push(MeshKeyform {
                keys: vec![],
                samples: self.coordinates(slot),
                ..f
            });
        }
        Ok(forms)
    }
}
pub(super) fn appearance(
    weights: &[(usize, f32)],
    get: impl Fn(usize) -> Appearance,
) -> Appearance {
    let mut out = Appearance {
        opacity: 0.,
        multiply: [0.; 3],
        screen: [0.; 3],
    };
    for &(i, w) in weights {
        let a = get(i);
        out.opacity += a.opacity * w;
        for c in 0..3 {
            out.multiply[c] += a.multiply[c] * w;
            out.screen[c] += a.screen[c] * w;
        }
    }
    out
}
pub(crate) fn points<'a>(
    weights: &[(usize, f32)],
    get: impl Fn(usize) -> &'a [Vec2],
) -> Result<Vec<Vec2>, Status> {
    let mut out = vec![Vec2::default(); get(weights[0].0).len()];
    for &(i, w) in weights {
        let v = get(i);
        if v.len() != out.len() {
            return Err(Status::error("INVALID_LENGTH", "Shape dimensions differ"));
        }
        for (p, v) in out.iter_mut().zip(v) {
            p.x += v.x * w;
            p.y += v.y * w;
        }
    }
    crate::geometry::validate_positions(&out).into_result()?;
    Ok(out)
}
pub(super) fn rotation(
    weights: &[(usize, f32)],
    get: impl Fn(usize) -> RotationPose,
) -> Result<RotationPose, Status> {
    let first = get(weights[0].0);
    let mut out = RotationPose {
        origin: crate::PreciseVec2::default(),
        angle: 0.,
        scale: 0.,
        reflect_x: first.reflect_x,
        reflect_y: first.reflect_y,
    };
    for &(i, w) in weights {
        let p = get(i);
        if p.reflect_x != first.reflect_x || p.reflect_y != first.reflect_y {
            return Err(Status::error(
                "DISCRETE_ROTATION_NOT_REPRESENTABLE",
                "Reflection changes across the resampled segment",
            ));
        }
        out.origin.x += p.origin.x * f64::from(w);
        out.origin.y += p.origin.y * f64::from(w);
        out.angle += p.angle * w;
        out.scale += p.scale * w;
    }
    Ok(out)
}
pub(super) fn bezier<'a>(
    weights: &[(usize, f32)],
    get: impl Fn(usize) -> Option<&'a WarpBezier>,
) -> Result<Option<WarpBezier>, Status> {
    let Some(first) = get(weights[0].0) else {
        if weights.iter().any(|(i, _)| get(*i).is_some()) {
            return Err(Status::error(
                "BEZIER_NOT_REPRESENTABLE",
                "Mixed controller presence",
            ));
        }
        return Ok(None);
    };
    let mut out = first.clone();
    for n in &mut out.nodes {
        n.position = Vec2::default();
        n.handles.fill(Vec2::default());
    }
    for &(i, w) in weights {
        let b =
            get(i).ok_or_else(|| Status::error("BEZIER_NOT_REPRESENTABLE", "Mixed controllers"))?;
        if b.rows != out.rows || b.columns != out.columns || b.nodes.len() != out.nodes.len() {
            return Err(Status::error(
                "BEZIER_NOT_REPRESENTABLE",
                "Controller topology differs",
            ));
        }
        for (n, s) in out.nodes.iter_mut().zip(&b.nodes) {
            n.position.x += s.position.x * w;
            n.position.y += s.position.y * w;
            for (h, s) in n.handles.iter_mut().zip(s.handles) {
                h.x += s.x * w;
                h.y += s.y * w;
            }
        }
    }
    Ok(Some(out))
}
