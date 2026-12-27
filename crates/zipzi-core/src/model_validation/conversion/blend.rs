use super::deltas::{self, DeltaVector};
use super::*;
mod table;

pub use zipzi_contract::document::{BlendAuthoringEdit, BlendTableOperation};

#[derive(Debug, Clone, Default)]
pub(crate) struct Writes {
    pub(crate) tables: Vec<BlendShapeKeyTable>,
    pub(crate) constraints: Vec<BlendShapeConstraint>,
    pub(crate) bindings: Vec<BlendShapeBinding>,
    pub(crate) meshes: Vec<Mesh>,
    pub(crate) mesh_bindings: Vec<MeshBinding>,
    pub(crate) transforms: Vec<Transform>,
    pub(crate) bones: Vec<crate::skeleton::Bone>,
    pub(crate) scene_bindings: Vec<SceneBinding>,
    pub(crate) parts: Vec<Part>,
    pub(crate) glues: Vec<Glue>,
    pub(crate) offscreens: Vec<Offscreen>,
}
#[derive(Debug, Clone)]
pub struct BlendChanges {
    pub(crate) report: ConversionReport,
    pub(crate) writes: Writes,
    pub(crate) cost: ConversionWork,
}

impl Model<'_> {
    pub fn plan_blend_authoring_with_control(
        &self,
        edit: BlendAuthoringEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<BlendChanges, Status> {
        self.plan_blend_authoring_impl(edit, limits, control, true)
    }
    fn plan_blend_authoring_impl(
        &self,
        edit: BlendAuthoringEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
        check_locks: bool,
    ) -> Result<BlendChanges, Status> {
        control.checkpoint()?;
        let mut writes = Writes::default();
        let mut affected = Vec::new();
        let mut losses = Vec::new();
        let mut reconstructed = Vec::new();
        let mut cost = limits.check_conversion(1, 1024)?;
        match edit {
            BlendAuthoringEdit::CreateTable { mut table } => {
                if self.contains_id(&table.id) {
                    return Err(Status::error("DUPLICATE_ID", &table.id));
                }
                self.normalize_table(&mut table)?;
                cost = self.grid_cost_with_report(
                    &[table.id.clone()],
                    &[table.samples.len().max(1)],
                    4096,
                    limits,
                )?;
                self.validate_blend_key_table(&table).into_result()?;
                affected.push(table.id.clone());
                writes.tables.push(table);
            }
            BlendAuthoringEdit::CreateConstraint { mut constraint } => {
                if self.contains_id(&constraint.id) {
                    return Err(Status::error("DUPLICATE_ID", &constraint.id));
                }
                self.normalize_constraint(&mut constraint)?;
                cost = self.grid_cost_with_report(
                    &[constraint.id.clone()],
                    &[constraint.samples.len().max(1)],
                    4096,
                    limits,
                )?;
                self.validate_blend_constraint(&constraint).into_result()?;
                affected.push(constraint.id.clone());
                writes.constraints.push(constraint);
            }
            BlendAuthoringEdit::CreateBinding {
                id,
                target_id,
                target_kind,
                key_table_id,
            } => {
                if self.contains_id(&id) {
                    return Err(Status::error("DUPLICATE_ID", id));
                }
                if check_locks {
                    self.authoring_unlocked(&target_id)?;
                }
                let n = self.delta_width(target_kind, &target_id)?;
                let table = if key_table_id.is_empty() {
                    None
                } else {
                    Some(
                        self.get_blend_key_table(&key_table_id)
                            .ok_or_else(|| Status::error("MISSING_KEY_TABLE", &key_table_id))?,
                    )
                };
                cost = self.grid_cost_with_report(
                    &[id.clone(), target_id.clone()],
                    &[table.map_or(1, |t| t.samples.len().max(1))],
                    n * 4 + 4096,
                    limits,
                )?;
                let forms = table.map_or_else(Vec::new, |t| {
                    t.samples
                        .iter()
                        .map(|s| (s.id.clone(), DeltaVector::zero(n)))
                        .collect()
                });
                let b = BlendShapeBinding {
                    constraint_mix: Default::default(),
                    id,
                    target_id: target_id.clone(),
                    target_kind,
                    key_table_id,
                    constraint_ids: vec![],
                    keyforms: deltas::unpack(target_kind, forms),
                };
                self.validate_blend_binding(&b).into_result()?;
                affected.extend([b.id.clone(), target_id]);
                writes.bindings.push(b);
            }
            BlendAuthoringEdit::Constraint {
                id,
                parameter_id,
                samples,
            } => {
                let old = self
                    .get_blend_constraint(&id)
                    .ok_or_else(|| Status::error("MISSING_CONSTRAINT", &id))?;
                if check_locks {
                    self.authoring_unlocked(&id)?;
                }
                let mut c = old.clone();
                c.parameter_id = parameter_id;
                c.samples = samples;
                c.keys.clear();
                c.weights.clear();
                self.normalize_constraint(&mut c)?;
                self.validate_blend_constraint(&c).into_result()?;
                for b in self
                    .content
                    .blend_bindings
                    .values()
                    .filter(|b| b.constraint_ids.contains(&id))
                {
                    if check_locks {
                        self.authoring_unlocked(&b.id)?;
                    }
                    affected.extend([b.id.clone(), b.target_id.clone()]);
                }
                let mut report_sources = affected.clone();
                report_sources.push(id.clone());
                report_sources.sort();
                report_sources.dedup();
                cost = self.grid_cost_with_report(
                    &report_sources,
                    &[c.samples.len().max(1)],
                    4096,
                    limits,
                )?;
                affected.push(id);
                writes.constraints.push(c);
            }
            BlendAuthoringEdit::SetBindingTable {
                id,
                key_table_id,
                reset,
            } => {
                let mut b = self
                    .get_blend_binding(&id)
                    .ok_or_else(|| Status::error("MISSING_BINDING", &id))?
                    .clone();
                if check_locks {
                    self.authoring_unlocked(&id)?;
                }
                if b.key_table_id == key_table_id {
                    cost = self.conversion_report_cost(
                        &[b.id.clone(), b.target_id.clone()],
                        cost,
                        limits,
                    )?;
                }
                if b.key_table_id != key_table_id {
                    let target = if key_table_id.is_empty() {
                        None
                    } else {
                        Some(
                            self.get_blend_key_table(&key_table_id)
                                .ok_or_else(|| Status::error("MISSING_KEY_TABLE", &key_table_id))?,
                        )
                    };
                    let n = self.delta_width(b.target_kind, &b.target_id)?;
                    cost = self.grid_cost_with_report(
                        &[b.id.clone(), b.target_id.clone()],
                        &[target.map_or(1, |t| t.samples.len().max(1))],
                        n * 4 + 4096,
                        limits,
                    )?;
                    let old = self.get_blend_key_table(&b.key_table_id);
                    let compatible = old
                        .zip(target)
                        .is_some_and(|(a, b)| a.keys == b.keys && a.base_key_idx == b.base_key_idx);
                    if !reset && !b.keyforms.is_empty() && !compatible {
                        return Err(Status::error(
                            "BLEND_REMAP_REQUIRED",
                            "Accept an explicit reset or use a table conversion",
                        ));
                    }
                    if reset && !b.keyforms.is_empty() {
                        losses.push(format!("{id}: existing deltas are reset"));
                    }
                    b.keyforms = if compatible && !reset {
                        for (before, after) in
                            old.unwrap().samples.iter().zip(&target.unwrap().samples)
                        {
                            reconstructed.push(ConversionReconstruction {
                                destination: ConversionAddress {
                                    owner: b.id.clone(),
                                    element: ConversionElement::Keyform(vec![after.id.clone()]),
                                },
                                sources: vec![(
                                    ConversionAddress {
                                        owner: b.id.clone(),
                                        element: ConversionElement::Keyform(vec![before
                                            .id
                                            .clone()]),
                                    },
                                    1.,
                                )],
                            });
                        }
                        deltas::remap_ids(&b.keyforms, &target.unwrap().samples)
                    } else {
                        let forms = target.map_or_else(Vec::new, |t| {
                            t.samples
                                .iter()
                                .map(|s| (s.id.clone(), DeltaVector::zero(n)))
                                .collect()
                        });
                        deltas::unpack(b.target_kind, forms)
                    };
                    b.key_table_id = key_table_id;
                }
                self.validate_blend_binding(&b).into_result()?;
                affected.extend([b.id.clone(), b.target_id.clone()]);
                writes.bindings.push(b);
            }
            BlendAuthoringEdit::Table { id, operation } => {
                let old = self
                    .get_blend_key_table(&id)
                    .ok_or_else(|| Status::error("MISSING_KEY_TABLE", &id))?;
                if check_locks {
                    self.authoring_unlocked(&id)?;
                }
                let (table, rebase) = self.edit_blend_table(old, &operation, &mut losses)?;
                if table == *old {
                    cost = self.conversion_report_cost(&[id.clone()], cost, limits)?;
                    let report = ConversionReport::between(
                        self.conversion_inventory(&[id.clone()], control),
                        self.conversion_inventory(&[id.clone()], control),
                        &[id.clone()],
                        "Unchanged".into(),
                        vec![],
                    );
                    control.check()?;
                    return Ok(BlendChanges {
                        report,
                        writes: Writes {
                            tables: vec![table],
                            ..Default::default()
                        },
                        cost,
                    });
                }
                let users: Vec<_> = self
                    .content
                    .blend_bindings
                    .values()
                    .filter(|b| b.key_table_id == id)
                    .collect();
                let bytes = users.iter().try_fold(4096usize, |n, b| {
                    self.delta_width(b.target_kind, &b.target_id)?
                        .checked_mul(4)
                        .and_then(|v| v.checked_add(n + 4096))
                        .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", &id))
                })?;
                let mut report_sources = vec![id.clone()];
                for b in &users {
                    report_sources.extend([b.id.clone(), b.target_id.clone()]);
                    if rebase {
                        if let Some(o) = self.binding_for_mesh(&b.target_id) {
                            report_sources.push(o.id.clone());
                        }
                        for o in self.bindings_for_scene(&b.target_id) {
                            report_sources.push(o.id.clone());
                        }
                    }
                }
                report_sources.sort();
                report_sources.dedup();
                cost = self.grid_cost_with_report(
                    &report_sources,
                    &[table.samples.len().max(1)],
                    bytes,
                    limits,
                )?;
                let samples = table::SampleMap::new(old, &table);
                for b in users {
                    control.checkpoint()?;
                    if check_locks {
                        self.authoring_unlocked(&b.id)?;
                    }
                    let n = self.delta_width(b.target_kind, &b.target_id)?;
                    let offset = if rebase {
                        Some(samples.rebase_offset(b, n)?)
                    } else {
                        None
                    };
                    if let Some(offset) = offset
                        .as_ref()
                        .filter(|d| d.values.iter().any(|v| *v != 0.))
                    {
                        if !self.blend_binding_active(b) {
                            return Err(Status::error("PENDING_REBASE_NOT_REPRESENTABLE", &b.id));
                        }
                        if b.constraint_ids.iter().any(|id| {
                            self.get_blend_constraint(id).is_none_or(|c| {
                                c.parameter_id.is_empty() || c.weights.iter().any(|w| *w != 1.)
                            })
                        }) {
                            return Err(Status::error(
                                "CONSTRAINED_REBASE_NOT_REPRESENTABLE",
                                &b.id,
                            ));
                        }
                        self.rebase_target(&mut writes, b, offset, control, check_locks)?;
                    }
                    let next = samples.remap(b, n, offset.as_ref(), control)?;
                    affected.extend([b.id.clone(), b.target_id.clone()]);
                    writes.bindings.push(next);
                }
                affected.push(id);
                writes.tables.push(table);
            }
        }
        macro_rules! ids {
            ($field:ident) => {
                affected.extend(writes.$field.iter().map(|v| v.id.clone()));
            };
        }
        ids!(tables);
        ids!(constraints);
        ids!(bindings);
        ids!(meshes);
        ids!(mesh_bindings);
        ids!(transforms);
        ids!(bones);
        ids!(scene_bindings);
        ids!(parts);
        ids!(glues);
        ids!(offscreens);
        self.validate_blend_writes(&writes)?;
        affected.sort();
        affected.dedup();
        let before = self.conversion_inventory(&affected, control);
        let mut after = self.conversion_inventory(&affected, control);
        for t in &writes.tables {
            after.table(t);
        }
        for c in &writes.constraints {
            after.constraint(c);
        }
        for b in &writes.bindings {
            after.blend(
                b,
                writes
                    .tables
                    .iter()
                    .find(|t| t.id == b.key_table_id)
                    .or_else(|| self.get_blend_key_table(&b.key_table_id)),
            );
        }
        for b in &writes.mesh_bindings {
            after.mesh(b);
        }
        for b in &writes.scene_bindings {
            after.scene(b);
        }
        for g in &writes.glues {
            after.glue(g);
        }
        for o in &writes.offscreens {
            after.offscreen(
                o,
                writes
                    .scene_bindings
                    .iter()
                    .find(|b| b.target_id() == o.part_id)
                    .or_else(|| self.part_binding(&o.part_id)),
            );
        }
        let mut report = ConversionReport::between(before, after, &affected, "Shared sample correspondence and native delta channels; rebase compensates all users; changed placement/reset is not behavior preservation".into(), losses.clone());
        report.reconstructed = reconstructed;
        control.check()?;
        Ok(BlendChanges {
            report,
            writes,
            cost,
        })
    }
    fn rebase_target(
        &self,
        w: &mut Writes,
        b: &BlendShapeBinding,
        d: &DeltaVector,
        control: &ConversionControl,
        check_locks: bool,
    ) -> Result<(), Status> {
        if let Some(binding) = self.binding_for_mesh(&b.target_id) {
            if check_locks {
                self.authoring_unlocked(&binding.id)?;
            }
        }
        for binding in self.bindings_for_scene(&b.target_id) {
            if check_locks {
                self.authoring_unlocked(&binding.id)?;
            }
        }
        let offset = &d.values;
        // Runtime truncates the ordinary order before adding deltas. Crossing
        // zero would change this discrete operation even for an integer shift.
        let order_shift = |value: f32, shift: f32| -> Result<(), Status> {
            if shift != 0. && (value < 0. || value + shift < 0.) {
                return Err(Status::error(
                    "DISCRETE_DRAW_ORDER_NOT_REPRESENTABLE",
                    &b.id,
                ));
            }
            Ok(())
        };
        let appearance = |a: &mut Appearance, start: usize| {
            a.opacity += offset[start];
            for c in 0..3 {
                a.multiply[c] += offset[start + 1 + c];
                a.screen[c] += offset[start + 4 + c];
            }
        };
        let positions = |p: &mut [Vec2]| {
            for (i, p) in p.iter_mut().enumerate() {
                p.x += offset[i * 2];
                p.y += offset[i * 2 + 1];
            }
        };
        let controllers =
            |bezier: &mut Option<crate::WarpBezier>, count: usize| -> Result<(), Status> {
                if let Some(curve) = bezier {
                    if count == 0 {
                        return Ok(());
                    }
                    if offset[..count * 2]
                        .chunks_exact(2)
                        .any(|p| p[0] != offset[0] || p[1] != offset[1])
                    {
                        return Err(Status::error(
                        "BEZIER_REBASE_NOT_REPRESENTABLE",
                        "Only uniform controller translations can represent this lattice offset",
                    ));
                    }
                    for n in &mut curve.nodes {
                        n.position.x += offset[0];
                        n.position.y += offset[1];
                        for h in &mut n.handles {
                            h.x += offset[0];
                            h.y += offset[1];
                        }
                    }
                }
                Ok(())
            };
        match b.target_kind {
            BlendShapeTargetKind::Mesh => {
                let old = self.get_mesh(&b.target_id).unwrap();
                let n = old.vertex_ids.len();
                let order = offset[n * 2 + 1];
                if order.fract() != 0. {
                    return Err(Status::error(
                        "DISCRETE_DRAW_ORDER_NOT_REPRESENTABLE",
                        &b.id,
                    ));
                }
                let i = w
                    .meshes
                    .iter()
                    .position(|m| m.id == b.target_id)
                    .unwrap_or_else(|| {
                        w.meshes.push(old.clone());
                        w.meshes.len() - 1
                    });
                let m = &mut w.meshes[i];
                let previous_order = m.draw_order.unwrap_or_else(|| {
                    self.mesh_order().iter().position(|id| id == &m.id).unwrap() as f32
                });
                order_shift(previous_order, order)?;
                positions(&mut m.base_positions);
                m.appearance.opacity += offset[n * 2];
                for c in 0..3 {
                    m.appearance.multiply[c] += offset[n * 2 + 2 + c];
                    m.appearance.screen[c] += offset[n * 2 + 5 + c];
                }
                if order != 0. {
                    m.draw_order = Some(
                        m.draw_order.unwrap_or_else(|| {
                            self.mesh_order().iter().position(|id| id == &m.id).unwrap() as f32
                        }) + order,
                    );
                }
                if let Some(old) = self.binding_for_mesh(&b.target_id) {
                    let i = w
                        .mesh_bindings
                        .iter()
                        .position(|x| x.id == old.id)
                        .unwrap_or_else(|| {
                            w.mesh_bindings.push(old.clone());
                            w.mesh_bindings.len() - 1
                        });
                    let columns = &mut w.mesh_bindings[i].columns;
                    for slot in 0..columns.len() {
                        control.checkpoint()?;
                        order_shift(columns.draw_order(slot).unwrap_or(previous_order), order)?;
                        if let Some(row) = columns.positions_mut(slot) {
                            positions(row)
                        }
                        let mut a = columns.appearance(slot, Default::default());
                        a.opacity += offset[n * 2];
                        for c in 0..3 {
                            a.multiply[c] += offset[n * 2 + 2 + c];
                            a.screen[c] += offset[n * 2 + 5 + c];
                        }
                        columns.set_appearance(slot, a);
                        if let Some(z) = &mut columns.order {
                            if let Some(o) = &mut std::sync::Arc::make_mut(z)[slot] {
                                *o += order
                            }
                        }
                    }
                }
            }
            BlendShapeTargetKind::Warp | BlendShapeTargetKind::Bone => {
                use crate::function::{Column, PropertyKey as K};
                use crate::skeleton::BoneChannel as C;
                let start = if b.target_kind == BlendShapeTargetKind::Warp {
                    let i = w
                        .transforms
                        .iter()
                        .position(|t| t.id == b.target_id)
                        .unwrap_or_else(|| {
                            w.transforms
                                .push(self.get_transform(&b.target_id).unwrap().clone());
                            w.transforms.len() - 1
                        });
                    let t = &mut w.transforms[i];
                    let n = t.warp.points.len();
                    positions(&mut t.warp.points);
                    controllers(&mut t.warp.bezier, n)?;
                    appearance(&mut t.appearance, n * 2);
                    n * 2
                } else {
                    let i = w
                        .bones
                        .iter()
                        .position(|t| t.id == b.target_id)
                        .unwrap_or_else(|| {
                            w.bones
                                .push(self.content.bones.get(&b.target_id).unwrap().bone.clone());
                            w.bones.len() - 1
                        });
                    let p = &mut w.bones[i].setup;
                    p.x += f64::from(offset[0]);
                    p.y += f64::from(offset[1]);
                    p.rotation += offset[2];
                    p.scale_x += offset[3];
                    p.scale_y += offset[3];
                    appearance(&mut p.appearance, 4);
                    4
                };
                for old in self.bindings_for_scene(&b.target_id) {
                    let i = w
                        .scene_bindings
                        .iter()
                        .position(|s| s.id == old.id)
                        .unwrap_or_else(|| {
                            w.scene_bindings.push(old.clone());
                            w.scene_bindings.len() - 1
                        });
                    let group = w.scene_bindings[i].track.properties_mut().unwrap();
                    // Two attributes can share a port. Apply a given offset exactly once
                    // and reject rebasing if the same output needs two distinct offsets.
                    let mut shifts = std::collections::BTreeMap::new();
                    for (field, port) in &group.ports.clone() {
                        let delta = match group.property(field).unwrap() {
                            K::Bone { channel, .. } => match channel {
                                C::X => offset[0],
                                C::Y => offset[1],
                                C::Rotation => offset[2],
                                C::ScaleX | C::ScaleY => offset[3],
                                c => c.appearance().map_or(0., |a| offset[start + a as usize]),
                            },
                            K::WarpAppearance { channel, .. } => offset[start + channel as usize],
                            K::WarpPoints { .. } => {
                                for row in group.lattices_mut().unwrap() {
                                    control.checkpoint()?;
                                    let f = Arc::make_mut(row);
                                    let n = f.positions.len();
                                    positions(&mut f.positions);
                                    controllers(&mut f.bezier, n)?;
                                }
                                continue;
                            }
                            _ => unreachable!(),
                        };
                        if shifts
                            .insert(port.clone(), delta)
                            .is_some_and(|d| d != delta)
                        {
                            return Err(Status::error("SHARED_COLUMN_CONFLICT", port));
                        }
                    }
                    for (port, delta) in shifts {
                        if delta == 0. {
                            continue;
                        }
                        match group.outputs.get_mut(&port).unwrap() {
                            Column::Coordinate { values } => {
                                for v in Arc::make_mut(values) {
                                    control.checkpoint()?;
                                    *v += f64::from(delta)
                                }
                            }
                            Column::Scalar { values, .. } => {
                                for v in Arc::make_mut(values) {
                                    control.checkpoint()?;
                                    *v += delta
                                }
                            }
                            _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &port)),
                        }
                    }
                }
            }
            BlendShapeTargetKind::Part => {
                if offset[0].fract() != 0. {
                    return Err(Status::error(
                        "DISCRETE_DRAW_ORDER_NOT_REPRESENTABLE",
                        &b.id,
                    ));
                }
                let old = self.get_part(&b.target_id).unwrap();
                let i = w
                    .parts
                    .iter()
                    .position(|p| p.id == b.target_id)
                    .unwrap_or_else(|| {
                        w.parts.push(old.clone());
                        w.parts.len() - 1
                    });
                order_shift(w.parts[i].draw_order, offset[0])?;
                w.parts[i].draw_order += offset[0];
                if let Some(old) = self.part_binding(&b.target_id) {
                    let i = w
                        .scene_bindings
                        .iter()
                        .position(|s| s.id == old.id)
                        .unwrap_or_else(|| {
                            w.scene_bindings.push(old.clone());
                            w.scene_bindings.len() - 1
                        });
                    for f in w.scene_bindings[i].track.part_keyforms_mut().unwrap() {
                        control.checkpoint()?;
                        order_shift(f.draw_order, offset[0])?;
                        f.draw_order += offset[0];
                    }
                }
            }
            BlendShapeTargetKind::Glue => {
                let old = self.get_glue(&b.target_id).unwrap();
                let i = w
                    .glues
                    .iter()
                    .position(|g| g.id == b.target_id)
                    .unwrap_or_else(|| {
                        w.glues.push(old.clone());
                        w.glues.len() - 1
                    });
                let g = &mut w.glues[i];
                g.intensity += offset[0];
                if let Some(grid) = &mut g.binding {
                    for f in &mut grid.keyforms {
                        control.checkpoint()?;
                        f.intensity += offset[0];
                    }
                }
            }
            BlendShapeTargetKind::Offscreen => {
                let old = self.get_offscreen(&b.target_id).unwrap();
                let i = w
                    .offscreens
                    .iter()
                    .position(|g| g.id == b.target_id)
                    .unwrap_or_else(|| {
                        w.offscreens.push(old.clone());
                        w.offscreens.len() - 1
                    });
                let g = &mut w.offscreens[i];
                if g.keyforms.is_empty() {
                    g.keyforms.push(OffscreenKeyform {
                        opacity: 1.,
                        ..Default::default()
                    });
                    g.part_keyform_indices.fill(0);
                }
                let bound = self
                    .part_binding(&g.part_id)
                    .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
                    .map(|b| b.track.len());
                if g.part_keyform_indices.iter().any(|i| *i < 0)
                    || (g.part_keyform_indices.is_empty() && bound.is_some())
                {
                    let index = g.keyforms.len() as i32;
                    g.keyforms.push(OffscreenKeyform {
                        opacity: 1.,
                        ..Default::default()
                    });
                    if g.part_keyform_indices.is_empty() {
                        g.part_keyform_indices = vec![index; bound.unwrap()];
                    } else {
                        for i in &mut g.part_keyform_indices {
                            if *i < 0 {
                                *i = index;
                            }
                        }
                    }
                }
                for f in &mut g.keyforms {
                    control.checkpoint()?;
                    f.opacity += offset[0];
                    if d.colors & 1 != 0 {
                        let mut c = f.multiply.unwrap_or([1.; 3]);
                        for i in 0..3 {
                            c[i] += offset[1 + i];
                        }
                        f.multiply = Some(c);
                    }
                    if d.colors & 2 != 0 {
                        let mut c = f.screen.unwrap_or([0.; 3]);
                        for i in 0..3 {
                            c[i] += offset[4 + i];
                        }
                        f.screen = Some(c);
                    }
                }
            }
        }
        Ok(())
    }
    fn validate_blend_writes(&self, w: &Writes) -> Result<(), Status> {
        let mut blend_key_tables = self.content.blend_key_tables.shared_clones();
        for v in &w.tables {
            blend_key_tables.insert(v.id.clone(), Arc::new(v.clone()));
        }
        let mut blend_constraints = self.content.blend_constraints.shared_clones();
        for v in &w.constraints {
            blend_constraints.insert(v.id.clone(), Arc::new(v.clone()));
        }
        let mut blend_bindings = self.content.blend_bindings.shared_clones();
        for v in &w.bindings {
            blend_bindings.insert(v.id.clone(), Arc::new(v.clone()));
        }
        let mut meshes = self.content.meshes.shared_clones();
        for v in &w.meshes {
            meshes.insert(v.id.clone(), Arc::new(v.clone()));
        }
        let mut bindings = self.content.bindings.shared_clones();
        for v in &w.mesh_bindings {
            bindings.insert(v.id.clone(), Arc::new(v.clone()));
        }
        let mut transforms = self.content.transforms.shared_clones();
        for v in &w.transforms {
            transforms.insert(v.id.clone(), Arc::new(v.clone()));
        }
        let mut scene_bindings = self.content.scene_bindings.shared_clones();
        for v in &w.scene_bindings {
            scene_bindings.insert(v.id.clone(), Arc::new(v.clone()));
        }
        let mut parts = self.content.parts.shared_clones();
        for v in &w.parts {
            parts.insert(v.id.clone(), Arc::new(v.clone()));
        }
        let mut glues = self.content.glues.shared_clones();
        for v in &w.glues {
            glues.insert(v.id.clone(), Arc::new(v.clone()));
        }
        let mut offscreens = self.content.offscreens.shared_clones();
        for v in &w.offscreens {
            offscreens.insert(v.id.clone(), Arc::new(v.clone()));
        }
        let mut content = self.content.clone();
        content.blend_key_tables = RecordView::Shared(&blend_key_tables);
        content.blend_constraints = RecordView::Shared(&blend_constraints);
        content.blend_bindings = RecordView::Shared(&blend_bindings);
        content.meshes = RecordView::Shared(&meshes);
        content.bindings = RecordView::Shared(&bindings);
        content.transforms = RecordView::Shared(&transforms);
        content.scene_bindings = RecordView::Shared(&scene_bindings);
        content.parts = RecordView::Shared(&parts);
        content.glues = RecordView::Shared(&glues);
        content.offscreens = RecordView::Shared(&offscreens);
        let view = Model::new(content);
        for m in &w.meshes {
            self.validate_mesh_properties(m).into_result()?;
            crate::geometry::validate_positions(&m.base_positions).into_result()?;
        }
        for t in &w.transforms {
            self.validate_transform(t).into_result()?;
        }
        for p in &w.parts {
            self.validate_part(p).into_result()?;
        }
        for g in &w.glues {
            self.validate_glue(g).into_result()?;
        }
        for o in &w.offscreens {
            self.validate_offscreen(o).into_result()?;
        }
        for mut b in w.mesh_bindings.clone() {
            view.canonicalize_binding(&mut b).into_result()?;
        }
        for mut b in w.scene_bindings.clone() {
            view.canonicalize_scene_binding(&mut b).into_result()?;
        }
        for t in &w.tables {
            view.validate_blend_key_table(t).into_result()?;
        }
        for c in &w.constraints {
            view.validate_blend_constraint(c).into_result()?;
        }
        for b in &w.bindings {
            view.validate_blend_binding(b).into_result()?;
        }
        Ok(())
    }
}

impl Model<'_> {
    pub(crate) fn plan_deletion_blend(
        &self,
        edit: BlendAuthoringEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<BlendChanges, Status> {
        self.plan_blend_authoring_impl(edit, limits, control, false)
    }
}
