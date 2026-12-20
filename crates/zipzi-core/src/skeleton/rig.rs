use std::collections::{HashMap, HashSet};
use std::sync::Arc;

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

#[derive(Debug, Clone)]
struct SlotPlan {
    members: Vec<MemberPlan>,
    id: String,
    bone: usize,
}

#[derive(Debug, Clone, Copy)]
struct SlotSetup {
    draw_order: i32,
    color: [f32; 4],
    dark_color: [f32; 3],
    placeholder: Option<usize>,
}

#[derive(Debug, Clone)]
struct MemberPlan {
    id: String,
    timeline: String,
    mesh: Option<usize>,
    control: Option<super::ControlShape>,
    skinning: Option<super::skinning::PreparedSkinning>,
}

#[derive(Clone, Debug)]
struct MeshSkinningPlan {
    bind_source: std::sync::Weak<super::MeshSkinning>,
    skinning: super::skinning::PreparedSkinning,
    deform_source: Option<String>,
}

impl SlotSetup {
    fn new(
        slot: &super::Slot,
        index: usize,
        placeholders: &HashMap<String, (usize, usize)>,
    ) -> Result<Self, Status> {
        if !slot.color.iter().all(|v| (0.0..=1.0).contains(v)) {
            return Err(Status::error(
                "INVALID_RIG",
                format!("Invalid slot color: {}", slot.id),
            ));
        }
        let dark_color = slot.dark_color.unwrap_or([0.0; 3]);
        if !dark_color.iter().all(|v| (0.0..=1.0).contains(v)) {
            return Err(Status::error(
                "INVALID_RIG",
                format!("Invalid slot dark color: {}", slot.id),
            ));
        }
        let placeholder = slot
            .setup_placeholder_id
            .as_ref()
            .map(|id| {
                placeholders
                    .get(id)
                    .filter(|(owner, _)| *owner == index)
                    .map(|(_, key)| *key)
                    .ok_or_else(|| {
                        Status::error("INVALID_RIG", format!("Invalid setup placeholder: {id}"))
                    })
            })
            .transpose()?;
        Ok(Self {
            draw_order: slot.draw_order,
            color: slot.color,
            dark_color,
            placeholder,
        })
    }
}

/// Local geometry supplied by the active image sequence and imported deform track.
pub struct RigidMeshGeometry<'a> {
    positions: Option<&'a [Vec2]>,
    offsets: Option<&'a [f32]>,
}

impl<'a> RigidMeshGeometry<'a> {
    pub fn resolve(
        mesh: &'a crate::Mesh,
        source: &str,
        index: Option<usize>,
        channels: Option<&'a RigPoseChannels>,
    ) -> Result<Self, Status> {
        // A skinned mesh always uses its bind points.
        if mesh.skinning.is_some() {
            return Ok(Self {
                positions: None,
                offsets: None,
            });
        }
        let positions =
            index.and_then(|i| mesh.sequence.as_ref()?.frames.get(i)?.positions.as_deref());
        let offsets = channels
            .and_then(|c| c.source_deforms.get(source))
            .map(Vec::as_slice);
        let count = mesh.vertex_ids.len();
        if positions.is_some_and(|p| p.len() != count)
            || offsets.is_some_and(|p| p.len() != count * 2)
        {
            return Err(Status::error("INVALID_DEFORM", &mesh.id));
        }
        Ok(Self { positions, offsets })
    }
    pub(crate) fn apply(&self, mesh: &crate::Mesh, points: &mut [Vec2]) {
        if self.positions.is_some() || self.offsets.is_some() {
            for (i, p) in points.iter_mut().enumerate() {
                *p = self.position(i, mesh.base_positions[i], *p);
            }
        }
    }

    pub fn position(&self, index: usize, setup: Vec2, shaped: Vec2) -> Vec2 {
        let mut p = self.positions.map_or(shaped, |positions| {
            let frame = positions[index];
            Vec2::new(
                frame.x + (shaped.x - setup.x),
                frame.y + (shaped.y - setup.y),
            )
        });
        if let Some(offsets) = self.offsets {
            p.x += offsets[index * 2];
            p.y += offsets[index * 2 + 1];
        }
        p
    }
}

/// Stable references resolved to indices in the immutable document's tables.
#[derive(Debug, Clone)]
pub struct PreparedRig {
    layout: Arc<RigLayout>,
    slot_setup: Arc<[SlotSetup]>,
    lengths: Vec<f32>,
    bones: BoneTree,
    setup_worlds: Vec<BoneWorld>,
    bind_worlds: Vec<BoneWorld>,
}

#[derive(Debug)]
struct RigLayout {
    solvers: Vec<super::constraints::Solver>,
    mesh_skinning: Vec<Option<MeshSkinningPlan>>,
    mesh_members: Vec<Option<(usize, usize)>>,
    slot_indices: HashMap<String, usize>,
    slots: Vec<SlotPlan>,
    has_clipping: bool,
    placeholders: HashMap<String, (usize, usize)>,
    skin_indices: HashMap<String, usize>,
    skins: Vec<HashMap<usize, usize>>,
    default_skin: Option<usize>,
    setup_skins: Vec<String>,
    required: Vec<bool>,
    skin_bones: Vec<Vec<usize>>,
}

impl PreparedRig {
    pub fn bone_tree(&self) -> &BoneTree {
        &self.bones
    }

    /// Setup-pose matrices in the author order of the rig bones.
    pub fn setup_worlds(&self) -> &[BoneWorld] {
        &self.setup_worlds
    }

    /// Unconstrained reference matrices in the author order of the rig bones.
    pub fn bind_worlds(&self) -> &[BoneWorld] {
        &self.bind_worlds
    }

    pub(super) fn setup_skins(&self) -> &[String] {
        &self.layout.setup_skins
    }

    /// The caller has verified that bone identities, order and other rig inputs
    /// match the admitted rig. Recompute both unconstrained and constrained setup.
    pub(crate) fn with_setup_edits<'a>(
        &self,
        edits: impl IntoIterator<Item = (usize, &'a super::Bone)>,
    ) -> Result<Self, Status> {
        let mut bones = self.bones.clone();
        let mut lengths = self.lengths.clone();
        for (slot, bone) in edits {
            if !bone.setup.is_finite() || !bone.length.is_finite() {
                return Err(Status::error("INVALID_BONE_SETUP", &bone.id));
            }
            bones.set_setup(slot, bone.setup);
            lengths[slot] = bone.length;
        }
        let bind_worlds = bones.evaluate(bones.setup())?;
        Self::from_setup(
            self.layout.clone(),
            self.slot_setup.clone(),
            bones,
            lengths,
            bind_worlds,
        )
    }

    pub(crate) fn with_slot_setup<'a>(
        &self,
        edits: impl IntoIterator<Item = &'a super::Slot>,
    ) -> Result<Self, Status> {
        let mut next = self.clone();
        let setup = Arc::make_mut(&mut next.slot_setup);
        let mut selection_changed = false;
        for slot in edits {
            let i = self.layout.slot_indices[&slot.id];
            let value = SlotSetup::new(slot, i, &self.layout.placeholders)?;
            selection_changed |= value.placeholder != setup[i].placeholder;
            setup[i] = value;
        }
        // A path constraint can follow a different member at setup.
        if selection_changed && !self.layout.solvers.is_empty() {
            next.setup_worlds = next.pose_worlds(RigPoseInput::default())?;
        }
        Ok(next)
    }

    pub(crate) fn new(
        doc: &impl EvaluationModel,
        rig: &Skeleton,
        mesh_indices: &HashMap<String, usize>,
    ) -> Result<Self, Status> {
        let invalid =
            |detail: &str, id: &str| Status::error("INVALID_RIG", format!("{detail}: {id}"));
        for bone in &rig.bones {
            let part = rig.bone_part(&bone.id).expect("bone owner");
            if doc.get_part(part).is_none() {
                return Err(invalid("Missing bone Part", part));
            }
            if let Some(parent) = &bone.parent_id {
                if rig.bone_part(parent).is_some_and(|owner| owner != part) {
                    return Err(Status::error("BONE_PARENT_PART_MISMATCH", &bone.id));
                }
            }
        }
        let bones = BoneTree::prepare(&rig.bones)?;
        let bind_worlds = bones.evaluate(bones.setup())?;
        let bone_indices: HashMap<_, _> = rig
            .bones
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id.as_str(), i))
            .collect();
        let mut mesh_skinning = vec![None; mesh_indices.len()];
        for (slot, id) in doc.mesh_order().iter().enumerate() {
            let mesh = doc.get_mesh(id).expect("ordered Mesh");
            if let Some(binding) = &mesh.skinning {
                if mesh.parent_id.is_some()
                    || binding
                        .vertices
                        .iter()
                        .flat_map(|vertex| &vertex.influences)
                        .any(|influence| {
                            rig.bone_part(&influence.bind.bone_id) != Some(mesh.part_id.as_str())
                        })
                {
                    return Err(invalid(
                        "Skinned Mesh needs model space in its bones' Part",
                        id,
                    ));
                }
                mesh_skinning[slot] = Some(MeshSkinningPlan {
                    bind_source: Arc::downgrade(binding),
                    skinning: super::skinning::PreparedSkinning::new(
                        &mesh.id,
                        &mesh.vertex_ids,
                        binding,
                        &bone_indices,
                    )?,
                    deform_source: None,
                });
            }
        }
        let mut slot_indices = HashMap::new();
        let mut placeholders = HashMap::new();
        let mut slots = Vec::with_capacity(rig.slots.len());
        let mut slot_setup = Vec::with_capacity(rig.slots.len());
        for (i, slot) in rig.slots.iter().enumerate() {
            slot_indices.insert(slot.id.clone(), i);
            let &bone = bone_indices
                .get(slot.bone_id.as_str())
                .ok_or_else(|| invalid("Unknown slot bone", &slot.bone_id))?;
            for placeholder in &slot.placeholders {
                let index = placeholders.len();
                placeholders.insert(placeholder.id.clone(), (i, index));
            }
            slot_setup.push(SlotSetup::new(slot, i, &placeholders)?);
            slots.push(SlotPlan {
                members: Vec::with_capacity(slot.members.len()),
                id: slot.id.clone(),
                bone,
            });
        }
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
        let mut member_indices = HashMap::new();
        let mut has_clipping = false;
        let source_deform_targets: HashSet<_> = doc
            .skeletal_motions()
            .flat_map(|motion| motion.channels.source_deforms.keys().map(String::as_str))
            .collect();
        let mut mesh_members = vec![None; mesh_indices.len()];
        for (slot, owner) in rig.slots.iter().enumerate() {
            for (local_index, member) in owner.members.iter().enumerate() {
                let id = member.target_id();
                if member_indices.insert(id, (slot, local_index)).is_some() {
                    return Err(invalid("Duplicate slot member", id));
                }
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
                    if let super::ControlKind::Clipping { end_slot, .. } = &ctrl.kind {
                        has_clipping = true;
                        if end_slot
                            .as_ref()
                            .is_some_and(|end| !slot_indices.contains_key(end))
                        {
                            return Err(invalid("Unknown clipping end slot", id));
                        }
                    }
                    let skinning = ctrl
                        .skinning
                        .as_ref()
                        .map(|v| {
                            super::skinning::PreparedSkinning::new(
                                id,
                                &ctrl.vertex_ids,
                                v,
                                &bone_indices,
                            )
                        })
                        .transpose()?;
                    slots[slot].members.push(MemberPlan {
                        id: id.to_owned(),
                        timeline: id.to_owned(),
                        mesh: None,
                        control: Some(ctrl.clone()),
                        skinning,
                    });
                    continue;
                }
                let mesh = doc
                    .get_mesh(id)
                    .ok_or_else(|| invalid("Missing attachment mesh", id))?;
                let part = rig
                    .bone_part(&rig.slots[slot].bone_id)
                    .expect("slot bone owner");
                if mesh.part_id != part {
                    return Err(invalid(
                        "Attachment needs its own mesh in the slot bone's Part",
                        id,
                    ));
                }
                if let Some(crate::SpaceParentId::Bone(parent)) = &mesh.parent_id {
                    if rig.bone_part(parent) != Some(part) {
                        return Err(Status::error("BONE_PARENT_PART_MISMATCH", id));
                    }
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
                let mesh_slot = *mesh_indices
                    .get(id)
                    .ok_or_else(|| invalid("Missing mesh in document order", id))?;
                mesh_members[mesh_slot] = Some((slot, local_index));
                if let Some(plan) = &mut mesh_skinning[mesh_slot] {
                    plan.deform_source = Some(timeline.to_owned());
                } else if (mesh.has_frame_positions() || source_deform_targets.contains(timeline))
                    && !uses_slot_space
                {
                    return Err(invalid(
                        "Deform keys or sequence positions require the original attachment space",
                        id,
                    ));
                }
                slots[slot].members.push(MemberPlan {
                    timeline: timeline.to_owned(),
                    id: id.to_owned(),
                    mesh: Some(mesh_slot),
                    control: None,
                    skinning: None,
                });
            }
        }
        let mut skin_indices = HashMap::new();
        let mut skins = Vec::with_capacity(rig.skins.len());
        for (i, skin) in rig.skins.iter().enumerate() {
            skin_indices.insert(skin.id.clone(), i);
            let mut entries = HashMap::new();
            for entry in &skin.entries {
                let &slot = slot_indices
                    .get(&entry.slot_id)
                    .ok_or_else(|| invalid("Unknown skin slot", &entry.slot_id))?;
                let &(owner, key) = placeholders
                    .get(&entry.placeholder_id)
                    .ok_or_else(|| invalid("Unknown skin placeholder", &entry.placeholder_id))?;
                let &(member_owner, member_index) = member_indices
                    .get(entry.target_id.as_str())
                    .ok_or_else(|| invalid("Unknown skin attachment", &entry.target_id))?;
                if owner != slot
                    || member_owner != slot
                    || entries.insert(key, member_index).is_some()
                {
                    return Err(invalid("Conflicting skin entry", &entry.placeholder_id));
                }
            }
            skins.push(entries);
        }
        let default_skin = rig
            .default_skin_id
            .as_ref()
            .map(|id| {
                skin_indices
                    .get(id)
                    .copied()
                    .ok_or_else(|| invalid("Invalid default skin", id))
            })
            .transpose()?;
        if let Some(id) = rig
            .setup_skins
            .iter()
            .find(|id| !skin_indices.contains_key(*id))
        {
            return Err(invalid("Invalid setup skin", id));
        }
        let constraint_ids: HashSet<_> = rig
            .constraints
            .iter()
            .map(|constraint| &constraint.id)
            .collect();
        for ids in rig.skin_constraints.values() {
            if let Some(id) = ids.iter().find(|id| !constraint_ids.contains(id)) {
                return Err(invalid("Unknown skin constraint", id));
            }
        }
        let mut required = vec![false; rig.bones.len()];
        for id in &rig.skin_required {
            required[*bone_indices
                .get(id.as_str())
                .ok_or_else(|| invalid("Unknown skin bone", id))?] = true;
        }
        let mut skin_bones = vec![Vec::new(); rig.skins.len()];
        for (skin, ids) in &rig.skin_bones {
            let s = *skin_indices
                .get(skin)
                .ok_or_else(|| invalid("Unknown skin", skin))?;
            for id in ids {
                let mut i = Some(
                    *bone_indices
                        .get(id.as_str())
                        .ok_or_else(|| invalid("Unknown skin bone", id))?,
                );
                while let Some(b) = i {
                    skin_bones[s].push(b);
                    i = bones.parents[b];
                }
            }
            skin_bones[s].sort_unstable();
            skin_bones[s].dedup();
        }
        for source in rig.members().filter_map(|m| m.timeline_source()) {
            if !member_indices.contains_key(source) {
                return Err(invalid("Unknown linked attachment", source));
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
            .filter(|c| !projection || !ordered(c))
            .map(|c| {
                super::constraints::Solver::compile(
                    c,
                    rig,
                    &bones,
                    &bone_indices,
                    &slot_indices,
                    slider_programs.get(&c.target),
                    functions.as_ref(),
                    doc,
                )
            })
            .collect::<Result<_, _>>()?;
        let layout = Arc::new(RigLayout {
            solvers,
            required,
            skin_bones,
            mesh_skinning,
            mesh_members,
            slot_indices,
            slots,
            has_clipping,
            placeholders,
            skins,
            skin_indices,
            default_skin,
            setup_skins: rig.setup_skins.clone(),
        });
        let lengths = rig.bones.iter().map(|b| b.length).collect();
        Self::from_setup(layout, slot_setup.into(), bones, lengths, bind_worlds)
    }

    fn from_setup(
        layout: Arc<RigLayout>,
        slot_setup: Arc<[SlotSetup]>,
        bones: BoneTree,
        lengths: Vec<f32>,
        bind_worlds: Vec<BoneWorld>,
    ) -> Result<Self, Status> {
        let setup_worlds = if layout.solvers.is_empty() {
            bind_worlds.clone()
        } else {
            Vec::new()
        };
        let mut prepared = Self {
            layout,
            slot_setup,
            lengths,
            bones,
            bind_worlds,
            setup_worlds,
        };
        if !prepared.layout.solvers.is_empty() {
            prepared.setup_worlds = prepared.pose_worlds(RigPoseInput::default())?;
        }
        Ok(prepared)
    }

    /// Selected member index within each Slot, in document Slot order.
    pub fn slot_members(
        &self,
        skin_id: Option<&str>,
        slots: &[SlotSelection<'_>],
    ) -> Result<Vec<Option<usize>>, Status> {
        let mut result = Vec::with_capacity(self.layout.slots.len());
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
        let mut skins = Vec::new();
        let setup = if skin_id.is_none() && layers.is_empty() {
            self.layout.setup_skins.as_slice()
        } else {
            &[]
        };
        for s in setup
            .iter()
            .map(String::as_str)
            .chain(skin_id)
            .chain(layers.iter().map(String::as_str))
        {
            skins.push(
                *self
                    .layout
                    .skin_indices
                    .get(s)
                    .ok_or_else(|| Status::error("MISSING_RIG_SKIN", s))?,
            );
        }
        selected.clear();
        selected.extend(self.slot_setup.iter().map(|s| s.placeholder));
        let lower = driven
            .into_iter()
            .flat_map(|d| &d.slots)
            .map(|(slot, placeholder)| SlotSelection {
                slot_id: slot,
                placeholder_id: placeholder.as_deref(),
            });
        for selection in lower.chain(slots.iter().copied()) {
            let &slot = self
                .layout
                .slot_indices
                .get(selection.slot_id)
                .ok_or_else(|| Status::error("MISSING_RIG_SLOT", selection.slot_id))?;
            selected[slot] = selection
                .placeholder_id
                .map(|id| {
                    self.layout
                        .placeholders
                        .get(id)
                        .filter(|(s, _)| *s == slot)
                        .map(|(_, p)| *p)
                        .ok_or_else(|| Status::error("INVALID_RIG_PLACEHOLDER", id))
                })
                .transpose()?;
        }
        if let Some(choices) = choices {
            choices.clone_from(selected);
        }
        for (i, key) in selected.iter_mut().enumerate() {
            let bone = self.layout.slots[i].bone;
            if self.layout.required[bone]
                && !skins
                    .iter()
                    .any(|s| self.layout.skin_bones[*s].binary_search(&bone).is_ok())
            {
                *key = None;
                continue;
            }
            *key = key.and_then(|k| {
                skins
                    .iter()
                    .rev()
                    .find_map(|&s| self.layout.skins[s].get(&k))
                    .or_else(|| {
                        self.layout
                            .default_skin
                            .and_then(|s| self.layout.skins[s].get(&k))
                    })
                    .copied()
            });
        }
        Ok(())
    }

    pub fn pose_worlds(&self, input: RigPoseInput<'_>) -> Result<Vec<BoneWorld>, Status> {
        let mut worlds = Vec::new();
        self.solve(
            input,
            None,
            &mut worlds,
            &mut Vec::new(),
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
        let layers = pose.channels.map_or(&[][..], |c| c.skins.as_slice());
        let setup = if pose.skin_id.is_none() && layers.is_empty() {
            self.layout.setup_skins.as_slice()
        } else {
            &[]
        };
        let mut active: Vec<_> = self.layout.required.iter().map(|v| !v).collect();
        for id in setup
            .iter()
            .map(String::as_str)
            .chain(pose.skin_id)
            .chain(layers.iter().map(String::as_str))
        {
            let &skin = self
                .layout
                .skin_indices
                .get(id)
                .ok_or_else(|| Status::error("MISSING_RIG_SKIN", id))?;
            for &b in &self.layout.skin_bones[skin] {
                active[b] = true;
            }
        }
        Ok(active)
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
                None,
                &mut Vec::new(),
                &mut Vec::new(),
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
    pub(crate) fn resolved_effects(
        &self,
        pose: RigPoseInput<'_>,
        resolved: Option<&RigPoseChannels>,
    ) -> Result<Vec<BoneConstraintEffect>, Status> {
        let mut effects = vec![BoneConstraintEffect::default(); self.lengths.len()];
        if !self.layout.solvers.is_empty() {
            let selected = self.pose_members(pose)?;
            let active = self.active_bones(pose)?;
            for solver in &self.layout.solvers {
                solver.mark_bone_constraint_effects(
                    pose,
                    self,
                    &selected,
                    &active,
                    &mut effects,
                    resolved,
                );
            }
        }
        Ok(effects)
    }

    pub(super) fn member_timeline(&self, slot: usize, member: usize) -> &str {
        &self.layout.slots[slot].members[member].timeline
    }
    pub(super) fn slot_colors(&self, slot: usize) -> ([f32; 4], [f32; 3]) {
        let setup = &self.slot_setup[slot];
        (setup.color, setup.dark_color)
    }
    pub(super) fn member_id(&self, slot: usize, member: usize) -> &str {
        &self.layout.slots[slot].members[member].id
    }
    pub(super) fn has_path(&self, slot: usize, member: Option<usize>) -> bool {
        member
            .and_then(|i| self.layout.slots[slot].members[i].control.as_ref())
            .is_some_and(|shape| matches!(shape.kind, super::ControlKind::Path { .. }))
    }

    /// Local poses read by a bone's world matrix in Modeling, before motion.
    pub(crate) fn setup_world_inputs(&self, bone: usize) -> Result<Vec<bool>, Status> {
        // An earlier bone-driven slider may enable a later zero-mix slider.
        if self.layout.solvers.iter().any(|s| s.writes_controls()) {
            return Ok(vec![true; self.lengths.len()]);
        }
        let mut needed = vec![false; self.lengths.len()];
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
            next = self.bones.parents[i];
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
            selected[slot].and_then(|i| self.layout.slots[slot].members[i].skinning.as_ref())
        {
            for bone in skinning.bone_indices() {
                self.mark_ancestors(bone, needed);
            }
        }
    }

    pub(super) fn slot_bone(&self, slot: usize) -> usize {
        self.layout.slots[slot].bone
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
            selected[slot].and_then(|i| self.layout.slots[slot].members[i].skinning.as_ref())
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
            if let Some((points, ..)) = self.control_points(slot, selected, worlds, channels)? {
                paths.push(PosedControlPath {
                    slot,
                    constraint: None,
                    points,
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
    ) -> Result<Option<(Vec<[f64; 2]>, &super::ControlKind, BoneWorld)>, Status> {
        let Some(i) = selected[target] else {
            return Ok(None);
        };
        let a = &self.layout.slots[target].members[i];
        let Some(shape) = &a.control else {
            return Ok(None);
        };
        let slot = worlds[self.layout.slots[target].bone];
        let mut points = shape.vertices.clone();
        let offsets = channels
            .and_then(|c| c.source_deforms.get(&a.timeline))
            .map(Vec::as_slice);
        let points = if let Some(skinning) = &a.skinning {
            skinning.apply(
                shape.skinning.as_ref().expect("prepared control skinning"),
                worlds,
                &mut points,
                [offsets, None],
                None,
            )?;
            points.iter().map(|p| [p.x.into(), p.y.into()]).collect()
        } else {
            if offsets.is_some_and(|v| v.len() != points.len() * 2) {
                return Err(Status::error("INVALID_DEFORM", &a.id));
            }
            points
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    slot.point([
                        f64::from(p.x + offsets.map_or(0., |v| v[2 * i])),
                        f64::from(p.y + offsets.map_or(0., |v| v[2 * i + 1])),
                    ])
                })
                .collect()
        };
        Ok(Some((points, &shape.kind, slot)))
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
            let plan = &self.layout.slots[slot];
            let selected = frame.slot_members[slot].map(|i| &plan.members[i]);
            let selected = selected.filter(|_| active[plan.bone]);
            let starts_clip = selected.is_some_and(|member| {
                member
                    .control
                    .as_ref()
                    .is_some_and(|shape| matches!(shape.kind, Clipping { .. }))
            });
            if let Some((clip, _)) = &mut current {
                if let Some(mesh) = selected.and_then(|member| member.mesh) {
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
                let Some((
                    points,
                    Clipping {
                        end_slot,
                        convex,
                        inverse,
                    },
                    _,
                )) = self.control_points(slot, &frame.slot_members, worlds, pose.channels)?
                else {
                    unreachable!("selected clipping attachment")
                };
                let vertices: Vec<_> = points
                    .iter()
                    .map(|p| Vec2::new(p[0] as f32, p[1] as f32))
                    .collect();
                if vertices
                    .iter()
                    .any(|p| !p.x.is_finite() || !p.y.is_finite())
                {
                    return Err(Status::error("INVALID_BONE_POSE", &plan.id));
                }
                current = Some((
                    PolygonClip {
                        vertices,
                        convex: *convex,
                        inverse: *inverse,
                        drawables: Vec::new(),
                    },
                    end_slot.as_ref().map(|id| self.layout.slot_indices[id]),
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
        if !time.is_finite() || time < 0. {
            return Err(Status::error(
                "INVALID_PHYSICS_STEP",
                "Expected nonnegative finite time",
            ));
        }
        let mut next = state.clone();
        let mut output = HashMap::new();
        let mut step = super::constraints::PhysicsStep {
            state: &mut next,
            time,
            output: &mut output,
        };
        self.solve(
            input,
            None,
            &mut Vec::new(),
            &mut Vec::new(),
            Some(&mut step),
            functions,
            None,
            None,
            None,
        )?;
        *state = next;
        Ok(output)
    }
    fn solve(
        &self,
        input: RigPoseInput<'_>,
        bound: Option<&PlaybackRig>,
        worlds: &mut Vec<BoneWorld>,
        locals: &mut Vec<BoneLocal>,
        mut simulation: Option<&mut super::constraints::PhysicsStep>,
        mut functions: Option<&mut super::RigFunctionTrace>,
        mut trace: Option<&mut Vec<zipzi_contract::spatial::AppliedConstraint>>,
        mut paths: Option<&mut Vec<PosedControlPath>>,
        mut appearance: Option<&mut RigPoseChannels>,
    ) -> Result<(), Status> {
        let base = input.locals.unwrap_or(self.bones.setup());
        self.bones.evaluate_into(base, worlds)?;
        if !self.layout.solvers.is_empty() {
            locals.clear();
            locals.extend_from_slice(base);
            let mut pose = super::constraints::Pose {
                terminal_path: false,
                incoming: input.channels,
                driven: input.character_inputs,
                pending: Default::default(),
                tree: &self.bones,
                lengths: &self.lengths,
                authored_locals: base,
                locals,
                worlds,
            };
            let dynamic;
            let (selected, active) = if let Some(bound) = bound {
                (&bound.selected, &bound.active)
            } else {
                dynamic = (self.pose_members(input)?, self.active_bones(input)?);
                (&dynamic.0, &dynamic.1)
            };
            let mut traced_bones = 0;
            for (position, solver) in self.layout.solvers.iter().enumerate() {
                if let Some(t) = functions.as_deref_mut() {
                    t.position = position;
                }
                pose.terminal_path = bound.is_some_and(|b| b.terminal_path == Some(position));
                let entries = trace.as_ref().map_or(0, |t| t.len());
                solver.apply(
                    input,
                    &mut pose,
                    self,
                    selected,
                    active,
                    simulation.as_deref_mut(),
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
            }
            if worlds.iter().any(|w| {
                w.origin
                    .iter()
                    .chain(&w.x_axis)
                    .chain(&w.y_axis)
                    .any(|v| !v.is_finite())
            }) {
                return Err(Status::error(
                    "INVALID_BONE_POSE",
                    "Non-finite constrained transform",
                ));
            }
        }
        Ok(())
    }
    fn can_use_setup_worlds(&self, input: RigPoseInput<'_>, trace: bool, paths: bool) -> bool {
        input.locals.is_none()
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
        let worlds = if self.can_use_setup_worlds(input, false, true) {
            std::borrow::Cow::Borrowed(self.setup_worlds.as_slice())
        } else {
            let mut worlds = Vec::new();
            self.solve(
                input,
                None,
                &mut worlds,
                &mut Vec::new(),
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
        Ok(DisplayedRigPose {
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
    ) -> Result<&'a [BoneWorld], Status> {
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
                    *component = if weight == 0. {
                        v
                    } else {
                        (*component + (v - setup) * (1. - weight)).clamp(0., 1.)
                    };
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
            return Ok(&self.setup_worlds);
        }
        self.solve(
            input,
            None,
            worlds,
            &mut scratch.locals,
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
        let (slot, member) = self.layout.mesh_members[index]?;
        Some(&self.layout.slots[slot].members[member].timeline)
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
        RigidMeshGeometry::resolve(mesh, source, frame, channels)?.apply(mesh, points);
        self.skin_mesh(index, mesh, worlds, points, channels)
    }

    pub(crate) fn skin_mesh(
        &self,
        slot: usize,
        mesh: &crate::Mesh,
        worlds: &[BoneWorld],
        positions: &mut [Vec2],
        channels: Option<&RigPoseChannels>,
    ) -> Result<(), Status> {
        let Some(plan) = &self.layout.mesh_skinning[slot] else {
            return Ok(());
        };
        let offsets = |id: &str| {
            channels
                .and_then(|ch| ch.deforms.get(id))
                .map(Vec::as_slice)
        };
        let binding = mesh
            .skinning
            .as_ref()
            .ok_or_else(|| Status::error("INVALID_SKINNING", &mesh.id))?;
        let offsets = [
            plan.deform_source
                .as_ref()
                .and_then(|id| channels?.source_deforms.get(id))
                .map(Vec::as_slice),
            offsets(&mesh.id),
        ];
        if plan.bind_source.as_ptr() == Arc::as_ptr(binding)
            && offsets.iter().all(Option::is_none)
            && positions == mesh.base_positions.as_slice()
        {
            plan.skinning.apply_bind_points(worlds, positions);
        } else {
            plan.skinning.apply(
                binding,
                worlds,
                positions,
                offsets,
                Some((&mesh.base_positions, &self.bind_worlds)),
            )?;
        }
        if positions
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
        {
            return Err(Status::error("INVALID_BONE_POSE", &mesh.id));
        }
        Ok(())
    }

    pub(crate) fn mesh_is_active(&self, mesh: usize, selected: &[Option<usize>]) -> bool {
        self.layout.mesh_members[mesh].is_none_or(|(slot, member)| selected[slot] == Some(member))
    }

    pub(crate) fn mesh_slot(&self, mesh: usize) -> Option<usize> {
        self.layout.mesh_members[mesh].map(|(slot, _)| slot)
    }

    pub(crate) fn sample_slot_orders(
        &self,
        driven: Option<&CharacterInputs>,
        channels: Option<&RigPoseChannels>,
        out: &mut Vec<i32>,
    ) -> Result<(), Status> {
        out.clear();
        out.extend(self.slot_setup.iter().map(|slot| slot.draw_order));
        for orders in [
            driven.map(|d| &d.slot_order),
            channels.map(|c| &c.draw_order),
        ]
        .into_iter()
        .flatten()
        {
            for (id, value) in orders {
                let slot = self
                    .layout
                    .slot_indices
                    .get(id)
                    .ok_or_else(|| Status::error("INVALID_DRAW_ORDER", id))?;
                out[*slot] = *value;
            }
        }
        Ok(())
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
        for (slot_index, slot) in self.layout.slots.iter().enumerate() {
            for plan in &slot.members {
                let Some(mesh) = plan.mesh else { continue };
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
                    .unwrap_or(&self.slot_setup[slot_index].color);
                d.opacity *= color[3];
                d.visible &= d.opacity != 0.;
                for (out, factor) in d.multiply_color[..3].iter_mut().zip(color) {
                    *out *= factor;
                }
                d.dark_color = channels
                    .and_then(|ch| ch.dark_colors.get(&slot.id))
                    .copied()
                    .unwrap_or(self.slot_setup[slot_index].dark_color);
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
    locals: Vec<BoneLocal>,
    empty_indices: std::sync::Arc<[u32]>,
    pub(crate) selected: Vec<Option<usize>>,
    pub(crate) placeholders: Vec<Option<usize>>,
}

/// A fixed set of attachments under the setup skins. The associated rig is
/// retained so pre-resolved member indices cannot be used on another rig.
pub struct PlaybackRig {
    terminal_path: Option<usize>,
    rig: Arc<PreparedRig>,
    selected: Vec<Option<usize>>,
    active: Vec<bool>,
}

impl PlaybackRig {
    pub fn bind(rig: Arc<PreparedRig>, slots: &[SlotSelection<'_>]) -> Result<Self, Status> {
        let pose = RigPoseInput {
            slots,
            ..Default::default()
        };
        Ok(Self {
            terminal_path: super::constraints::Solver::terminal_path(
                &rig.layout.solvers,
                &rig.bones,
            ),
            selected: rig.pose_members(pose)?,
            active: rig.active_bones(pose)?,
            rig,
        })
    }

    /// Solve at the supplied local pose with caller-owned reusable storage.
    /// Skin changes require a new binding.
    pub fn evaluate_into(
        &self,
        locals: &[BoneLocal],
        channels: &RigPoseChannels,
        worlds: &mut Vec<BoneWorld>,
        scratch: &mut Vec<BoneLocal>,
    ) -> Result<(), Status> {
        if !channels.skins.is_empty() {
            return Err(Status::error("INVALID_RIG_SKIN", "Expected setup skins"));
        }
        let input = RigPoseInput {
            locals: Some(locals),
            channels: Some(channels),
            ..Default::default()
        };
        self.rig.solve(
            input,
            Some(self),
            worlds,
            scratch,
            None,
            None,
            None,
            None,
            None,
        )
    }
}
