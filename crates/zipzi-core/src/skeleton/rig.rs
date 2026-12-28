use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use zipzi_eval::model::{Attachment, PreparedSkeleton, Topology};
use zipzi_eval::skinning::ControlPoints;

use super::{BoneConstraintEffect, BoneLocal, BonePhysicsOffset, BoneTree, BoneWorld, Skeleton};
use crate::{evaluation::EvaluationModel, DrawableFrame, Status, Vec2};

/// Pure character outputs sampled for the current pose, separate from tracks.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct CharacterInputs {
    pub channels: HashMap<String, std::collections::BTreeMap<super::ConstraintChannel, f32>>,
    pub parameters: crate::function::Arguments,
    pub slot_colors: HashMap<String, SlotInputs>,
    /// Sparse Character writes, below the already blended motion.
    pub slots: HashMap<String, Option<String>>,
    pub slot_order: std::collections::BTreeMap<String, i32>,
    pub mesh_order: std::collections::BTreeMap<String, i32>,
    pub sequences: HashMap<String, usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SlotInputs {
    pub light: [f32; 4],
    pub dark: [f32; 3],
    pub components: [Option<f32>; 7],
}

/// Optional inputs for a single evaluation. Omitted channels use their setup values.
#[derive(Clone, Copy, Debug, Default)]
pub struct RigPoseInput<'a> {
    pub character_inputs: Option<&'a CharacterInputs>,
    /// Local scene contributions supplied by a motion host.
    pub scene_offsets:
        Option<&'a std::collections::BTreeMap<String, zipzi_contract::animation::SceneDelta>>,
    /// The motion snapshot carries opacity separately to final composition.
    pub separate_model_opacity: bool,
    /// Signed local appearance offsets mixed by the motion host.
    pub mesh_offsets: Option<&'a std::collections::BTreeMap<String, [f32; 7]>>,
    /// Present when the animation host has already applied character controls.
    pub controls: Option<&'a crate::function::ControlFrame>,
    /// Per-bone local values in Skeleton::bones order. None selects the setup pose.
    pub channels: Option<&'a RigPoseChannels>,
    pub locals: Option<&'a [BoneLocal]>,
    pub skin_id: Option<&'a str>,
    /// Overrides in application order. Later overrides of the same slot take precedence.
    pub slots: &'a [SlotSelection<'a>],
}

/// World-space path geometry at a constraint in solve order, or in the final pose
/// for selecting a slot when authoring a new constraint.
#[derive(Clone, Debug)]
pub struct PosedControlPath {
    pub slot: usize,
    pub constraint: Option<String>,
    pub points: Vec<[f64; 2]>,
    /// Slot and skinning transforms needed to edit these world-space vertices.
    pub bone_worlds: HashMap<usize, BoneWorld>,
}

pub struct DisplayedRigPose<'a> {
    pub skin_worlds: Vec<BoneWorld>,
    pub worlds: std::borrow::Cow<'a, [BoneWorld]>,
    pub paths: Vec<PosedControlPath>,
    pub slot_members: Vec<Option<usize>>,
}

/// Additional values in a sampled pose. Slot colors replace setup multipliers.
#[derive(Clone, Debug, Default)]
pub struct RigPoseChannels {
    /// Skin layers in increasing priority, applied above the default and single skin.
    pub skins: Vec<String>,
    /// Sampled spring offsets, applied to the current world transform in solver order.
    pub physics: HashMap<String, BonePhysicsOffset>,
    pub sequences: HashMap<String, usize>,
    pub constraints: HashMap<String, std::collections::BTreeMap<super::ConstraintChannel, f32>>,
    /// How much of each component was supplied by motion, including fades.
    pub color_weights: HashMap<String, [f32; 7]>,
    pub colors: HashMap<String, [f32; 4]>,
    pub dark_colors: HashMap<String, [f32; 3]>,
    pub draw_order: std::collections::BTreeMap<String, i32>,
    pub mesh_draw_order: std::collections::BTreeMap<String, i32>,
    pub source_deforms: HashMap<String, Vec<f32>>,
    pub deforms: HashMap<String, Vec<f32>>,
}

impl RigPoseChannels {
    pub(crate) fn color_weight(&self, id: &str, i: usize) -> f32 {
        if let Some(weights) = self.color_weights.get(id) {
            weights[i]
        } else if (i < 4 && self.colors.contains_key(id))
            || (i >= 4 && self.dark_colors.contains_key(id))
        {
            1.
        } else {
            0.
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SlotSelection<'a> {
    pub slot_id: &'a str,
    /// None explicitly clears this slot.
    pub placeholder_id: Option<&'a str>,
}

impl RigPoseChannels {
    pub fn offsets<'a>(
        channels: Option<&'a Self>,
        source: &str,
        mesh: &str,
    ) -> [Option<&'a [f32]>; 2] {
        [
            channels
                .and_then(|c| c.source_deforms.get(source))
                .map(Vec::as_slice),
            channels
                .and_then(|c| c.deforms.get(mesh))
                .map(Vec::as_slice),
        ]
    }
}

/// Stable references resolved to indices in the immutable document's tables.
#[derive(Debug, Clone)]
pub struct PreparedRig {
    pub(crate) surfaces: zipzi_eval::surface::Surfaces,
    layout: Arc<RigLayout>,
    binding: PreparedSkeleton,
    // No solver means the immutable bind pose already is the setup pose.
    solved_setup: Option<Vec<BoneWorld>>,
}

#[derive(Debug)]
struct RigLayout {
    solvers: Vec<super::constraints::Solver>,
    has_clipping: bool,
}

fn solver_outputs(solvers: &[super::constraints::Solver]) -> impl Iterator<Item = usize> + '_ {
    solvers
        .iter()
        .flat_map(|solver| solver.bound().1.bones.iter().copied())
}
impl PreparedRig {
    pub(crate) fn solver_outputs(&self) -> impl Iterator<Item = usize> + '_ {
        solver_outputs(&self.layout.solvers)
    }

    pub fn binding(&self) -> &PreparedSkeleton {
        &self.binding
    }
    fn topology(&self) -> &Topology {
        self.binding.topology()
    }
    pub fn bone_tree(&self) -> &BoneTree {
        &self.topology().tree
    }

    /// Setup-pose matrices in the author order of the rig bones.
    pub fn setup_worlds(&self) -> &[BoneWorld] {
        self.solved_setup
            .as_deref()
            .unwrap_or_else(|| self.bind_worlds())
    }

    /// Unconstrained reference matrices in the author order of the rig bones.
    pub fn skin_bind(&self) -> &[BoneWorld] {
        self.topology().skin_bind()
    }
    pub fn bind_worlds(&self) -> &[BoneWorld] {
        &self.topology().bind_worlds
    }

    pub(super) fn skin_layers(&self, pose: RigPoseInput<'_>) -> Result<Vec<usize>, Status> {
        self.topology().skin.layers(
            pose.skin_id,
            pose.channels.map_or(&[], |c| c.skins.as_slice()),
        )
    }

    /// The caller has verified that bone identities, order and other rig inputs
    /// match the admitted rig. Recompute both unconstrained and constrained setup.
    pub(crate) fn with_setup_edits(
        &self,
        rig: &Arc<Skeleton>,
        edits: impl IntoIterator<Item = usize>,
    ) -> Result<Self, Status> {
        Self::from_setup(
            self.surfaces.clone(),
            self.layout.clone(),
            self.binding.with_setup_edits(rig, edits)?,
        )
    }

    pub(crate) fn with_slot_setup<'a>(
        &self,
        rig: &Arc<Skeleton>,
        edits: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, Status> {
        let (binding, selection_changed) = self.binding.with_slot_setup(rig, edits)?;
        let mut next = Self {
            binding,
            ..self.clone()
        };
        // A path constraint can follow a different member at setup.
        if selection_changed && !self.layout.solvers.is_empty() {
            next.solved_setup = Some(next.pose_worlds(RigPoseInput::default())?);
        }
        Ok(next)
    }

    pub(crate) fn new(doc: &impl EvaluationModel, rig: &Arc<Skeleton>) -> Result<Self, Status> {
        let invalid =
            |detail: &str, id: &str| Status::error("INVALID_RIG", format!("{detail}: {id}"));
        for bone in &rig.bones {
            if let Some(part) = rig
                .bone_part(&bone.id)
                .filter(|id| doc.get_part(id).is_none())
            {
                return Err(invalid("Missing bone Part", part));
            }
        }
        let binding = PreparedSkeleton::new(
            rig,
            doc.transform_order()
                .iter()
                .map(|id| doc.get_transform(id).expect("ordered Warp")),
            doc.mesh_order()
                .iter()
                .map(|id| doc.get_mesh(id).expect("ordered Mesh")),
        )?;
        let topology = binding.topology();
        let bones = &topology.tree;
        let slot_indices = &topology.slot_indices;
        let grouped_meshes = doc.draw_order_groups().map(|groups| {
            groups
                .iter()
                .flat_map(|group| {
                    group
                        .items
                        .iter()
                        .map(|id| (id.as_str(), group.owner.as_str()))
                })
                .collect::<HashMap<_, _>>()
        });
        let mut has_clipping = false;
        let source_deform_targets: HashSet<_> = doc
            .skeletal_motions()
            .flat_map(|motion| motion.channels.source_deforms.keys().map(String::as_str))
            .collect();
        for (slot, owner) in rig.slots.iter().enumerate() {
            for member in &owner.members {
                let id = member.target_id();
                if let Some(ctrl) = member.control() {
                    if ctrl
                        .vertices
                        .iter()
                        .any(|p| !p.x.is_finite() || !p.y.is_finite())
                    {
                        return Err(invalid("Invalid control attachment", id));
                    }
                    if let super::ControlKind::Path {
                        closed,
                        constant_speed,
                        lengths,
                    } = &ctrl.kind
                    {
                        let n = ctrl.vertices.len();
                        let curves = n / 3 - usize::from(!closed && n >= 3);
                        if n % 3 != 0
                            || curves == 0
                            || (!constant_speed && lengths.len() < curves)
                            || lengths.iter().any(|v| !v.is_finite() || *v < 0.)
                            || lengths.windows(2).any(|w| w[1] < w[0])
                        {
                            return Err(invalid("Invalid path", id));
                        }
                    }
                    has_clipping |= matches!(ctrl.kind, super::ControlKind::Clipping { .. });
                    continue;
                }
                let mesh = doc
                    .get_mesh(id)
                    .ok_or_else(|| invalid("Missing attachment mesh", id))?;
                let part = rig
                    .bone_part(&rig.slots[slot].bone_id)
                    .ok_or_else(|| invalid("A slot with mesh attachments needs a Part", id))?;
                if mesh.part_id != part {
                    return Err(invalid(
                        "Attachment needs its own mesh in the slot bone's Part",
                        id,
                    ));
                }
                if grouped_meshes
                    .as_ref()
                    .is_some_and(|groups| groups.get(id) != Some(&part))
                {
                    return Err(invalid(
                        "Attachment must draw in the slot bone's Part group",
                        id,
                    ));
                }
                let uses_slot_space = mesh.parent() == rig.slots[slot].bone_id;
                let timeline = member.deform_source();
                if mesh.skinning.is_none()
                    && (mesh.has_frame_positions() || source_deform_targets.contains(timeline))
                    && !uses_slot_space
                {
                    return Err(invalid(
                        "Deform keys or sequence positions require the original attachment space",
                        id,
                    ));
                }
            }
        }
        super::animation::validate_clips(doc, Some(rig))?;
        // The projection is validated before the library and stage roots exist.
        // Bind ordered calls on the complete document, sharing one program.
        let ordered =
            |c: &super::RigConstraint| matches!(c.kind, super::ConstraintKind::Function { .. });
        let projection = doc.rig_is_projection();
        let functions = if !projection
            && rig
                .constraints
                .iter()
                .any(|c| ordered(c) || matches!(c.kind, super::ConstraintKind::Slider { .. }))
        {
            doc.ordered_program()?
        } else {
            None
        };
        let mut slider_programs = HashMap::new();
        for c in &rig.constraints {
            if matches!(c.kind, super::ConstraintKind::Slider { .. })
                && !slider_programs.contains_key(&c.target)
            {
                let clip = doc.slider_motion(&c.target).ok_or_else(|| {
                    Status::error(
                        "MISSING_SLIDER_MOTION",
                        format!("{} / {}", c.name, c.target),
                    )
                })?;
                let program = match functions.clone() {
                    Some(program) => program,
                    None => crate::state::function_data::slider_program(clip, rig, projection)?,
                };
                slider_programs.insert(
                    c.target.clone(),
                    (
                        program,
                        if clip.spine_zero_source_duration() {
                            0.
                        } else {
                            clip.duration
                        },
                    ),
                );
            }
        }
        let solvers = rig
            .constraints
            .iter()
            .zip(topology.constraints.iter())
            .filter(|(c, _)| !projection || !ordered(c))
            .map(|(c, step)| {
                super::constraints::Solver::compile(
                    c,
                    rig,
                    step,
                    bones.geometry(),
                    slot_indices,
                    slider_programs.get(&c.target),
                    functions.as_ref(),
                    doc,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        Self::from_setup(
            zipzi_eval::surface::Surfaces::prepare(rig, solver_outputs(&solvers), |id| {
                doc.get_transform(id)
            })?,
            Arc::new(RigLayout {
                solvers,
                has_clipping,
            }),
            binding,
        )
    }

    fn from_setup(
        surfaces: zipzi_eval::surface::Surfaces,
        layout: Arc<RigLayout>,
        binding: PreparedSkeleton,
    ) -> Result<Self, Status> {
        let mut prepared = Self {
            surfaces,
            layout,
            binding,
            solved_setup: None,
        };
        if !prepared.layout.solvers.is_empty() {
            prepared.solved_setup = Some(prepared.pose_worlds(RigPoseInput::default())?);
        }
        Ok(prepared)
    }

    /// Selected member index within each Slot, in document Slot order.
    pub fn slot_members(
        &self,
        skin_id: Option<&str>,
        slots: &[SlotSelection<'_>],
    ) -> Result<Vec<Option<usize>>, Status> {
        let mut result = Vec::with_capacity(self.topology().slots.len());
        self.select(skin_id, &[], None, slots, &mut result, None)?;
        Ok(result)
    }

    /// Selected member within each Slot after applying the pose's Skin layers and switches.
    pub fn pose_members(&self, pose: RigPoseInput<'_>) -> Result<Vec<Option<usize>>, Status> {
        let mut out = Vec::new();
        self.select(
            pose.skin_id,
            pose.channels.map_or(&[], |c| c.skins.as_slice()),
            pose.character_inputs,
            pose.slots,
            &mut out,
            None,
        )?;
        Ok(out)
    }

    fn select(
        &self,
        skin_id: Option<&str>,
        layers: &[String],
        driven: Option<&CharacterInputs>,
        slots: &[SlotSelection<'_>],
        selected: &mut Vec<Option<usize>>,
        choices: Option<&mut Vec<Option<usize>>>,
    ) -> Result<(), Status> {
        let skins = self.topology().skin.layers(skin_id, layers)?;
        self.topology().setup_choices(selected);
        let lower = driven
            .into_iter()
            .flat_map(|d| &d.slots)
            .map(|(slot, placeholder)| SlotSelection {
                slot_id: slot,
                placeholder_id: placeholder.as_deref(),
            });
        let overrides = lower
            .chain(slots.iter().copied())
            .map(|s| self.topology().attachment(s.slot_id, s.placeholder_id));
        self.topology().select(selected, &skins, overrides, choices)
    }

    pub fn pose_worlds(&self, input: RigPoseInput<'_>) -> Result<Vec<BoneWorld>, Status> {
        let mut worlds = Vec::new();
        self.solve(
            input,
            &mut worlds,
            &mut Default::default(),
            None,
            None,
            None,
            None,
            None,
        )?;
        Ok(worlds)
    }
    /// Setup and layer-specific bone activation, in native bone order.
    pub fn active_bones(&self, pose: RigPoseInput<'_>) -> Result<Vec<bool>, Status> {
        Ok(self.topology().skin.active(&self.skin_layers(pose)?))
    }
    /// Bones directly controlled by a mixed-in constraint in this pose.
    pub fn constrained_bones(&self, pose: RigPoseInput<'_>) -> Result<Vec<bool>, Status> {
        Ok(self
            .bone_constraint_effects(pose)?
            .into_iter()
            .map(|effect| effect.active)
            .collect())
    }

    /// Direct constraint effects in author bone order, using this pose's mixes and active skin.
    pub fn bone_constraint_effects(
        &self,
        pose: RigPoseInput<'_>,
    ) -> Result<Vec<BoneConstraintEffect>, Status> {
        if self.layout.solvers.iter().any(|s| s.writes_controls()) {
            let mut out = RigPoseChannels::default();
            if let Some(input) = pose.channels {
                out.constraints.clone_from(&input.constraints);
            }
            self.solve(
                pose,
                &mut Vec::new(),
                &mut Default::default(),
                None,
                None,
                None,
                None,
                Some(&mut out),
            )?;
            return self.resolved_effects(pose, Some(&out));
        }
        self.resolved_effects(pose, None)
    }
    fn resolved_effects(
        &self,
        pose: RigPoseInput<'_>,
        resolved: Option<&RigPoseChannels>,
    ) -> Result<Vec<BoneConstraintEffect>, Status> {
        let mut effects = Vec::new();
        if self.layout.solvers.is_empty() {
            return Ok(vec![
                BoneConstraintEffect::default();
                self.topology().lengths.len()
            ]);
        }
        let selected = self.pose_members(pose)?;
        self.capture_effects(pose, resolved, &selected, &mut Vec::new(), &mut effects)?;
        Ok(effects)
    }

    /// The frame path already selected the displayed slot members.
    pub(crate) fn capture_effects(
        &self,
        pose: RigPoseInput<'_>,
        resolved: Option<&RigPoseChannels>,
        selected: &[Option<usize>],
        active: &mut Vec<bool>,
        effects: &mut Vec<BoneConstraintEffect>,
    ) -> Result<(), Status> {
        let layers = self.skin_layers(pose)?;
        self.topology().skin.active_into(&layers, active);
        effects.clear();
        effects.resize(active.len(), BoneConstraintEffect::default());
        for solver in &self.layout.solvers {
            solver.mark_bone_constraint_effects(pose, self, selected, active, effects, resolved);
        }
        Ok(())
    }

    pub(super) fn member_timeline(&self, slot: usize, member: usize) -> &str {
        self.binding.rig().slots[slot].members[member].deform_source()
    }
    pub(super) fn slot_colors(&self, slot: usize) -> ([f32; 4], [f32; 3]) {
        let setup = &self.binding.rig().slots[slot];
        (setup.color, setup.dark_color.unwrap_or_default())
    }
    pub(super) fn member_id(&self, slot: usize, member: usize) -> &str {
        self.binding.rig().slots[slot].members[member].target_id()
    }
    pub(super) fn has_path(&self, slot: usize, member: Option<usize>) -> bool {
        member
            .and_then(|i| self.binding.rig().slots[slot].members[i].control())
            .is_some_and(|shape| matches!(shape.kind, super::ControlKind::Path { .. }))
    }

    /// Local poses read by a bone's world matrix in Modeling, before motion.
    pub(crate) fn setup_world_inputs(&self, bone: usize) -> Result<Vec<bool>, Status> {
        // An earlier bone-driven slider may enable a later zero-mix slider.
        if self.layout.solvers.iter().any(|s| s.writes_controls()) {
            return Ok(vec![true; self.topology().lengths.len()]);
        }
        let mut needed = vec![false; self.topology().lengths.len()];
        self.mark_ancestors(bone, &mut needed);
        if !self.layout.solvers.is_empty() {
            let pose = RigPoseInput::default();
            let selected = self.pose_members(pose)?;
            let active = self.active_bones(pose)?;
            for solver in self.layout.solvers.iter().rev() {
                solver.mark_setup_inputs(self, &selected, &active, &mut needed);
            }
        }
        Ok(needed)
    }

    pub(super) fn mark_ancestors(&self, bone: usize, needed: &mut [bool]) {
        let mut next = Some(bone);
        while let Some(i) = next {
            if needed[i] {
                break;
            }
            needed[i] = true;
            next = self.topology().tree.parent(i);
        }
    }

    pub(super) fn mark_path_inputs(
        &self,
        slot: usize,
        selected: &[Option<usize>],
        needed: &mut [bool],
    ) {
        self.mark_ancestors(self.slot_bone(slot), needed);
        if let Some(skinning) =
            selected[slot].and_then(|i| self.topology().slots[slot].members[i].skinning())
        {
            for bone in skinning.bone_indices() {
                self.mark_ancestors(bone, needed);
            }
        }
    }

    pub(super) fn slot_bone(&self, slot: usize) -> usize {
        self.topology().slots[slot].bone
    }
    pub(super) fn path_input(
        &self,
        slot: usize,
        selected: &[Option<usize>],
        worlds: &[BoneWorld],
        constraint: &str,
    ) -> PosedControlPath {
        let bone = self.slot_bone(slot);
        let mut bone_worlds = HashMap::from([(bone, worlds[bone])]);
        if let Some(weights) =
            selected[slot].and_then(|i| self.topology().slots[slot].members[i].skinning())
        {
            for bone in weights.bone_indices() {
                bone_worlds.entry(bone).or_insert(worlds[bone]);
            }
        }
        PosedControlPath {
            slot,
            constraint: Some(constraint.to_owned()),
            points: Vec::new(),
            bone_worlds,
        }
    }

    pub(crate) fn collect_displayed_paths(
        &self,
        selected: &[Option<usize>],
        worlds: &[BoneWorld],
        channels: Option<&RigPoseChannels>,
        paths: &mut Vec<PosedControlPath>,
    ) -> Result<(), Status> {
        for (slot, &member) in selected.iter().enumerate() {
            if !self.has_path(slot, member) {
                continue;
            }
            let mut control = ControlPoints::default();
            if self
                .control_points(slot, selected, worlds, channels, &mut control)?
                .is_some()
            {
                paths.push(PosedControlPath {
                    slot,
                    constraint: None,
                    points: control.points,
                    bone_worlds: Default::default(),
                });
            }
        }
        Ok(())
    }

    pub(super) fn control_points(
        &self,
        target: usize,
        selected: &[Option<usize>],
        worlds: &[BoneWorld],
        channels: Option<&RigPoseChannels>,
        control: &mut ControlPoints,
    ) -> Result<Option<&super::ControlKind>, Status> {
        let Some(i) = selected[target] else {
            return Ok(None);
        };
        let a = &self.binding.rig().slots[target].members[i];
        let Some(shape) = a.control() else {
            return Ok(None);
        };
        let slot = &self.topology().slots[target];
        let offsets = channels
            .and_then(|c| c.source_deforms.get(a.deform_source()))
            .map(Vec::as_slice);
        control.evaluate(a, slot.members[i].skinning(), slot.bone, worlds, offsets)?;
        Ok(Some(&shape.kind))
    }
    pub(crate) fn apply_clipping(
        &self,
        pose: RigPoseInput<'_>,
        worlds: &[BoneWorld],
        prepared: &crate::evaluation::PreparedEvaluation,
        frame: &mut DrawableFrame,
    ) -> Result<(), Status> {
        use super::ControlKind::Clipping;
        use crate::evaluation::DrawingMember;
        use zipzi_contract::evaluation::PolygonClip;

        if !self.layout.has_clipping {
            return Ok(());
        }
        let active = self.active_bones(pose)?;
        let mut order = vec![DrawingMember::Group { part: 0, group: 0 }];
        let mut current: Option<(PolygonClip, Option<usize>)> = None;
        while let Some(member) = order.pop() {
            let slot = match member {
                DrawingMember::Group { group, .. } => {
                    order.extend(
                        prepared
                            .drawing_members(group, frame)
                            .into_iter()
                            .map(|row| row.0),
                    );
                    continue;
                }
                DrawingMember::Slot(slot) => slot,
                DrawingMember::Mesh(mesh) => {
                    if let Some((clip, _)) = &mut current {
                        clip.drawables.push(mesh);
                    }
                    continue;
                }
            };
            let plan = &self.topology().slots[slot];
            let selected = frame.slot_members[slot].filter(|_| active[plan.bone]);
            let starts_clip = selected.is_some_and(|i| {
                self.binding.rig().slots[slot].members[i]
                    .control()
                    .is_some_and(|shape| matches!(shape.kind, Clipping { .. }))
            });
            if let Some((clip, _)) = &mut current {
                if let Some(Attachment::Mesh(mesh)) = selected.map(|i| &plan.members[i]) {
                    let mesh = *mesh;
                    clip.drawables.push(mesh);
                }
            }
            if current.as_ref().is_some_and(|(_, end)| *end == Some(slot)) {
                let (clip, _) = current.take().unwrap();
                if !clip.drawables.is_empty() {
                    frame.polygon_clips.push(clip);
                }
            }
            if current.is_none() && starts_clip {
                let mut control = ControlPoints::default();
                let Some(Clipping {
                    end_slot,
                    convex,
                    inverse,
                }) = self.control_points(
                    slot,
                    &frame.slot_members,
                    worlds,
                    pose.channels,
                    &mut control,
                )?
                else {
                    unreachable!("selected clipping attachment")
                };
                let vertices: Vec<_> = control
                    .points
                    .iter()
                    .map(|p| Vec2::new(p[0] as f32, p[1] as f32))
                    .collect();
                if vertices
                    .iter()
                    .any(|p| !p.x.is_finite() || !p.y.is_finite())
                {
                    return Err(Status::error(
                        "INVALID_BONE_POSE",
                        &self.binding.rig().slots[slot].id,
                    ));
                }
                current = Some((
                    PolygonClip {
                        vertices,
                        convex: *convex,
                        inverse: *inverse,
                        drawables: Vec::new(),
                    },
                    end_slot.as_ref().map(|id| self.topology().slot_indices[id]),
                ));
            }
        }
        if let Some((clip, _)) = current.filter(|(clip, _)| !clip.drawables.is_empty()) {
            frame.polygon_clips.push(clip);
        }
        Ok(())
    }

    /// Advance physics against the complete animated pose, in constraint order.
    pub fn advance_physics(
        &self,
        input: RigPoseInput<'_>,
        time: f64,
        state: &mut super::SkeletalPhysics,
    ) -> Result<HashMap<String, BonePhysicsOffset>, Status> {
        self.advance_physics_observed(input, time, state, None)
    }

    /// Capture simulation-time reads without advancing the same history twice.
    pub fn advance_physics_observed(
        &self,
        input: RigPoseInput<'_>,
        time: f64,
        state: &mut super::SkeletalPhysics,
        functions: Option<&mut super::RigFunctionTrace>,
    ) -> Result<HashMap<String, BonePhysicsOffset>, Status> {
        let mut next = state.clone();
        let output = self.advance_physics_in_transaction(input, time, &mut next, functions)?;
        *state = next;
        Ok(output)
    }

    /// Integrate unpublished state. On failure the caller must discard or
    /// roll back the transaction, including all constraints already visited.
    pub fn advance_physics_in_transaction(
        &self,
        input: RigPoseInput<'_>,
        time: f64,
        state: &mut super::SkeletalPhysics,
        functions: Option<&mut super::RigFunctionTrace>,
    ) -> Result<HashMap<String, BonePhysicsOffset>, Status> {
        if !time.is_finite() || time < 0. {
            return Err(Status::error(
                "INVALID_PHYSICS_STEP",
                "Expected nonnegative finite time",
            ));
        }
        let mut output = HashMap::new();
        let mut step = super::constraints::PhysicsStep {
            state,
            time,
            output: &mut output,
        };
        self.solve(
            input,
            &mut Vec::new(),
            &mut Default::default(),
            Some(&mut step),
            functions,
            None,
            None,
            None,
        )?;
        Ok(output)
    }
    fn solve(
        &self,
        input: RigPoseInput<'_>,
        worlds: &mut Vec<BoneWorld>,
        scratch: &mut zipzi_eval::constraints::Workspace,
        simulation: Option<&mut super::constraints::PhysicsStep>,
        mut functions: Option<&mut super::RigFunctionTrace>,
        mut trace: Option<&mut Vec<zipzi_contract::spatial::AppliedConstraint>>,
        mut paths: Option<&mut Vec<PosedControlPath>>,
        mut appearance: Option<&mut RigPoseChannels>,
    ) -> Result<(), Status> {
        let base = input.locals.unwrap_or(self.topology().tree.setup());
        let topology = self.topology();
        if self.layout.solvers.is_empty() {
            scratch.locals.clear();
            if topology.tree.has_motion_spaces() {
                scratch.locals.extend_from_slice(base);
            }
            return topology.tree.evaluate_into(base, worlds);
        }
        let selected = self.pose_members(input)?;
        let layers = self.skin_layers(input)?;
        let active = topology.skin.active(&layers);
        let mut pending = HashMap::new();
        let mut traced_bones = 0;
        zipzi_eval::constraints::solve(
            &topology.tree,
            &topology.lengths,
            base,
            &mut scratch.locals,
            worlds,
            self.layout.solvers.iter().map(|s| s.bound()),
            &active,
            &layers,
            None,
            simulation,
            |position, kinematics, simulation| {
                let solver = &self.layout.solvers[position];
                let Some(kinematics) = kinematics else {
                    if let Some(t) = functions.as_deref_mut() {
                        t.position = position;
                        t.disabled.push(solver.bound().0.id.clone());
                    }
                    return Ok(());
                };
                let mut pose = super::constraints::Pose {
                    incoming: input.channels,
                    driven: input.character_inputs,
                    pending: &mut pending,
                    kinematics,
                };
                if let Some(t) = functions.as_deref_mut() {
                    t.position = position;
                }
                let entries = trace.as_ref().map_or(0, |t| t.len());
                solver.apply(
                    input,
                    &mut pose,
                    self,
                    &selected,
                    &active,
                    &mut scratch.control,
                    &mut scratch.path,
                    simulation,
                    functions.as_deref_mut(),
                    trace.as_deref_mut(),
                    paths.as_deref_mut(),
                    appearance.as_deref_mut(),
                )?;
                if let Some(row) = trace.as_ref().and_then(|t| t.get(entries)) {
                    traced_bones += row.bone_ids.len();
                    if traced_bones > 16384 {
                        return Err(Status::error(
                            "RESOURCE_LIMIT",
                            "Constraint trace exceeds 16384 bone references",
                        ));
                    }
                }
                Ok(())
            },
        )
    }
    fn can_use_setup_worlds(&self, input: RigPoseInput<'_>, trace: bool, paths: bool) -> bool {
        !self.bone_tree().has_motion_spaces()
            && input.locals.is_none()
            && input.character_inputs.is_none()
            && input.channels.is_none()
            && input.skin_id.is_none()
            && input.slots.is_empty()
            && !trace
            && !(paths && self.layout.solvers.iter().any(|s| s.is_path()))
    }

    /// Capture the path geometry for authoring together with the solved bones and slot selection.
    pub fn pose_with_paths(&self, input: RigPoseInput<'_>) -> Result<DisplayedRigPose<'_>, Status> {
        let mut paths = Vec::new();
        let mut scratch = zipzi_eval::constraints::Workspace::default();
        let worlds = if self.can_use_setup_worlds(input, false, true) {
            std::borrow::Cow::Borrowed(self.setup_worlds())
        } else {
            let mut worlds = Vec::new();
            self.solve(
                input,
                &mut worlds,
                &mut scratch,
                None,
                None,
                None,
                Some(&mut paths),
                None,
            )?;
            std::borrow::Cow::Owned(worlds)
        };
        let slot_members = self.pose_members(input)?;
        self.collect_displayed_paths(&slot_members, &worlds, input.channels, &mut paths)?;
        let mut skin_worlds = Vec::new();
        self.bone_tree()
            .skin_worlds(&worlds, &scratch.locals, &mut skin_worlds);
        Ok(DisplayedRigPose {
            skin_worlds,
            worlds,
            paths,
            slot_members,
        })
    }

    pub(crate) fn frame_worlds<'a>(
        &'a self,
        input: RigPoseInput<'_>,
        worlds: &'a mut Vec<BoneWorld>,
        scratch: &mut RigWorkspace,
        functions: Option<&mut super::RigFunctionTrace>,
        trace: Option<&mut Vec<zipzi_contract::spatial::AppliedConstraint>>,
        paths: Option<&mut Vec<PosedControlPath>>,
        appearance: &mut Option<RigPoseChannels>,
    ) -> Result<&'a mut [BoneWorld], Status> {
        if appearance.is_some() || self.layout.solvers.iter().any(|s| s.writes_appearance()) {
            let out = appearance.get_or_insert_with(Default::default);
            if let Some(input) = input.channels {
                out.constraints.clone_from(&input.constraints);
                out.colors.clone_from(&input.colors);
                out.dark_colors.clone_from(&input.dark_colors);
                out.sequences
                    .extend(input.sequences.iter().map(|(k, v)| (k.clone(), *v)));
            }
        }
        if let (Some(inputs), Some(out)) = (input.character_inputs, appearance.as_mut()) {
            for (id, values) in &inputs.slot_colors {
                for (i, &v) in values.components.iter().enumerate() {
                    let Some(v) = v else { continue };
                    let weight = input.channels.map_or(0., |c| c.color_weight(id, i));
                    if weight == 1. {
                        continue;
                    }
                    let (component, setup) = if i < 4 {
                        (
                            &mut out.colors.entry(id.clone()).or_insert(values.light)[i],
                            values.light[i],
                        )
                    } else {
                        (
                            &mut out.dark_colors.entry(id.clone()).or_insert(values.dark)[i - 4],
                            values.dark[i - 4],
                        )
                    };
                    *component =
                        zipzi_eval::function::character_color(setup, *component, v, weight);
                }
            }
        }
        if appearance.is_none()
            && self.can_use_setup_worlds(
                input,
                functions.is_some() || trace.is_some(),
                paths.is_some(),
            )
        {
            worlds.clear();
            scratch.solver.locals.clear();
            worlds.extend_from_slice(self.setup_worlds());
            return Ok(worlds);
        }
        self.solve(
            input,
            worlds,
            &mut scratch.solver,
            None,
            functions,
            trace,
            paths,
            appearance.as_mut(),
        )?;
        Ok(worlds)
    }
    /// Resolve linked timeline identity once. Unslotted meshes use their own ID.
    pub(crate) fn mesh_timeline(&self, index: usize) -> Option<&str> {
        let (slot, member) = self.topology().mesh_members[index]?;
        Some(self.member_timeline(slot, member))
    }

    pub fn evaluate_mesh_geometry(
        &self,
        index: usize,
        mesh: &crate::Mesh,
        worlds: &[BoneWorld],
        points: &mut [Vec2],
        channels: Option<&RigPoseChannels>,
    ) -> Result<(), Status> {
        let source = self.mesh_timeline(index).unwrap_or(&mesh.id);
        let frame = mesh.sequence_index(channels.and_then(|c| c.sequences.get(source)).copied());
        let offsets = RigPoseChannels::offsets(channels, source, &mesh.id);
        if mesh.skinning.is_none() {
            zipzi_eval::skinning::RigidMeshGeometry::resolve(mesh, frame, offsets)?
                .apply(&mesh.base_positions, points);
            return Ok(());
        }
        self.skin_mesh(index, mesh, worlds, points, offsets)
    }

    pub(crate) fn skin_mesh(
        &self,
        slot: usize,
        mesh: &crate::Mesh,
        worlds: &[BoneWorld],
        positions: &mut [Vec2],
        offsets: [Option<&[f32]>; 2],
    ) -> Result<(), Status> {
        let Some(plan) = self.binding.mesh_skinning(slot) else {
            return Ok(());
        };
        let binding = mesh
            .skinning
            .as_ref()
            .ok_or_else(|| Status::error("INVALID_SKINNING", &mesh.id))?;
        plan.pose(
            binding,
            &mesh.base_positions,
            self.skin_bind(),
            worlds,
            offsets,
            self.binding.same_binding(slot, binding),
        )
        .apply(positions)?;
        if !zipzi_eval::geometry::positions_finite(positions) {
            return Err(Status::error("INVALID_BONE_POSE", &mesh.id));
        }
        Ok(())
    }

    pub(crate) fn mesh_is_active(&self, mesh: usize, selected: &[Option<usize>]) -> bool {
        self.topology().mesh_members[mesh]
            .is_none_or(|(slot, member)| selected[slot] == Some(member))
    }

    pub(crate) fn mesh_slot(&self, mesh: usize) -> Option<usize> {
        self.topology().mesh_members[mesh].map(|(slot, _)| slot)
    }

    pub(crate) fn sample_slot_orders(
        &self,
        driven: Option<&CharacterInputs>,
        channels: Option<&RigPoseChannels>,
        out: &mut Vec<i32>,
    ) -> Result<(), Status> {
        self.topology().slot_orders(
            self.binding.rig(),
            [
                driven.map(|d| &d.slot_order),
                channels.map(|c| &c.draw_order),
            ]
            .into_iter()
            .flatten(),
            out,
        )
    }

    pub(crate) fn apply(
        &self,
        input: RigPoseInput<'_>,
        frame: &mut DrawableFrame,
        scratch: &mut RigWorkspace,
        include_hidden: bool,
        channels: Option<&RigPoseChannels>,
    ) -> Result<(), Status> {
        self.select(
            input.skin_id,
            input.channels.map_or(&[], |c| c.skins.as_slice()),
            input.character_inputs,
            input.slots,
            &mut scratch.selected,
            Some(&mut scratch.placeholders),
        )?;
        frame.slot_members.clone_from(&scratch.selected);
        for (slot_index, slot) in self.topology().slots.iter().enumerate() {
            for plan in slot.members.iter() {
                let Attachment::Mesh(mesh) = *plan else {
                    continue;
                };
                let slot = &self.binding.rig().slots[slot_index];
                let d = &mut frame.drawables[mesh];
                let active = self.mesh_is_active(mesh, &scratch.selected);
                d.enabled &= active;
                if !active {
                    // Keep vertex slots and mask references stable across skin switches. No
                    // triangles contribute to a mask and Glue ignores the omitted attachment.
                    d.visible = false;
                    d.opacity = 0.;
                    d.indices = scratch.empty_indices.clone();
                    if !include_hidden {
                        d.positions.fill(Vec2::default());
                        continue;
                    }
                }
                let color = channels
                    .and_then(|ch| ch.colors.get(&slot.id))
                    .unwrap_or(&slot.color);
                d.opacity *= color[3];
                d.visible &= d.opacity != 0.;
                for (out, factor) in d.multiply_color[..3].iter_mut().zip(color) {
                    *out *= factor;
                }
                d.dark_color = channels
                    .and_then(|ch| ch.dark_colors.get(&slot.id))
                    .copied()
                    .unwrap_or(slot.dark_color.unwrap_or_default());
                if d.enabled || include_hidden {
                    if d.positions
                        .iter()
                        .any(|p| !p.x.is_finite() || !p.y.is_finite())
                    {
                        return Err(Status::error("INVALID_BONE_POSE", &d.id));
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Default, Debug)]
pub(crate) struct RigWorkspace {
    pub(crate) solver: zipzi_eval::constraints::Workspace,
    empty_indices: std::sync::Arc<[u32]>,
    pub(crate) selected: Vec<Option<usize>>,
    pub(crate) placeholders: Vec<Option<usize>>,
}
