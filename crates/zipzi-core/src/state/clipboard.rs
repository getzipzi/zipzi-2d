//! A clipboard retains immutable source records. Only selected records are read
//! from that snapshot on paste. Collections, locks and shared targets are live.
use super::*;
use crate::model_validation::organization::{
    lifecycle::{mapped, new_id, unique},
    OrganizationChanges,
};
use std::collections::HashSet;

mod deformation;
mod library;
mod metadata;
mod placement;
mod properties;
mod resources;
mod rig;
mod simulation;
mod special;
mod tracks;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PasteDestination {
    #[default]
    Original,
    Part(String),
    Bone(String),
    Deformer(String),
    DrawingGroup {
        source: String,
        target: String,
    },
    ControlledBones(Vec<String>),
    BlendBindings(Vec<String>),
    MotionTracks(String),
    Each(Vec<PasteDestination>),
    ParameterGroup(String),
    MotionGroup(String),
    Expression(String),
    ModelParameterGroup(String),
    CdiCombinedSet(String),
    PoseGroup(String),
    PoseEntry(String),
    PhysicsGroup(String),
    PhysicsNode {
        group: String,
        node: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Domain {
    Modeling,
    Special,
    Metadata,
    Library,
    Pose,
    Physics,
}

#[derive(Clone, Debug)]
pub struct ObjectClipboard {
    source: DocumentState,
    objects: Vec<String>,
    domain: Domain,
}

#[derive(Debug, Clone, Default)]
pub struct PasteOutcome {
    pub copied_ids: BTreeMap<String, String>,
    pub additional_batches: Vec<BTreeMap<String, String>>,
    pub changed_bindings: Vec<String>,
    pub controlled_bones: Vec<String>,
    pub constraint_target: String,
    pub constraint_paths: Vec<String>,
    pub solve_position: usize,
    pub created: usize,
    pub affected_skins: Vec<String>,
    pub shared_physics_parameters: Vec<String>,
    pub shared_glue_endpoints: Vec<String>,
    pub detached_meshes: Vec<String>,
    pub external_drawing_members: Vec<String>,
}

impl DocumentState {
    pub fn capture_objects(&self, selected: &[String]) -> Result<ObjectClipboard, Status> {
        if selected.is_empty() {
            return Err(Status::error("INVALID_SELECTION", "Select objects to copy"));
        }
        let model = self.content.model();
        let mut roots = BTreeSet::new();
        let mut independent = HashSet::new();
        for id in selected {
            if self.part(id).is_some()
                || self.mesh(id).is_some()
                || self.transform(id).is_some()
                || self.offscreen(id).is_some()
                || self.parameter_group(id).is_some()
                || self.parameter(id).is_some()
            {
                roots.insert(id.clone());
            } else if self.glue(id).is_some()
                || self.bone(id).is_some()
                || self.slot(id).is_some()
                || self.skin(id).is_some()
                || self.asset(id).is_some()
                || self.attachment(id).is_some()
            {
                independent.insert(id.clone());
            }
        }
        if roots.is_empty() && independent.is_empty() {
            if let Some(clipboard) = self.capture_special(selected)? {
                return Ok(clipboard);
            }
            if let Some(clipboard) = self.capture_metadata(selected)? {
                return Ok(clipboard);
            }
            if let Some(clipboard) = self.capture_simulation(selected)? {
                return Ok(clipboard);
            }
            if let Some(objects) = self.capture_library(selected)? {
                return Ok(ObjectClipboard {
                    source: self.clone(),
                    objects,
                    domain: Domain::Library,
                });
            }
        }
        let mut owned = if roots.is_empty() {
            vec![]
        } else {
            model.organization_subtree(&roots.into_iter().collect::<Vec<_>>())?
        };
        let parts: HashSet<_> = owned
            .iter()
            .filter(|id| self.part(id).is_some())
            .cloned()
            .collect();
        let mut nested = HashSet::new();
        let ranked_len = owned.len();
        for record in self.content.bones.ordered() {
            if parts.contains(record.part_id.as_str()) {
                independent.insert(record.bone.id.clone());
            }
        }
        for slot in self.content.slots.ordered() {
            if model
                .bone_part(&slot.bone_id)
                .is_some_and(|part| parts.contains(part))
            {
                independent.insert(slot.id.clone());
            }
            if independent.contains(&slot.id) {
                nested.extend(slot.placeholders.iter().map(|p| p.id.clone()));
                for member in &slot.members {
                    if let Some(id) = member.mesh_id() {
                        owned.push(id.to_owned());
                    } else {
                        nested.insert(member.target_id().to_owned());
                    }
                }
            }
        }
        // Re-rank after expanding Slot candidates. The selection order only
        // determines the post-paste primary object, never allocation order.
        if owned.len() != ranked_len {
            owned.sort();
            owned.dedup();
            owned = model.organization_subtree(&owned)?;
        }
        owned.extend(
            self.bone_order()
                .iter()
                .chain(self.slot_order())
                .chain(self.skin_order())
                .chain(model.ordered_glue_ids().iter())
                .chain(self.asset_order())
                .chain(self.package_attachments().iter().map(|a| &a.id))
                .filter(|id| independent.contains(*id))
                .cloned(),
        );
        let included: HashSet<_> = owned.iter().cloned().collect();
        for entry in self.display_info().parameters.iter().flatten() {
            if let CdiParameterEntry::Unresolved {
                group_id: Some(group),
                runtime_id,
                ..
            } = entry
            {
                if !included.contains(group) {
                    continue;
                }
                return Err(Status::error(
                    "UNRESOLVED_PARAMETER_COPY_CONFLICT",
                    format!("Repair {runtime_id} in {group} before copying"),
                ));
            }
        }
        for id in &owned {
            if let Some(offscreen) = self.offscreen(id) {
                if !included.contains(&offscreen.part_id) && owned.len() != 1 {
                    return Err(Status::error("UNSUPPORTED_OBJECT_COPY", id));
                }
            }
            model.organization_unlocked(id)?;
            if let Some(binding) = model.binding_for_mesh(id) {
                nested.insert(binding.id.clone());
            }
            if let Some(binding) = model.binding_for_scene(id) {
                nested.insert(binding.id.clone());
            }
            nested.extend(
                model
                    .iter_blend_bindings_for_target(id)
                    .map(|b| b.id.clone()),
            );
            if let Some(glue) = self.glue(id) {
                nested.extend(glue.pairs.iter().map(|p| p.id.clone()));
            }
        }
        for id in &nested {
            model.authoring_unlocked(id)?;
        }
        // Axes and samples can be individually locked even when the user
        // copied an ancestor from a collapsed tree.
        for child in model.binding_identities() {
            if (included.contains(&child.owner) || nested.contains(&child.owner))
                && self.editor_state().get(&child.id).locked
            {
                return Err(Status::error("OBJECT_LOCKED", &child.id));
            }
        }
        for id in selected {
            if !included.contains(id)
                && !nested.contains(id)
                && !model
                    .binding_identity(id)
                    .is_some_and(|b| nested.contains(&b.owner) || included.contains(&b.owner))
            {
                return Err(Status::error("UNSUPPORTED_OBJECT_COPY", id));
            }
        }
        ConversionLimits::default()
            .check_conversion(owned.len(), scene_payload(&model, &included))?;
        Ok(ObjectClipboard {
            source: self.clone(),
            objects: owned,
            domain: Domain::Modeling,
        })
    }
}

impl DocumentBuilder {
    pub fn paste_objects(
        &mut self,
        clipboard: &ObjectClipboard,
        destination: &PasteDestination,
        previous: &BTreeMap<String, String>,
        suffix: &str,
    ) -> Result<PasteOutcome, Status> {
        let mut outcome = PasteOutcome::default();
        self.write(|this| {
            outcome = clipboard.install(this, destination, previous, suffix)?;
            Ok(())
        })?;
        Ok(outcome)
    }
}

impl ObjectClipboard {
    fn install(
        &self,
        builder: &mut DocumentBuilder,
        destination: &PasteDestination,
        previous: &BTreeMap<String, String>,
        suffix: &str,
    ) -> Result<PasteOutcome, Status> {
        let source = &self.source;
        if source.id() != builder.content.id
            && !(self.domain == Domain::Modeling
                && self.objects.iter().all(|id| {
                    source.mesh(id).is_some()
                        || source.parameter(id).is_some()
                        || source.asset(id).is_some()
                }))
        {
            return Err(Status::error(
                "CROSS_DOCUMENT_PASTE",
                "Paste into the source document",
            ));
        }
        if let PasteDestination::Each(targets) = destination {
            return self.install_each(builder, targets, previous, suffix);
        }
        if self.domain == Domain::Modeling && matches!(destination, PasteDestination::Deformer(_)) {
            return self.install_deformation(builder, destination, previous, suffix);
        }
        match self.domain {
            Domain::Special => return self.install_special(builder, destination, suffix),
            Domain::Modeling => {}
            Domain::Metadata => {
                return self.install_metadata(builder, destination, previous, suffix)
            }
            Domain::Library => return self.install_library(builder, destination, previous, suffix),
            Domain::Pose | Domain::Physics => {
                return self.install_simulation(builder, destination, previous, suffix)
            }
        }
        let frozen = source.content.model();
        let current = builder.content.model();
        let mut outcome = PasteOutcome {
            created: self.objects.len(),
            ..Default::default()
        };
        let mut plan = OrganizationChanges::default();
        let mut scene = vec![];
        let mut roots = vec![];
        let mut glues = vec![];
        let mut parameters = vec![];
        for id in &self.objects {
            plan.copied.insert(id.clone(), new_id());
        }
        let part = match destination {
            PasteDestination::DrawingGroup {
                source: owner,
                target: id,
            } => {
                let group = source
                    .resolved_drawing_groups()
                    .into_iter()
                    .find(|g| &g.owner == owner)
                    .ok_or_else(|| Status::error("MISSING_DRAWING_GROUP", owner))?;
                if owner == id
                    || owner.is_empty()
                    || group.items.is_empty()
                    || group
                        .items
                        .iter()
                        .any(|item| !plan.copied.contains_key(item))
                    || plan.copied.contains_key(owner)
                    || builder.part(id).is_none()
                    || !current
                        .resolved_drawing_groups()
                        .iter()
                        .any(|g| &g.owner == id && g.items.is_empty())
                    || builder.content.parts.ordered().any(|p| &p.parent_id == id)
                    || builder.content.meshes.ordered().any(|m| &m.part_id == id)
                    || builder.content.transforms.ordered().any(|t| t.part() == id)
                    || builder
                        .content
                        .bones
                        .ordered()
                        .any(|b| b.part_id.as_str() == id)
                {
                    return Err(Status::error("DRAWING_TARGET_NOT_EMPTY", id));
                }
                builder.authoring_unlocked(id)?;
                Some(id.as_str())
            }
            PasteDestination::Part(id) => {
                if builder.part(id).is_none() {
                    return Err(Status::error("MISSING_PART", id));
                }
                builder.authoring_unlocked(id)?;
                Some(id.as_str())
            }
            PasteDestination::ParameterGroup(id) => {
                if current.get_parameter_group(id).is_none() {
                    return Err(Status::error("MISSING_CDI_GROUP", id));
                }
                current.organization_unlocked(id)?;
                None
            }
            PasteDestination::Bone(_) | PasteDestination::Original => None,
            _ => return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", &self.objects[0])),
        };
        if let [id] = self.objects.as_slice() {
            if let Some(offscreen) = source.offscreen(id) {
                let target =
                    part.ok_or_else(|| Status::error("CHOOSE_OFFSCREEN_PART", &offscreen.name))?;
                if current.offscreen_for_part(target).is_some() {
                    return Err(Status::error("OFFSCREEN_DESTINATION_OCCUPIED", target));
                }
            }
        }
        let slot_parent = match destination {
            PasteDestination::Bone(parent)
                if self.objects.iter().any(|id| source.slot(id).is_some()) =>
            {
                builder
                    .bone(parent)
                    .ok_or_else(|| Status::error("MISSING_BONE", parent))?;
                builder.authoring_unlocked(parent)?;
                Some(parent.as_str())
            }
            _ => None,
        };
        for id in &self.objects {
            let parameter = source.parameter(id).is_some() || source.parameter_group(id).is_some();
            let compatible = match destination {
                PasteDestination::Original => true,
                PasteDestination::Bone(parent) if slot_parent.is_some() => {
                    if let Some(slot) = source.slot(id) {
                        if frozen.bone_part(&slot.bone_id) != current.bone_part(parent) {
                            return Err(Status::error("BONE_PARENT_PART_MISMATCH", id));
                        }
                        true
                    } else {
                        source
                            .slot_for_mesh(id)
                            .is_some_and(|s| plan.copied.contains_key(&s.id))
                    }
                }
                PasteDestination::Bone(_) => source.bone(id).is_some(),
                PasteDestination::ParameterGroup(_) => parameter,
                PasteDestination::Part(_) | PasteDestination::DrawingGroup { .. } => {
                    // Skeletal records travel with their Part. A bare Slot or
                    // bone cannot be moved into another Part by organization alone.
                    let rig_part = frozen
                        .bone_part(id)
                        .or_else(|| source.slot(id).and_then(|s| frozen.bone_part(&s.bone_id)));
                    frozen.scene_organization_owner(id).is_some()
                        || rig_part.is_some_and(|p| plan.copied.contains_key(p))
                }
                _ => false,
            };
            if !compatible {
                return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", id));
            }
            if source.asset(id).is_some() || source.attachment(id).is_some() {
                continue;
            }
            if parameter {
                parameters.push(id.clone());
            } else if let Some(glue) = source.glue(id) {
                for endpoint in [&glue.mesh_a_id, &glue.mesh_b_id]
                    .into_iter()
                    .filter_map(|r| r.resolved_id())
                {
                    if !plan.copied.contains_key(endpoint) {
                        let mesh = builder
                            .mesh(endpoint)
                            .ok_or_else(|| Status::error("MISSING_MESH", endpoint))?;
                        outcome.shared_glue_endpoints.push(mesh.name.clone());
                    }
                }
                glues.push(id.clone());
            } else if source.skin(id).is_none() && source.slot(id).is_none() {
                let owner = frozen
                    .organization_owner(id)
                    .or_else(|| frozen.bone_part(id));
                if !owner.is_some_and(|p| plan.copied.contains_key(p)) {
                    if let Some(parent) = owner.filter(|_| part.is_none()) {
                        if builder.part(parent).is_none() {
                            return Err(Status::error("MISSING_PART", parent));
                        }
                        builder.authoring_unlocked(parent)?;
                    }
                    roots.push(id.clone());
                }
                if let Some(parent) = source
                    .scene_deformer_parent(id)
                    .filter(|p| !p.is_empty() && !plan.copied.contains_key(*p))
                {
                    if let Some(t) = source.transform(parent) {
                        if builder.transform(parent).is_none() {
                            return Err(Status::error(
                                "MISSING_TRANSFORM",
                                format!("{} ({parent})", t.name),
                            ));
                        }
                    } else if builder.bone(parent).is_none() {
                        return Err(Status::error("MISSING_BONE", parent));
                    }
                    builder.authoring_unlocked(parent)?;
                }
                // Weighted meshes can have a structural owner distinct from
                // both the geometry parent and the bones used for skinning.
                if let Some(owner) = source
                    .hierarchy_order()
                    .mesh_bone_owners
                    .get(id)
                    .filter(|owner| !plan.copied.contains_key(*owner))
                {
                    if builder.bone(owner).is_none() {
                        return Err(Status::error("MISSING_BONE", owner));
                    }
                    builder.authoring_unlocked(owner)?;
                }
                scene.push(id.clone());
            }
        }
        let bone_parent = match destination {
            PasteDestination::Bone(parent) if slot_parent.is_none() => {
                Some(self.bone_parent(builder, parent)?)
            }
            _ => None,
        };
        let mut hierarchy = if scene.is_empty() {
            current.hierarchy_order().clone()
        } else {
            frozen.copy_scene_records(&mut plan, &scene, &roots, part, &current)?
        };
        if !glues.is_empty() {
            frozen.copy_glue_records(&mut plan, &glues, &current)?;
            hierarchy.glues = current.ordered_glue_ids();
            insert_batch(&mut hierarchy.glues, &glues, &plan.copied, previous, false);
        }
        self.copy_metadata(
            builder,
            &mut plan,
            &parameters,
            destination,
            previous,
            suffix,
        )?;
        self.copy_drawing(builder, &mut plan, previous, &mut outcome, destination)?;
        let map = &plan.copied;
        let delta = &mut plan.delta;
        delta.rotation_bone_copies.clear();
        let mut names = Names::new(builder, suffix);
        for p in &mut delta.parts {
            names.assign(&p.parent_id, &mut p.name);
        }
        for t in &mut delta.transforms {
            t.name = names.next(t.part(), &t.name);
            if let Some(skin) = &mut t.warp_skinning {
                remap_weights(&mut Arc::make_mut(skin).binding, map);
            }
        }
        for o in &mut delta.offscreens {
            if self.objects.len() == 1 {
                let status = current.validate_offscreen(o);
                if !status.is_ok() {
                    return Err(if status.code == "INVALID_LENGTH" {
                        Status::error("OFFSCREEN_BINDING_MISMATCH", &o.part_id)
                    } else {
                        status
                    });
                }
            }
            names.assign(&o.part_id, &mut o.name);
        }
        for g in &mut delta.glues {
            names.assign("glues", &mut g.name);
        }
        for (old, m) in scene
            .iter()
            .filter(|id| source.mesh(id).is_some())
            .zip(&mut delta.meshes)
        {
            names.assign(&m.part_id, &mut m.name);
            if let Some(id) = m
                .texture_asset_id
                .resolved_id()
                .filter(|id| !map.contains_key(*id) && builder.asset(id).is_none())
            {
                return Err(Status::error(
                    "MISSING_TEXTURE",
                    format!("{}: {id}", m.name),
                ));
            }
            m.texture_asset_id.remap(map);
            for frame in m.sequence.iter_mut().flat_map(|s| &mut s.frames) {
                if let Some(id) = map.get(&frame.asset) {
                    frame.asset.clone_from(id);
                } else if builder.asset(&frame.asset).is_none() {
                    return Err(Status::error("MISSING_TEXTURE", &frame.asset));
                }
            }
            for mask in &source.mesh(old).unwrap().masks {
                if !map.contains_key(mask) && builder.mesh(mask).is_none() {
                    return Err(Status::error(
                        "MISSING_MASK",
                        format!(
                            "{}: {}",
                            m.name,
                            source.mesh(mask).map_or(mask.as_str(), |m| &m.name)
                        ),
                    ));
                }
            }
            if let Some(skinning) = &mut m.skinning {
                for influence in skinning.vertices.iter().flat_map(|v| &v.influences) {
                    let bone = &influence.bind.bone_id;
                    if !map.contains_key(bone) && builder.bone(bone).is_none() {
                        return Err(Status::error(
                            "MISSING_BONE",
                            format!(
                                "{}: {}",
                                m.name,
                                source.bone(bone).map_or(bone.as_str(), |b| &b.name)
                            ),
                        ));
                    }
                }
                remap_weights(Arc::make_mut(skinning), map);
            }
            if let Some(owner) = source.hierarchy_order().mesh_bone_owners.get(old) {
                hierarchy
                    .mesh_bone_owners
                    .insert(m.id.clone(), mapped(map, owner));
            }
            if source
                .slot_for_mesh(old)
                .is_some_and(|slot| !map.contains_key(&slot.id))
            {
                outcome
                    .detached_meshes
                    .push(source.mesh(old).unwrap().name.clone());
            }
        }
        for axes in delta
            .bindings
            .iter_mut()
            .map(|b| &mut b.axes)
            .chain(delta.scene_bindings.iter_mut().map(|b| &mut b.axes))
            .chain(
                delta
                    .glues
                    .iter_mut()
                    .filter_map(|g| g.binding.as_mut().map(|b| &mut b.axes)),
            )
        {
            for axis in axes {
                axis.parameter_id = mapped(map, &axis.parameter_id);
            }
        }
        self.copy_resources(builder, map, previous, &mut names)?;
        builder.install_scene_delta(plan.delta)?;
        if &hierarchy != builder.hierarchy_order() {
            builder.set_hierarchy_order(hierarchy)?;
        }
        let has_rig = self.objects.iter().any(|id| {
            source.bone(id).is_some() || source.skin(id).is_some() || source.slot(id).is_some()
        });
        if has_rig {
            self.copy_rig(
                builder,
                bone_parent.as_ref(),
                slot_parent,
                &mut plan.copied,
                previous,
                &mut names,
                &mut outcome,
            )?;
        }
        if !scene.is_empty() || has_rig {
            self.place_rows(builder, &plan.copied, previous, destination);
        }
        if let Some(parent) = bone_parent {
            parent.verify(&builder.preview()?, &plan.copied)?;
        }
        builder.copy_property_calls(source, &plan.copied)?;
        self.copy_presentation(builder, &plan.copied)?;
        outcome.copied_ids = plan.copied;
        Ok(outcome)
    }

    fn copy_presentation(
        &self,
        builder: &mut DocumentBuilder,
        map: &BTreeMap<String, String>,
    ) -> Result<(), Status> {
        let old = self.source.editor_state();
        let mut next = builder.editor_state().clone();
        for (id, new) in map {
            if let Some(state) = old.objects.get(id) {
                next.objects.insert(new.clone(), *state);
            }
            for (src, dest) in [
                (&old.rotation_bone_lengths, &mut next.rotation_bone_lengths),
                (
                    &old.rotation_bone_reference_scales,
                    &mut next.rotation_bone_reference_scales,
                ),
                (
                    &old.rotation_bone_angle_offsets,
                    &mut next.rotation_bone_angle_offsets,
                ),
            ] {
                if let Some(v) = src.get(id) {
                    dest.insert(new.clone(), *v);
                }
            }
        }
        if &next != builder.editor_state() {
            builder.set_editor_state(next)?;
        }
        Ok(())
    }
}

fn remap_weights(skinning: &mut crate::skeleton::MeshSkinning, map: &BTreeMap<String, String>) {
    for vertex in &mut skinning.vertices {
        for influence in &mut vertex.influences {
            let bone = &mut influence.bind.bone_id;
            if let Some(copy) = map.get(bone) {
                bone.clone_from(copy);
            }
        }
    }
}

struct Names<'a> {
    suffix: &'a str,
    used: HashMap<String, HashSet<String>>,
}
impl<'a> Names<'a> {
    fn new(builder: &DocumentBuilder, suffix: &'a str) -> Self {
        let mut names = Self {
            suffix,
            used: HashMap::new(),
        };
        let mut add = |parent: &str, name: &str| {
            names
                .used
                .entry(parent.into())
                .or_default()
                .insert(name.into());
        };
        let c = &builder.content;
        for p in c.parts.ordered() {
            add(&p.parent_id, &p.name);
        }
        for t in c.transforms.ordered() {
            add(t.part(), &t.name);
        }
        for m in c.meshes.ordered() {
            add(&m.part_id, &m.name);
        }
        for o in c.offscreens.ordered() {
            add(&o.part_id, &o.name);
        }
        for g in c.glues.ordered() {
            add("glues", &g.name);
        }
        for b in c.bones.ordered() {
            add(b.part_id.as_str(), &b.bone.name);
        }
        for s in c.slots.ordered() {
            add(&s.bone_id, &s.name);
        }
        for a in c.assets.ordered() {
            add("textures", &a.name);
        }
        for s in c.skins.ordered() {
            add("skins", &s.skin.name);
        }
        names
    }
    fn next(&mut self, parent: &str, name: &str) -> String {
        let used = self.used.entry(parent.into()).or_default();
        let base = format!("{name} {}", self.suffix).trim().to_owned();
        std::iter::once(base.clone())
            .chain((2..).map(|n| format!("{base} {n}")))
            .find(|s| used.insert(s.clone()))
            .unwrap()
    }
    fn assign(&mut self, parent: &str, name: &mut String) {
        *name = self.next(parent, name);
    }
}

fn insert_batch(
    order: &mut Vec<String>,
    ids: &[String],
    map: &BTreeMap<String, String>,
    previous: &BTreeMap<String, String>,
    append: bool,
) {
    let anchor = |prior: bool| {
        let candidates: HashSet<_> = ids
            .iter()
            .filter_map(|id| if prior { previous.get(id) } else { Some(id) })
            .collect();
        order
            .iter()
            .rposition(|id| candidates.contains(id))
            .map(|i| i + 1)
    };
    let at = if append {
        order.len()
    } else {
        anchor(true)
            .or_else(|| anchor(false))
            .unwrap_or(order.len())
    };
    order.splice(at..at, ids.iter().map(|id| map[id].clone()));
}
