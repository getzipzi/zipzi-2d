use super::*;
use crate::skeleton::{ConstraintKind, ControlKind, RigConstraint};

impl DocumentState {
    pub(super) fn capture_special(
        &self,
        selected: &[String],
    ) -> Result<Option<ObjectClipboard>, Status> {
        let first = &selected[0];
        let mut objects = Vec::new();
        let mut count = 0usize;
        let mut payload = 0;
        let mut check = |id: &str| -> Result<(), Status> {
            if self.editor_state().get(id).locked {
                return Err(Status::error("OBJECT_LOCKED", id));
            }
            count += 1;
            Ok(())
        };
        if let Some((clip, _)) = self.motion_track(first) {
            check(&clip.id)?;
            payload = cost::library_copy_bytes(self, &HashSet::from([clip.id.as_str()]));
            let wanted: HashSet<_> = selected.iter().map(String::as_str).collect();
            for track in clip.all_tracks().filter(|t| wanted.contains(t.id())) {
                check(track.id())?;
                for key in track.keys() {
                    check(key.id)?;
                }
                objects.push(track.id().to_owned());
            }
        } else {
            if let Some(t) = self.blend_key_table(first) {
                for sample in &t.samples {
                    check(&sample.id)?;
                }
            } else if let Some(c) = self.blend_constraint(first) {
                for sample in &c.samples {
                    check(&sample.id)?;
                }
            } else if self.skeletal_constraint(first).is_none() {
                return Ok(None);
            }
            self.content.model().authoring_unlocked(first)?;
            check(first)?;
            objects.push(first.clone());
        }
        if objects.len() != selected.len() {
            return Err(Status::error("UNSUPPORTED_OBJECT_COPY", first));
        }
        ConversionLimits::default()
            .check_conversion(count, payload.max(self.scene_payload_bytes(&objects)))?;
        Ok(Some(ObjectClipboard {
            source: self.clone(),
            objects,
            domain: Domain::Special,
        }))
    }
}

impl ObjectClipboard {
    pub(super) fn install_special(
        &self,
        builder: &mut DocumentBuilder,
        destination: &PasteDestination,
        suffix: &str,
    ) -> Result<PasteOutcome, Status> {
        let id = &self.objects[0];
        let mut out = PasteOutcome {
            created: self.objects.len(),
            ..Default::default()
        };
        match destination {
            PasteDestination::ControlledBones(bones)
                if self.source.skeletal_constraint(id).is_some() =>
            {
                self.copy_constraint(builder, bones, suffix, &mut out)?
            }
            PasteDestination::BlendBindings(bindings)
                if self.source.blend_key_table(id).is_some()
                    || self.source.blend_constraint(id).is_some() =>
            {
                self.copy_blend(builder, bindings, &mut out)?
            }
            PasteDestination::MotionTracks(target) if self.source.motion_track(id).is_some() => {
                self.copy_tracks(builder, target, &mut out)?
            }
            _ => return Err(Status::error("CHOOSE_COPY_DESTINATION", id)),
        }
        self.copy_presentation(builder, &out.copied_ids)?;
        Ok(out)
    }

    fn copy_blend(
        &self,
        builder: &mut DocumentBuilder,
        bindings: &[String],
        out: &mut PasteOutcome,
    ) -> Result<(), Status> {
        let old = &self.objects[0];
        let mut seen = HashSet::new();
        if bindings.is_empty() || bindings.iter().any(|id| !seen.insert(id)) {
            return Err(Status::error("CHOOSE_COPY_DESTINATION", old));
        }
        let map = &mut out.copied_ids;
        let mut renew = |id: &mut String| {
            let next = new_id();
            map.insert(std::mem::replace(id, next.clone()), next);
        };
        let table = self.source.blend_key_table(old);
        if let Some(t) = table {
            if builder.blend_key_table(old) != Some(t) {
                return Err(Status::error("BLEND_TABLE_CHANGED", old));
            }
            let mut copy = t.clone();
            renew(&mut copy.id);
            for sample in &mut copy.samples {
                renew(&mut sample.id);
            }
            copy.base_sample_id = map[&copy.base_sample_id].clone();
            builder.create_blend_key_table(copy)?;
        } else {
            let mut copy = self.source.blend_constraint(old).unwrap().clone();
            renew(&mut copy.id);
            for sample in &mut copy.samples {
                renew(&mut sample.id);
            }
            builder.create_blend_constraint(copy)?;
        }
        for id in bindings {
            let mut binding = builder
                .blend_binding(id)
                .cloned()
                .ok_or_else(|| Status::error("INCOMPATIBLE_PASTE_TARGET", id))?;
            builder.authoring_unlocked(id)?;
            builder.authoring_unlocked(&binding.target_id)?;
            if table.is_some() {
                if &binding.key_table_id != old {
                    return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", id));
                }
                binding.key_table_id = map[old].clone();
                macro_rules! remap_samples {
                    ($($kind:ident),*)=>{match &mut binding.keyforms {
                        $(DeltaKeyforms::$kind(forms)=>for form in forms {
                            form.sample_id=map.get(&form.sample_id).ok_or_else(||Status::error("BLEND_TABLE_CHANGED",old))?.clone();
                        },)*
                    }}
                }
                remap_samples!(Mesh, Warp, Bone, Part, Glue, Offscreen);
            } else if let Some(existing) = binding.constraint_ids.iter_mut().find(|c| *c == old) {
                existing.clone_from(&map[old]);
            } else {
                binding.constraint_ids.push(map[old].clone());
            }
            out.changed_bindings.push(id.clone());
            builder.replace_blend_binding(binding)?;
        }
        Ok(())
    }

    fn copy_constraint(
        &self,
        builder: &mut DocumentBuilder,
        bones: &[String],
        suffix: &str,
        out: &mut PasteOutcome,
    ) -> Result<(), Status> {
        let old = &self.objects[0];
        let mut copy = self.source.skeletal_constraint(old).unwrap().clone();
        if bones.len() != copy.bones.len() || bones.iter().any(|b| copy.bones.contains(b)) {
            return Err(Status::error("INVALID_CONTROLLED_BONES", old));
        }
        copy.bones = bones.to_vec();
        if matches!(copy.kind, ConstraintKind::Physics(_)) {
            copy.target = bones[0].clone();
        } else if matches!(copy.kind, ConstraintKind::Ik { .. })
            && bones.len() == 2
            && builder.bone(&bones[0]).and_then(|b| b.parent_bone()) == Some(bones[1].as_str())
        {
            copy.bones.reverse();
        }
        let missing = || Status::error("INVALID_CONTROLLED_BONES", old);
        for bone in &copy.bones {
            out.controlled_bones
                .push(builder.bone(bone).ok_or_else(missing)?.name.clone());
        }
        if matches!(copy.kind, ConstraintKind::Path { .. }) {
            let slot = builder.slot(&copy.target).ok_or_else(missing)?;
            out.constraint_target = slot.name.clone();
            out.constraint_paths = slot
                .members
                .iter()
                .filter(|m| {
                    m.control()
                        .is_some_and(|s| matches!(s.kind, ControlKind::Path { .. }))
                })
                .map(|m| m.name().to_owned())
                .collect();
            if out.constraint_paths.is_empty() {
                return Err(missing());
            }
        } else if matches!(copy.kind, ConstraintKind::Function { .. }) {
            out.constraint_target = copy.target.clone();
        } else if matches!(copy.kind, ConstraintKind::Slider { .. }) {
            out.constraint_target = builder
                .motion(&copy.target)
                .ok_or_else(missing)?
                .name
                .clone();
        } else {
            out.constraint_target = builder.bone(&copy.target).ok_or_else(missing)?.name.clone();
        }
        // A pure ordered read can use the incoming value of its own target.
        if !matches!(copy.kind, ConstraintKind::Function { .. }) {
            check_constraint_dependencies(builder, &copy)?;
        }
        let constraints = &builder.content.skeletal_constraints;
        let order = constraints.order();
        let position = order
            .iter()
            .position(|id| id == old)
            .map_or(order.len(), |n| n + 1);
        let mut names = Names {
            suffix,
            used: HashMap::new(),
        };
        names.used.insert(
            String::new(),
            constraints.ordered().map(|c| c.name.clone()).collect(),
        );
        names.assign("", &mut copy.name);
        copy.id = new_id();
        out.copied_ids.insert(old.clone(), copy.id.clone());
        out.solve_position = position + 1;
        builder.create_skeletal_constraint(copy)?;
        builder.move_skeletal_constraint(&out.copied_ids[old], position)?;
        for skin in self
            .source
            .content
            .skins
            .ordered()
            .filter(|s| s.constraints.iter().flatten().any(|c| c == old))
        {
            let id = &skin.skin.id;
            builder.authoring_unlocked(id)?;
            let mut live = builder
                .content
                .skins
                .get(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_RIG_SKIN", id))?;
            live.constraints
                .get_or_insert_with(Vec::new)
                .push(out.copied_ids[old].clone());
            out.affected_skins.push(live.skin.name.clone());
            builder.put_skin(live);
        }
        Ok(())
    }
}

// Follow read dependencies, including indirect constraints and weighted path
// controls. A new driven bone may not contribute to its own input.
fn check_constraint_dependencies(
    builder: &DocumentBuilder,
    copy: &RigConstraint,
) -> Result<(), Status> {
    let inputs = |constraint: &RigConstraint| -> Vec<String> {
        match constraint.kind {
            ConstraintKind::Slider {
                source: crate::skeleton::SliderSource::Bone { ref bone, .. },
                ..
            } => vec![bone.clone()],
            ConstraintKind::Function { ref inputs, .. } => inputs
                .values()
                .filter_map(|source| match source {
                    crate::skeleton::SolverSource::LocalRotation { bone } => Some(bone.clone()),
                    _ => None,
                })
                .collect(),
            ConstraintKind::Physics(_) | ConstraintKind::Slider { .. } => vec![],
            ConstraintKind::Path { .. } => {
                let Some(slot) = builder.slot(&constraint.target) else {
                    return vec![];
                };
                let mut ids = vec![slot.bone_id.clone()];
                for shape in slot
                    .members
                    .iter()
                    .filter_map(|m| m.control())
                    .filter(|s| matches!(s.kind, ControlKind::Path { .. }))
                {
                    if let Some(skin) = &shape.skinning {
                        ids.extend(
                            skin.vertices
                                .iter()
                                .flat_map(|v| &v.influences)
                                .map(|i| i.bind.bone_id.clone()),
                        );
                    }
                }
                ids
            }
            _ => vec![constraint.target.clone()],
        }
    };
    let mut pending = inputs(copy);
    let mut seen = HashSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if copy.bones.contains(&id) {
            return Err(Status::error("CONSTRAINT_COPY_CYCLE", id));
        }
        if let Some(parent) = builder
            .bone(&id)
            .and_then(|b| b.parent_bone().map(str::to_owned))
        {
            pending.push(parent);
        }
        for c in builder
            .content
            .skeletal_constraints
            .ordered()
            .filter(|c| c.bones.contains(&id))
        {
            pending.extend(inputs(c));
        }
    }
    Ok(())
}
