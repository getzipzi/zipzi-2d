use super::lattice::{self, active};
use super::*;
use crate::{
    GlueBinding, GlueKeyform, OffscreenKeyform, PartKeyform, SceneTrack, ShapeSamples, WarpShape,
};
pub use zipzi_contract::document::{BindingGridEdit, BindingGridTarget};
use zipzi_core::OffscreenLookup;

#[derive(Debug, Clone)]
pub(crate) enum GridFragment {
    Delete {
        id: String,
        scene: bool,
    },
    Mesh {
        source: crate::state::PropertyFunction,
        base: Option<Mesh>,
        create: bool,
    },
    Scene {
        binding: SceneBinding,
        transform: Option<Transform>,
        part: Option<Part>,
        bone: Option<crate::skeleton::Bone>,
        offscreen: Option<Offscreen>,
        create: bool,
    },
    Glue(Glue),
}

#[derive(Debug, Clone)]
pub struct GridChanges {
    pub(crate) report: ConversionReport,
    pub(crate) fragment: GridFragment,
    pub(crate) cost: ConversionWork,
}

impl Model<'_> {
    pub fn plan_binding_grid_with_control(
        &self,
        edit: BindingGridEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<GridChanges, Status> {
        self.plan_binding_grid_impl(edit, limits, control, true)
    }
    fn plan_binding_grid_impl(
        &self,
        edit: BindingGridEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
        check_locks: bool,
    ) -> Result<GridChanges, Status> {
        control.checkpoint()?;
        if let BindingGridEdit::Delete { owner } = &edit {
            let (target, scene) = if let Some(b) = self.get_binding(owner) {
                (b.mesh_id.clone(), false)
            } else if let Some(b) = self.get_scene_binding(owner) {
                (b.target_id().to_owned(), true)
            } else {
                return Err(Status::error("MISSING_BINDING", owner));
            };
            if check_locks {
                self.authoring_unlocked(owner)?;
                self.authoring_unlocked(&target)?;
            }
            if scene && self.offscreen_for_part(&target).is_some() {
                return Err(Status::error(
                    "OFFSCREEN_MAPPING_REQUIRES_CONVERSION",
                    owner,
                ));
            }
            let affected = vec![owner.clone(), target];
            let cost =
                self.conversion_report_cost(&affected, limits.check_conversion(0, 0)?, limits)?;
            let before = self.conversion_inventory(&affected, control);
            let mut after = self.conversion_inventory(&affected, control);
            after.clear(owner);
            let report = ConversionReport::between(before, after, &affected,
                "Return to the unchanged base target".into(),
                vec!["Discard all owned binding axes, samples and keyforms; shared parameters and the base target are retained".into()]);
            control.check()?;
            return Ok(GridChanges {
                report,
                fragment: GridFragment::Delete {
                    id: owner.clone(),
                    scene,
                },
                cost,
            });
        }
        let mut selected = None;
        let (id, target, op, create) = match edit {
            BindingGridEdit::Delete { .. } => unreachable!(),
            BindingGridEdit::Create { id, target } => (id, target, None, true),
            BindingGridEdit::CreateProperties { id, properties } => {
                let invalid = || Status::error("INVALID_BINDING_TARGET", &id);
                let first = properties.first().ok_or_else(invalid)?;
                let target = first.object().ok_or_else(invalid)?;
                let kind = if self.get_transform(target).is_some() {
                    SpaceParentId::Warp(target.into())
                } else if self.content.bones.get(target).is_some() {
                    SpaceParentId::Bone(target.into())
                } else {
                    return Err(invalid());
                };
                let schema = ShapeSamples::empty(kind, false);
                let mut fields = HashSet::new();
                for key in &properties {
                    let field = key.shape_field().ok_or_else(invalid)?;
                    if schema.property(field).as_ref() != Some(key) || !fields.insert(field) {
                        return Err(invalid());
                    }
                }
                selected = Some(fields);
                (id, BindingGridTarget::Scene(target.into()), None, true)
            }
            BindingGridEdit::Edit { owner, operation } => {
                let target = if let Some(b) = self.get_binding(&owner) {
                    BindingGridTarget::Mesh(b.mesh_id.clone())
                } else if let Some(b) = self.get_scene_binding(&owner) {
                    BindingGridTarget::Scene(b.target_id().into())
                } else if self.get_glue(&owner).is_some_and(|g| g.binding.is_some()) {
                    BindingGridTarget::Glue(owner.clone())
                } else {
                    return Err(Status::error("MISSING_BINDING", owner));
                };
                (owner, target, Some(operation), false)
            }
        };
        let target_id = match &target {
            BindingGridTarget::Mesh(t)
            | BindingGridTarget::Scene(t)
            | BindingGridTarget::Glue(t) => t,
        };
        if check_locks {
            self.authoring_unlocked(&id)?;
            self.authoring_unlocked(target_id)?;
        }
        if create && !matches!(&target, BindingGridTarget::Glue(_)) && self.contains_id(&id) {
            return Err(Status::error("DUPLICATE_ID", &id));
        }
        let old_axes: &[BindingAxis] = if create {
            &[]
        } else {
            match &target {
                BindingGridTarget::Mesh(_) => &self.get_binding(&id).unwrap().axes,
                BindingGridTarget::Scene(_) => &self.get_scene_binding(&id).unwrap().axes,
                BindingGridTarget::Glue(_) => {
                    &self.get_glue(&id).unwrap().binding.as_ref().unwrap().axes
                }
            }
        };
        let bytes_per_form = 1024usize
            .checked_add(
                match &target {
                    BindingGridTarget::Mesh(t) => self
                        .get_mesh(t)
                        .ok_or_else(|| Status::error("MISSING_MESH", t))?
                        .base_positions
                        .len()
                        .checked_mul(16),
                    BindingGridTarget::Scene(t) => {
                        let lattice = if create {
                            selected
                                .as_ref()
                                .is_none_or(|s| s.contains(crate::function::WARP_POINTS))
                        } else {
                            self.get_scene_binding(&id)
                                .and_then(|b| b.track.properties())
                                .is_some_and(|s| s.ports.contains_key(crate::function::WARP_POINTS))
                        };
                        if !lattice && self.get_transform(t).is_some() {
                            Some(64)
                        } else if let Some(w) = self.get_transform(t).map(|t| &t.warp) {
                            w.points.len().checked_mul(16).and_then(|n| {
                                n.checked_add(
                                    w.bezier
                                        .as_ref()
                                        .map_or(0, |b| std::mem::size_of_val(b.nodes.as_slice())),
                                )
                            })
                        } else if self.get_part(t).is_some()
                            || self.content.rig.is_some_and(|rig| rig.bone(t).is_some())
                        {
                            Some(256)
                        } else {
                            return Err(Status::error("MISSING_OBJECT", t));
                        }
                    }
                    BindingGridTarget::Glue(t) => {
                        if self.get_glue(t).is_none() {
                            return Err(Status::error("MISSING_GLUE", t));
                        }
                        Some(64)
                    }
                }
                .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", &id))?,
            )
            .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", &id))?;
        let mut report_sources = vec![id.clone(), target_id.clone()];
        if let Some(o) = self.offscreen_for_part(target_id) {
            report_sources.push(o.id.clone());
        }
        report_sources.sort();
        report_sources.dedup();
        let grid_limits = self.reserve_report_limits(&report_sources, limits)?;
        let inserting = matches!(
            &op,
            Some(
                crate::document::GridOperation::InsertSamples { .. }
                    | crate::document::GridOperation::InsertSample { .. }
            )
        );
        let conversion = if let Some(op) = op {
            lattice::BindingConversion::convert(
                |id| self.get_parameter(id),
                old_axes,
                op,
                bytes_per_form,
                grid_limits,
                control,
            )?
        } else {
            lattice::BindingConversion {
                plan: grid_plan::GridEditPlan::new(&[], vec![], None, 1)?,
                cost: grid_limits.check_grid(&[], bytes_per_form)?,
                guarantee: GridGuarantee::BaseShape,
            }
        };
        let plan = &conversion.plan;
        self.check_binding_ids(
            &id,
            plan.axes.iter().flat_map(|a| {
                std::iter::once(a.id.clone()).chain(a.samples.iter().map(|s| s.id.clone()))
            }),
        )?;
        let driven = active(&plan.axes).next().is_some();
        let old_driven = active(old_axes).next().is_some();
        let mut affected = vec![id.clone(), target_id.clone()];
        let report_owner = id.clone();
        let report_target = target_id.clone();
        let fragment = match target {
            BindingGridTarget::Mesh(t) => {
                let mesh = self.get_mesh(&t).unwrap();
                if create && self.binding_for_mesh(&t).is_some() {
                    return Err(Status::error("BINDING_CONFLICT", t));
                }
                use crate::state::{FunctionPayload, FunctionRecord};
                let source = if let Some(FunctionRecord::Published { source, .. }) =
                    self.content.bindings.stored(&id)
                {
                    source.as_ref().clone()
                } else {
                    let binding = if create {
                        MeshBinding {
                            id: id.clone(),
                            mesh_id: t.clone(),
                            axes: vec![],
                            columns: crate::MeshSamples::full(),
                        }
                    } else {
                        self.get_binding(&id).unwrap().clone()
                    };
                    binding.into_source((mesh.vertex_ids.clone(), None))
                };
                let fallback = mesh.draw_order.unwrap_or_else(|| {
                    self.mesh_order().iter().position(|id| id == &t).unwrap() as f32
                });
                let (source, base) = source.convert(mesh, plan, fallback, control)?;
                if let Some(m) = &base {
                    self.validate_mesh_properties(m).into_result()?;
                }
                GridFragment::Mesh {
                    source,
                    base,
                    create,
                }
            }
            BindingGridTarget::Scene(t) => {
                if create && selected.is_none() && self.bindings_for_scene(&t).next().is_some() {
                    return Err(Status::error("BINDING_CONFLICT", t));
                }
                let source = (!create).then(|| self.get_scene_binding(&id).unwrap());
                let mut transform = None;
                let mut part = None;
                let mut bone = None;
                let track = if self.get_part(&t).is_none() {
                    use crate::function::{resample_columns, SampleTable, Sampling};
                    let base_warp = self.get_transform(&t);
                    let base_bone = self.content.bones.get(&t).map(|r| &r.bone);
                    let setup = || {
                        // Seed only the requested columns. An appearance-only
                        // table need not materialize a potentially large lattice.
                        let source_fields = source.and_then(|b| b.track.properties());
                        let include = |field: &str| {
                            selected.as_ref().is_none_or(|s| s.contains(field))
                                && source_fields.is_none_or(|s| s.ports.contains_key(field))
                        };
                        if let Some(b) = base_bone {
                            let channels = crate::skeleton::BoneChannel::ALL
                                .into_iter()
                                .filter(|c| include(c.port()))
                                .collect::<Vec<_>>();
                            ShapeSamples::bone(t.clone(), false, &channels, &[b.setup])
                        } else {
                            use crate::function::{Column, Unit, APPEARANCE_PORTS, WARP_POINTS};
                            let base = base_warp.unwrap();
                            let w = &base.warp;
                            // Only a whole-object creation establishes a new range gate.
                            let mut samples = ShapeSamples::empty(
                                SpaceParentId::Warp(t.clone()),
                                selected.is_none(),
                            );
                            if include(WARP_POINTS) {
                                let shape = WarpShape {
                                    positions: w.points.clone(),
                                    bezier: w.bezier.clone(),
                                };
                                samples.insert(
                                    WARP_POINTS,
                                    Column::WarpPoints {
                                        rows: w.rows,
                                        columns: w.columns,
                                        values: Arc::new(vec![Arc::new(shape)]),
                                    },
                                );
                            }
                            for channel in crate::document::MeshAppearanceChannel::ALL {
                                let field = APPEARANCE_PORTS[channel as usize];
                                if include(field) {
                                    samples.insert(
                                        field,
                                        Column::Scalar {
                                            unit: Unit::Ratio,
                                            values: Arc::new(vec![channel.get(base.appearance)]),
                                        },
                                    );
                                }
                            }
                            samples
                        }
                    };
                    let mut group = source
                        .and_then(|b| b.track.properties())
                        .cloned()
                        .unwrap_or_else(setup);
                    if !old_driven && driven && !create {
                        // Activating an empty layout should only seed the columns it still owns.
                        let base = setup();
                        let mut outputs = std::collections::BTreeMap::new();
                        for (field, port) in &group.ports {
                            let value = base
                                .column(field)
                                .ok_or_else(|| Status::error("INVALID_BINDING_TARGET", field))?;
                            if outputs
                                .insert(port.clone(), value.clone())
                                .is_some_and(|v| v != *value)
                            {
                                return Err(Status::error("SHARED_COLUMN_CONFLICT", port));
                            }
                        }
                        group.outputs = outputs;
                    }
                    if old_driven || driven {
                        let table = SampleTable {
                            axes: Default::default(),
                            outputs: group.outputs,
                            sampling: Sampling::Ordinary,
                        };
                        group.outputs =
                            resample_columns(&table, plan, inserting, |_| None, control)?;
                    }
                    if !driven {
                        if old_driven {
                            if let Some(base) = base_bone {
                                let setup = group.bone_local(0, base.setup)?;
                                bone = Some(crate::skeleton::Bone {
                                    setup,
                                    ..base.clone()
                                });
                            } else {
                                let mut next = base_warp.unwrap().clone();
                                if let Some(shapes) = group.lattices() {
                                    next.warp.points.clone_from(&shapes[0].positions);
                                    next.warp.bezier.clone_from(&shapes[0].bezier);
                                }
                                next.appearance = group.appearance(0, next.appearance);
                                transform = Some(next);
                            }
                        }
                        for col in group.outputs.values_mut() {
                            col.clear();
                        }
                    }
                    SceneTrack::Properties(group)
                } else {
                    let base = self.get_part(&t).unwrap();
                    let form = |slot: usize| {
                        if old_driven {
                            match &source.unwrap().track {
                                SceneTrack::Part { keyforms, .. } => keyforms[slot].draw_order,
                                _ => unreachable!(),
                            }
                        } else {
                            base.draw_order
                        }
                    };
                    let mut forms = Vec::with_capacity(plan.count);
                    for (slot, src) in plan.sources().enumerate() {
                        control.checkpoint()?;
                        let pair = src.weights();
                        let w = pair.slice();
                        forms.push(PartKeyform {
                            keys: vec![],
                            samples: plan.coordinates(slot),
                            draw_order: if w.len() == 1 {
                                form(w[0].0)
                            } else {
                                w.iter().map(|(i, w)| form(*i) * w).sum()
                            },
                        });
                    }
                    if !driven && old_driven {
                        let mut b = base.clone();
                        b.draw_order = forms[0].draw_order;
                        validate_draw_order(b.draw_order, &b.id).into_result()?;
                        part = Some(b);
                    }
                    SceneTrack::Part {
                        target_id: t.clone().into(),
                        keyforms: if driven { forms } else { vec![] },
                    }
                };
                let offscreen = if let Some(os) = self.offscreen_for_part(&t) {
                    if check_locks {
                        self.authoring_unlocked(&os.id)?;
                    }
                    affected.push(os.id.clone());
                    let mut out = os.clone();
                    let mut mapping = Vec::with_capacity(plan.count);
                    for src in plan.sources() {
                        let pair = src.weights();
                        let weights = pair.slice();
                        control.checkpoint()?;
                        // A split inside a constant mapping must preserve the slot
                        // identity, including the neutral mapping.
                        let bound = old_driven.then(|| source.unwrap().track.len());
                        let index = |slot| os.keyform_index(slot, bound);
                        let first = index(weights[0].0)?;
                        if weights
                            .iter()
                            .skip(1)
                            .all(|&(i, _)| index(i).is_ok_and(|s| s == first))
                        {
                            mapping.push(first.map_or(-1, |i| i as i32));
                        } else {
                            let get = |slot| -> Result<OffscreenKeyform, Status> {
                                Ok(index(slot)?.map_or(
                                    OffscreenKeyform {
                                        opacity: 1.,
                                        ..Default::default()
                                    },
                                    |i| os.keyforms[i].clone(),
                                ))
                            };
                            let mut f = OffscreenKeyform {
                                opacity: 0.,
                                multiply: Some([0.; 3]),
                                screen: Some([0.; 3]),
                            };
                            for &(i, w) in weights {
                                let v = get(i)?;
                                f.opacity += v.opacity * w;
                                for c in 0..3 {
                                    f.multiply.as_mut().unwrap()[c] +=
                                        v.multiply.unwrap_or([1.; 3])[c] * w;
                                    f.screen.as_mut().unwrap()[c] +=
                                        v.screen.unwrap_or([0.; 3])[c] * w;
                                }
                            }
                            mapping.push(out.keyforms.len() as i32);
                            out.keyforms.push(f);
                        }
                    }
                    out.part_keyform_indices = mapping;
                    Some(out)
                } else {
                    None
                };
                let mut binding = SceneBinding {
                    id,
                    axes: plan.axes.clone(),
                    track,
                };
                let mut transforms = self.content.transforms.shared_clones();
                let mut parts = self.content.parts.shared_clones();
                let mut offscreens = self.content.offscreens.shared_clones();
                if let Some(t) = &transform {
                    transforms.insert(t.id.clone(), Arc::new(t.clone()));
                }
                if let Some(p) = &part {
                    parts.insert(p.id.clone(), Arc::new(p.clone()));
                }
                if let Some(o) = &offscreen {
                    offscreens.insert(o.id.clone(), Arc::new(o.clone()));
                }
                let mut content = self.content.clone();
                content.transforms = RecordView::Shared(&transforms);
                content.parts = RecordView::Shared(&parts);
                content.offscreens = RecordView::Shared(&offscreens);
                let view = Model::new(content);
                view.canonicalize_scene_binding(&mut binding)
                    .into_result()?;
                if let Some(os) = &offscreen {
                    view.validate_offscreen_key_count(
                        os,
                        if driven { binding.track.len() } else { 1 },
                    )
                    .into_result()?;
                }
                GridFragment::Scene {
                    binding,
                    transform,
                    part,
                    bone,
                    offscreen,
                    create,
                }
            }
            BindingGridTarget::Glue(t) => {
                if id != t {
                    return Err(Status::error("INVALID_BINDING_OWNER", id));
                }
                let original = self.get_glue(&t).unwrap();
                if create && original.binding.is_some() {
                    return Err(Status::error("BINDING_CONFLICT", t));
                }
                let mut glue = original.clone();
                let form = |slot: usize| {
                    if old_driven {
                        original.binding.as_ref().unwrap().keyforms[slot].intensity
                    } else {
                        original.intensity
                    }
                };
                let mut forms = Vec::with_capacity(plan.count);
                for (slot, src) in plan.sources().enumerate() {
                    control.checkpoint()?;
                    let pair = src.weights();
                    let w = pair.slice();
                    forms.push(GlueKeyform {
                        samples: plan.coordinates(slot),
                        intensity: if w.len() == 1 {
                            form(w[0].0)
                        } else {
                            w.iter().map(|(i, w)| form(*i) * w).sum()
                        },
                    });
                }
                if !driven && old_driven {
                    glue.intensity = forms[0].intensity;
                }
                glue.binding = Some(GlueBinding {
                    axes: plan.axes.clone(),
                    keyforms: if driven { forms } else { vec![] },
                });
                self.validate_glue(&glue).into_result()?;
                GridFragment::Glue(glue)
            }
        };
        affected.sort();
        affected.dedup();
        let cost = self.conversion_report_cost(&affected, conversion.cost, limits)?;
        let before = self.conversion_inventory(&affected, control);
        let mut after = self.conversion_inventory(&affected, control);
        match &fragment {
            GridFragment::Delete { .. } => unreachable!(),
            GridFragment::Mesh { .. } => after.mesh_layout(&report_owner, &plan.axes),
            GridFragment::Scene {
                binding, offscreen, ..
            } => {
                after.scene(binding);
                if let Some(o) = offscreen {
                    after.offscreen(o, Some(binding));
                }
            }
            GridFragment::Glue(g) => after.glue(g),
        }
        let mut report = ConversionReport::between(
            before,
            after,
            &affected,
            format!(
                "{:?}; domain interpolation uses native channel rules; precision snapping is excluded",
                conversion.guarantee
            ),
            vec![],
        );
        report.grid_guarantee = Some(conversion.guarantee.clone());
        if matches!(
            conversion.guarantee,
            GridGuarantee::DimensionRemoved { .. }
                | GridGuarantee::SamplesRemoved { .. }
                | GridGuarantee::ParameterPlacementChanged
        ) {
            report.losses.push(format!(
                "{:?}: parameter behavior changes; removed addresses are listed",
                conversion.guarantee
            ));
        }
        for (slot, source) in plan.sources().enumerate() {
            let pair = source.weights();
            let w = pair.slice();
            control.checkpoint()?;
            let mut samples = plan.coordinates(slot);
            samples.sort();
            let destination = ConversionAddress {
                owner: if driven {
                    report_owner.clone()
                } else {
                    report_target.clone()
                },
                element: if driven {
                    ConversionElement::Keyform(samples)
                } else {
                    ConversionElement::Base
                },
            };
            report.reconstructed.push(ConversionReconstruction {
                destination,
                sources: w
                    .iter()
                    .map(|&(slot, weight)| {
                        (
                            self.grid_form_address(&report_owner, slot, &report_target),
                            weight,
                        )
                    })
                    .collect(),
            });
        }
        control.check()?;
        Ok(GridChanges {
            report,
            fragment,
            cost,
        })
    }
}

impl Model<'_> {
    pub(crate) fn plan_deletion_grid(
        &self,
        edit: BindingGridEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<GridChanges, Status> {
        self.plan_binding_grid_impl(edit, limits, control, false)
    }
}
