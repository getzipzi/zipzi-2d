use super::*;
use crate::{BlendShapeTargetKind, DeltaKeyforms, WarpTransform};
use zipzi_core::WarpBezierEvaluation;
impl Model<'_> {
    pub(super) fn plan_warp_content(
        &self,
        plan: &mut ContentChanges,
        edit: SceneContentEdit,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        use SceneContentEdit as E;
        let owned_id = match &edit {
            E::WarpPoints { transform_id, .. }
            | E::WarpBezier { transform_id, .. }
            | E::WarpBezierControls { transform_id, .. }
            | E::WarpAuthoring { transform_id, .. }
            | E::WarpShape { transform_id, .. }
            | E::ResizeWarp { transform_id, .. } => transform_id.clone(),
            _ => unreachable!(),
        };
        let id = &owned_id;
        self.content_unlocked(id)?;
        let mut transform = self
            .get_transform(id)
            .ok_or_else(|| Status::error("MISSING_TRANSFORM", id))?
            .clone();
        let settings = transform.warp_authoring.clone().unwrap_or_default();
        if let E::WarpAuthoring { settings: next, .. } = &edit {
            if let Some(grid) = next
                .bezier_grid
                .filter(|grid| Some(*grid) != settings.bezier_grid)
            {
                grid.validate().into_result()?;
                let warp = &mut transform.warp;
                if let Some(controller) = &mut warp.bezier {
                    *controller = controller.resized(grid);
                    plan.report.resampled_shapes += 1;
                }
                if let Some(binding) = self.warp_binding(id) {
                    let mut changed = binding.clone();
                    for row in changed
                        .track
                        .properties_mut()
                        .unwrap()
                        .lattices_mut()
                        .unwrap()
                    {
                        control.check()?;
                        if row.bezier.is_none() {
                            continue;
                        }
                        let form = Arc::make_mut(row);
                        if let Some(controller) = &mut form.bezier {
                            *controller = controller.resized(grid);
                            plan.report.resampled_shapes += 1;
                        }
                    }
                    if &changed != binding {
                        self.content_unlocked(&binding.id)?;
                        plan.domain.affected.push(binding.id.clone());
                        plan.domain.delta.scene_bindings.push(changed);
                    }
                }
            }
            transform.warp_authoring =
                (*next != crate::WarpAuthoringSettings::default()).then(|| next.clone());
            plan.domain.affected.push(id.clone());
            plan.domain.delta.transforms.push(transform);
            return Ok(());
        }
        if let E::ResizeWarp { rows, columns, .. } = &edit {
            if let Some(skin) = &transform.warp_skinning {
                let w = &transform.warp;
                if (1..=64).contains(rows)
                    && (1..=64).contains(columns)
                    && (*rows, *columns) != (w.rows, w.columns)
                {
                    transform.warp_skinning =
                        Some(resample_binding(skin, w, *rows, *columns, control)?.into());
                }
            }
        }
        let warp = &mut transform.warp;
        plan.domain.affected.push(id.clone());
        match &edit {
            E::ResizeWarp {
                rows,
                columns,
                quad,
                ..
            } => {
                if *rows == 0 || *columns == 0 || *rows > 64 || *columns > 64 {
                    return Err(Status::error("INVALID_WARP_DIMENSIONS", id));
                }
                if (*rows, *columns, *quad) == (warp.rows, warp.columns, warp.quad) {
                    return Ok(());
                }
                let old = warp.clone();
                warp.points = resample(&old.points, &old, *rows, *columns, control)?;
                warp.rows = *rows;
                warp.columns = *columns;
                warp.quad = *quad;
                plan.report.resampled_shapes += 1;
                if let Some(b) = self.warp_binding(id) {
                    self.content_unlocked(&b.id)?;
                    let mut b = b.clone();
                    let table = b.track.properties_mut().unwrap();
                    let Some(crate::function::Column::WarpPoints {
                        rows: r,
                        columns: c,
                        values,
                    }) = table.column_mut(crate::function::WARP_POINTS)
                    else {
                        return Err(Status::error("WRONG_SHAPE_TARGET", id));
                    };
                    (*r, *c) = (*rows, *columns);
                    for f in Arc::make_mut(values) {
                        let f = Arc::make_mut(f);
                        f.positions = resample(&f.positions, &old, *rows, *columns, control)?;
                        plan.report.resampled_shapes += 1;
                    }
                    plan.domain.affected.push(b.id.clone());
                    plan.domain.delta.scene_bindings.push(b);
                }
                for b in self.iter_blend_bindings_for_target(id) {
                    self.content_unlocked(&b.id)?;
                    let mut b = b.clone();
                    let DeltaKeyforms::Warp(forms) = &mut b.keyforms else {
                        return Err(Status::error("WRONG_SHAPE_TARGET", id));
                    };
                    for f in forms {
                        f.points = resample(&f.points, &old, *rows, *columns, control)?;
                        plan.report.resampled_shapes += 1;
                    }
                    plan.domain.affected.push(b.id.clone());
                    plan.domain.delta.blends.push(b);
                }
                plan.report.losses.push("Warp resize samples each existing lattice at the new nodes; interpolation between nodes may change".into());
            }
            E::WarpPoints { target, .. }
            | E::WarpBezier { target, .. }
            | E::WarpBezierControls { target, .. }
            | E::WarpShape { target, .. } => match target {
                ShapeTarget::Base => edit_shape(
                    &mut warp.points,
                    &mut warp.bezier,
                    warp.rows,
                    warp.columns,
                    warp.quad,
                    &edit,
                    &settings,
                )?,
                ShapeTarget::Ordinary {
                    binding_id,
                    samples,
                } => {
                    self.content_unlocked(binding_id)?;
                    let mut b = self
                        .get_scene_binding(binding_id)
                        .filter(|b| b.target_id() == id)
                        .ok_or_else(|| Status::error("WRONG_SHAPE_TARGET", binding_id))?
                        .clone();
                    let shapes = b
                        .track
                        .properties_mut()
                        .and_then(|s| s.lattices_mut())
                        .ok_or_else(|| Status::error("WRONG_SHAPE_TARGET", binding_id))?;
                    let f = crate::function::GridLayout::new(&b.axes)
                        .column_slot(samples)
                        .and_then(|slot| shapes.get_mut(slot))
                        .map(Arc::make_mut)
                        .ok_or_else(|| Status::error("MISSING_KEYFORM", binding_id))?;
                    edit_shape(
                        &mut f.positions,
                        &mut f.bezier,
                        warp.rows,
                        warp.columns,
                        warp.quad,
                        &edit,
                        &settings,
                    )?;
                    plan.domain.affected.push(b.id.clone());
                    plan.domain.delta.scene_bindings.push(b);
                }
                ShapeTarget::Blend {
                    binding_id,
                    sample_id,
                } => {
                    if !matches!(edit, E::WarpPoints { .. }) {
                        return Err(Status::error("BLEND_HAS_NO_BEZIER_CONTROLLER", binding_id));
                    }
                    self.content_unlocked(binding_id)?;
                    let mut b = self
                        .get_blend_binding(binding_id)
                        .filter(|b| {
                            b.target_id == *id && b.target_kind == BlendShapeTargetKind::Warp
                        })
                        .ok_or_else(|| Status::error("WRONG_SHAPE_TARGET", binding_id))?
                        .clone();
                    let DeltaKeyforms::Warp(forms) = &mut b.keyforms else {
                        unreachable!()
                    };
                    let f = forms
                        .iter_mut()
                        .find(|f| f.sample_id == *sample_id)
                        .ok_or_else(|| Status::error("MISSING_KEYFORM", sample_id))?;
                    edit_shape(
                        &mut f.points,
                        &mut None,
                        warp.rows,
                        warp.columns,
                        warp.quad,
                        &edit,
                        &settings,
                    )?;
                    plan.domain.affected.push(b.id.clone());
                    plan.domain.delta.blends.push(b);
                }
            },
            _ => unreachable!(),
        }
        plan.domain.delta.transforms.push(transform);
        Ok(())
    }
}
fn edit_shape(
    points: &mut Vec<Vec2>,
    bezier: &mut Option<WarpBezier>,
    rows: u32,
    columns: u32,
    quad: bool,
    edit: &SceneContentEdit,
    settings: &crate::WarpAuthoringSettings,
) -> Result<(), Status> {
    match edit {
        SceneContentEdit::WarpPoints {
            updates,
            clear_bezier,
            ..
        } => {
            distinct(
                &updates
                    .iter()
                    .map(|p| (p.row, p.column))
                    .collect::<Vec<_>>(),
            )?;
            for p in updates {
                if p.row > rows || p.column > columns {
                    return Err(Status::error("INVALID_WARP_POINT", "Point outside lattice"));
                }
                if !p.point.x.is_finite() || !p.point.y.is_finite() {
                    return Err(Status::error("INVALID_POSITION", "Non-finite Warp point"));
                }
                let slot = (p.row * (columns + 1) + p.column) as usize;
                points[slot] = p.point;
            }
            if *clear_bezier {
                *bezier = None;
            }
        }
        SceneContentEdit::WarpBezier { controller, .. } => {
            if let Some(next) = controller {
                next.validate().into_result()?;
                if settings
                    .bezier_grid
                    .is_some_and(|g| (g.rows, g.columns) != (next.rows, next.columns))
                {
                    return Err(Status::error(
                        "INVALID_WARP_BEZIER",
                        "Use the Warp controller density setting to change all stored shapes",
                    ));
                }
                let old = bezier
                    .clone()
                    .unwrap_or_else(|| derived_controller(rows, columns, quad, points, settings));
                // apply_delta preserves imported lattice residuals, including
                // controllers whose resolution differs from the runtime grid.
                if next != &old {
                    *points = if settings.auto_reform {
                        next.lattice(rows, columns)
                    } else {
                        next.apply_delta(&old, rows, columns, points)
                    };
                }
            }
            *bezier = controller.clone();
        }
        SceneContentEdit::WarpBezierControls { updates, .. } => {
            let before = bezier
                .clone()
                .unwrap_or_else(|| derived_controller(rows, columns, quad, points, settings));
            let next = before.edit_controls(updates, settings.edit_mode)?;
            if next == before {
                return Ok(());
            }
            *points = if settings.auto_reform {
                next.lattice(rows, columns)
            } else {
                next.apply_delta(&before, rows, columns, points)
            };
            *bezier = Some(next);
        }
        SceneContentEdit::WarpShape { action, .. } => match action {
            crate::WarpShapeAction::ResetController => {
                let grid = settings.bezier_grid.or_else(|| {
                    bezier.as_ref().map(|b| crate::WarpBezierGrid {
                        rows: b.rows,
                        columns: b.columns,
                    })
                });
                *bezier = Some(grid.map_or_else(
                    || WarpBezier::from_lattice(rows, columns, quad, points),
                    |grid| WarpBezier::from_lattice_grid(rows, columns, quad, points, grid),
                ));
            }
            crate::WarpShapeAction::Reform => {
                let controller = bezier
                    .clone()
                    .unwrap_or_else(|| derived_controller(rows, columns, quad, points, settings));
                *points = controller.lattice(rows, columns);
                *bezier = Some(controller);
            }
        },
        _ => unreachable!(),
    }
    Ok(())
}
fn derived_controller(
    rows: u32,
    columns: u32,
    quad: bool,
    points: &[Vec2],
    settings: &crate::WarpAuthoringSettings,
) -> WarpBezier {
    settings.bezier_grid.map_or_else(
        || WarpBezier::from_lattice(rows, columns, quad, points),
        |grid| WarpBezier::from_lattice_grid(rows, columns, quad, points, grid),
    )
}
pub(crate) fn resample(
    points: &[Vec2],
    old: &WarpTransform,
    rows: u32,
    columns: u32,
    control: &ConversionControl,
) -> Result<Vec<Vec2>, Status> {
    let flat: Vec<_> = points.iter().flat_map(|p| [p.x, p.y]).collect();
    let mut out = Vec::with_capacity(((rows + 1) * (columns + 1)) as usize);
    for row in 0..=rows {
        control.check()?;
        for column in 0..=columns {
            let mut p = [0.; 2];
            crate::deformers::warp_points(
                old.rows as i32,
                old.columns as i32,
                old.quad,
                &flat,
                &[column as f32 / columns as f32, row as f32 / rows as f32],
                &mut p,
                1,
            );
            out.push(Vec2::new(p[0], p[1]));
        }
    }
    Ok(out)
}

// Mix weighted bind coordinates, not just weights. This preserves the old
// skinned surface at every new node for arbitrary affine bone poses.
fn resample_binding(
    s: &crate::WarpSkinning,
    old: &WarpTransform,
    rows: u32,
    columns: u32,
    control: &ConversionControl,
) -> Result<crate::WarpSkinning, Status> {
    use crate::skeleton::{BoneInfluence, MeshSkinInfluence, MeshSkinVertex, MeshSkinning};
    let mut vertices = Vec::new();
    for r in 0..=rows {
        for c in 0..=columns {
            control.check()?;
            let u = c as f64 * old.columns as f64 / columns as f64;
            let v = r as f64 * old.rows as f64 / rows as f64;
            let x = (u as u32).min(old.columns - 1);
            let y = (v as u32).min(old.rows - 1);
            let (a, b) = (u - x as f64, v - y as f64);
            let stride = old.columns + 1;
            let i = y * stride + x;
            let corners = [i, i + 1, i + stride, i + stride + 1];
            let weights = if old.quad {
                [(1. - a) * (1. - b), a * (1. - b), (1. - a) * b, a * b]
            } else if a + b <= 1. {
                [1. - a - b, a, b, 0.]
            } else {
                [0., 1. - b, 1. - a, a + b - 1.]
            };
            let vertex_id = vertices.len() as u32 + 1;
            if let Some(slot) = weights.iter().position(|w| *w == 1.) {
                let mut original = s.binding.vertices[corners[slot] as usize].clone();
                original.vertex_id = vertex_id;
                vertices.push(original);
                continue;
            }
            let mut sums = std::collections::BTreeMap::new();
            for (corner, k) in corners.into_iter().zip(weights) {
                if k <= 0. {
                    continue;
                }
                for entry in &s.binding.vertices[corner as usize].influences {
                    let p = &entry.bind;
                    let w = k * p.weight as f64;
                    // Keep dormant bind points paintable even when all contributing weights are zero.
                    let a = sums.entry(&p.bone_id).or_insert([0f64; 6]);
                    a[3] += k;
                    a[4] += k * p.local.x as f64;
                    a[5] += k * p.local.y as f64;
                    a[0] += w;
                    a[1] += w * p.local.x as f64;
                    a[2] += w * p.local.y as f64;
                }
            }
            let influences = sums
                .into_iter()
                .enumerate()
                .map(
                    |(j, (bone, [weight, x, y, support, sx, sy]))| MeshSkinInfluence {
                        id: j as u32 + 1,
                        bind: BoneInfluence {
                            bone_id: bone.clone(),
                            weight: weight as f32,
                            local: if weight > 0. {
                                Vec2::new((x / weight) as f32, (y / weight) as f32)
                            } else {
                                Vec2::new((sx / support) as f32, (sy / support) as f32)
                            },
                        },
                    },
                )
                .collect();
            vertices.push(MeshSkinVertex {
                vertex_id,
                influences,
            });
        }
    }
    Ok(crate::WarpSkinning {
        rows,
        columns,
        setup: resample(&s.setup, old, rows, columns, control)?,
        binding: MeshSkinning {
            reference: s.binding.reference,
            vertices: vertices.into(),
        },
    })
}
