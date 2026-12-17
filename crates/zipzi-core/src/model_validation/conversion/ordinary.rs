use super::lattice::{self, active};
use super::*;
use crate::{
    BoneKeyform, GlueBinding, GlueKeyform, MeshKeyform, OffscreenKeyform, PartKeyform,
    RotationKeyform, SceneTrack, WarpKeyform,
};
use zipzi_core::OffscreenLookup;
use zipzi_core::SceneTrackEvaluation;

pub use zipzi_contract::document::{BindingGridEdit, BindingGridTarget};

#[derive(Debug, Clone)]
pub(crate) enum GridFragment {
    Delete {
        id: String,
        scene: bool,
    },
    Mesh {
        binding: MeshBinding,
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
        let (id, target, op, create) = match edit {
            BindingGridEdit::Delete { .. } => unreachable!(),
            BindingGridEdit::Create { id, target } => (id, target, None, true),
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
                        if let Some(w) = self.get_transform(t).and_then(Transform::warp) {
                            w.points.len().checked_mul(16).and_then(|n| {
                                n.checked_add(
                                    w.bezier
                                        .as_ref()
                                        .map_or(0, |b| std::mem::size_of_val(b.nodes.as_slice())),
                                )
                            })
                        } else if self.get_transform(t).is_some()
                            || self.get_part(t).is_some()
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
                let old = (!create).then(|| self.get_binding(&id).unwrap());
                let fallback = mesh.draw_order.unwrap_or_else(|| {
                    self.mesh_order().iter().position(|id| id == &t).unwrap() as f32
                });
                let base_form = MeshKeyform {
                    positions: if old_driven {
                        vec![]
                    } else {
                        mesh.base_positions.clone()
                    },
                    appearance: mesh.appearance,
                    draw_order: mesh.draw_order,
                    ..Default::default()
                };
                let form = |slot: usize| {
                    if old_driven {
                        &old.unwrap().keyforms[slot]
                    } else {
                        &base_form
                    }
                };
                let forms = plan.mesh_forms(form, fallback, control)?;
                let base = if !driven && old_driven {
                    let f = &forms[0];
                    let mut m = mesh.clone();
                    m.base_positions = f.positions.clone();
                    m.appearance = f.appearance;
                    m.draw_order = f.draw_order;
                    self.validate_mesh_properties(&m).into_result()?;
                    Some(m)
                } else {
                    None
                };
                let mut binding = MeshBinding {
                    id,
                    mesh_id: t,
                    axes: plan.axes.clone(),
                    keyforms: if driven { forms } else { vec![] },
                };
                self.canonicalize_binding(&mut binding).into_result()?;
                GridFragment::Mesh {
                    binding,
                    base,
                    create,
                }
            }
            BindingGridTarget::Scene(t) => {
                if create && self.binding_for_scene(&t).is_some() {
                    return Err(Status::error("BINDING_CONFLICT", t));
                }
                let source = (!create).then(|| self.get_scene_binding(&id).unwrap());
                let mut transform = None;
                let mut part = None;
                let mut bone = None;
                let track = if let Some(base) = self.get_transform(&t) {
                    if let Some(warp) = base.warp() {
                        let base_form = WarpKeyform {
                            positions: if old_driven {
                                vec![]
                            } else {
                                warp.points.clone()
                            },
                            appearance: base.appearance,
                            bezier: if old_driven {
                                None
                            } else {
                                warp.bezier.clone()
                            },
                            ..Default::default()
                        };
                        let form = |slot: usize| {
                            if old_driven {
                                match &source.unwrap().track {
                                    SceneTrack::Warp { keyforms, .. } => &keyforms[slot],
                                    _ => unreachable!(),
                                }
                            } else {
                                &base_form
                            }
                        };
                        let mut forms = Vec::with_capacity(plan.count);
                        for (slot, source) in plan.sources().enumerate() {
                            let pair = source.weights();
                            let w = pair.slice();
                            let coordinates = plan.coordinates(slot);
                            control.checkpoint()?;
                            let f = if w.len() == 1 {
                                let f = form(w[0].0);
                                WarpKeyform {
                                    positions: f.positions.clone(),
                                    appearance: f.appearance,
                                    bezier: f.bezier.clone(),
                                    ..Default::default()
                                }
                            } else {
                                WarpKeyform {
                                    positions: lattice::points(w, |i| {
                                        form(i).positions.as_slice()
                                    })?,
                                    appearance: lattice::appearance(w, |i| form(i).appearance),
                                    bezier: lattice::bezier(w, |i| form(i).bezier.as_ref())?,
                                    ..Default::default()
                                }
                            };
                            forms.push(WarpKeyform {
                                keys: vec![],
                                samples: coordinates,
                                ..f
                            });
                        }
                        if !driven && old_driven {
                            let mut b = base.clone();
                            b.warp_mut().unwrap().points = forms[0].positions.clone();
                            b.warp_mut().unwrap().bezier = forms[0].bezier.clone();
                            b.appearance = forms[0].appearance;
                            self.validate_transform(&b).into_result()?;
                            transform = Some(b);
                        }
                        SceneTrack::Warp {
                            target_id: t.clone().into(),
                            keyforms: if driven { forms } else { vec![] },
                        }
                    } else {
                        let base_form = RotationKeyform {
                            rotation: base.rotation().unwrap().pose,
                            appearance: base.appearance,
                            ..Default::default()
                        };
                        let form = |slot: usize| {
                            if old_driven {
                                match &source.unwrap().track {
                                    SceneTrack::Rotation { keyforms, .. } => &keyforms[slot],
                                    _ => unreachable!(),
                                }
                            } else {
                                &base_form
                            }
                        };
                        let mut forms = Vec::with_capacity(plan.count);
                        for (slot, source) in plan.sources().enumerate() {
                            let pair = source.weights();
                            let w = pair.slice();
                            let coordinates = plan.coordinates(slot);
                            control.checkpoint()?;
                            let f = if w.len() == 1 {
                                let f = form(w[0].0);
                                RotationKeyform {
                                    rotation: f.rotation,
                                    appearance: f.appearance,
                                    ..Default::default()
                                }
                            } else {
                                RotationKeyform {
                                    rotation: lattice::rotation(w, |i| form(i).rotation)?,
                                    appearance: lattice::appearance(w, |i| form(i).appearance),
                                    ..Default::default()
                                }
                            };
                            forms.push(RotationKeyform {
                                keys: vec![],
                                samples: coordinates,
                                ..f
                            });
                        }
                        if !driven && old_driven {
                            let mut b = base.clone();
                            b.rotation_mut().unwrap().pose = forms[0].rotation;
                            b.appearance = forms[0].appearance;
                            self.validate_transform(&b).into_result()?;
                            transform = Some(b);
                        }
                        SceneTrack::Rotation {
                            target_id: t.clone().into(),
                            keyforms: if driven { forms } else { vec![] },
                        }
                    }
                } else if let Some(base) = self.content.rig.and_then(|rig| rig.bone(&t)) {
                    let form = |slot: usize| {
                        if old_driven {
                            let SceneTrack::Bone { keyforms, .. } = &source.unwrap().track else {
                                unreachable!("admitted bone binding");
                            };
                            keyforms[slot].local
                        } else {
                            base.setup
                        }
                    };
                    let mut forms = Vec::with_capacity(plan.count);
                    for (slot, source) in plan.sources().enumerate() {
                        let pair = source.weights();
                        let weights = pair.slice();
                        let samples = plan.coordinates(slot);
                        control.checkpoint()?;
                        let local = if weights.len() == 1 {
                            form(weights[0].0)
                        } else {
                            crate::evaluation::bones::blend_locals(
                                weights.iter().map(|&(slot, weight)| (form(slot), weight)),
                            )
                        };
                        if !local.is_finite() {
                            return Err(Status::error("INVALID_BONE_KEYFORM", &id));
                        }
                        forms.push(BoneKeyform {
                            keys: vec![],
                            samples,
                            local,
                        });
                    }
                    if !driven && old_driven {
                        bone = Some(crate::skeleton::Bone {
                            setup: forms[0].local,
                            ..base.clone()
                        });
                    }
                    SceneTrack::Bone {
                        target_id: t.clone(),
                        keyforms: if driven { forms } else { vec![] },
                    }
                } else {
                    let base = self.get_part(&t).unwrap();
                    let form = |slot: usize| {
                        if old_driven {
                            source.unwrap().track.sample(slot).draw_order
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
                        if weights.len() == 1 {
                            let index = os.keyform_index(
                                weights[0].0,
                                if old_driven {
                                    Some(source.unwrap().track.len())
                                } else {
                                    None
                                },
                            )?;
                            mapping.push(index.map_or(-1, |i| i as i32));
                        } else {
                            let get = |slot| -> Result<OffscreenKeyform, Status> {
                                Ok(os
                                    .keyform_index(
                                        slot,
                                        if old_driven {
                                            Some(source.unwrap().track.len())
                                        } else {
                                            None
                                        },
                                    )?
                                    .map_or(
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
            GridFragment::Mesh { binding, .. } => after.mesh(binding),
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
