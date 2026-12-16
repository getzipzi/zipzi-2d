//! Paste owned rows into the live Pose or Physics asset. A singleton root
//! cannot be created implicitly or matched by display name.
use super::*;
use placement::insert_records;

impl DocumentState {
    pub(super) fn capture_simulation(
        &self,
        selected: &[String],
    ) -> Result<Option<ObjectClipboard>, Status> {
        let first = &selected[0];
        let pose = self
            .pose()
            .as_deref()
            .filter(|p| p.entity_ids().skip(1).any(|id| id == first));
        let physics = self
            .physics()
            .as_deref()
            .filter(|p| p.entity_ids().skip(1).any(|id| id == first));
        if pose.is_none() && physics.is_none() {
            return Ok(None);
        }
        let wanted: HashSet<_> = selected.iter().map(String::as_str).collect();
        let mut objects = Vec::new();
        let model = self.content.model();
        let domain = if let Some(pose) = pose {
            for group in &pose.groups {
                let all = wanted.contains(group.id.as_str());
                if all {
                    objects.push(group.id.clone());
                }
                for entry in &group.entries {
                    let entire = all || wanted.contains(entry.id.as_str());
                    if entire {
                        objects.push(entry.id.clone());
                    }
                    for link in entry.links.iter().flatten() {
                        if entire || wanted.contains(link.id.as_str()) {
                            objects.push(link.id.clone());
                        }
                    }
                }
            }
            for id in selected {
                model.pose_subtree_unlocked(id)?;
            }
            Domain::Pose
        } else {
            for group in &physics.unwrap().data.settings {
                if wanted.contains(group.id.as_str()) {
                    objects.extend(group.entity_ids().map(str::to_owned));
                } else {
                    objects.extend(
                        group
                            .inputs
                            .iter()
                            .map(|i| &i.id)
                            .chain(group.outputs.iter().map(|o| &o.id))
                            .filter(|id| wanted.contains(id.as_str()))
                            .cloned(),
                    );
                }
            }
            for id in &objects {
                model.physics_unlocked(id)?;
            }
            Domain::Physics
        };
        let included: HashSet<_> = objects.iter().collect();
        if let Some(id) = selected.iter().find(|id| !included.contains(id)) {
            return Err(Status::error("UNSUPPORTED_OBJECT_COPY", id));
        }
        ConversionLimits::default().check_conversion(
            objects.len(),
            cost::simulation_copy_bytes(self, domain == Domain::Physics),
        )?;
        Ok(Some(ObjectClipboard {
            source: self.clone(),
            objects,
            domain,
        }))
    }
}

impl ObjectClipboard {
    pub(super) fn install_simulation(
        &self,
        builder: &mut DocumentBuilder,
        destination: &PasteDestination,
        previous: &BTreeMap<String, String>,
        suffix: &str,
    ) -> Result<PasteOutcome, Status> {
        let map: BTreeMap<_, _> = self
            .objects
            .iter()
            .map(|id| (id.clone(), new_id()))
            .collect();
        let names = Names {
            suffix,
            used: HashMap::new(),
        };
        let mut outcome = PasteOutcome {
            created: map.len(),
            ..Default::default()
        };
        if self.domain == Domain::Pose {
            self.install_pose(builder, destination, previous, names, &map)?;
        } else {
            outcome.shared_physics_parameters =
                self.install_physics(builder, destination, previous, names, &map)?;
        }
        self.copy_presentation(builder, &map)?;
        outcome.copied_ids = map;
        Ok(outcome)
    }

    fn install_pose(
        &self,
        builder: &mut DocumentBuilder,
        destination: &PasteDestination,
        previous: &BTreeMap<String, String>,
        mut names: Names<'_>,
        map: &BTreeMap<String, String>,
    ) -> Result<(), Status> {
        let source = self.source.pose().as_deref().unwrap();
        let mut asset = builder
            .pose()
            .as_deref()
            .filter(|a| a.id == source.id)
            .cloned()
            .ok_or_else(|| Status::error("MISSING_POSE_OBJECT", &source.id))?;
        names.used.insert(
            "pose".into(),
            asset.groups.iter().map(|g| g.name.clone()).collect(),
        );
        let mut groups = vec![];
        let mut entries: BTreeMap<&String, Vec<_>> = BTreeMap::new();
        let mut links: BTreeMap<&String, Vec<_>> = BTreeMap::new();
        let copy_link = |link: &PoseLink| PoseLink {
            id: map[&link.id].clone(),
            ..link.clone()
        };
        let copy_entry = |entry: &PoseEntry| PoseEntry {
            id: map[&entry.id].clone(),
            links: entry
                .links
                .as_ref()
                .map(|l| l.iter().map(copy_link).collect()),
            ..entry.clone()
        };
        for group in &source.groups {
            if let Some(id) = map.get(&group.id) {
                if *destination != PasteDestination::Original {
                    return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", &group.id));
                }
                groups.push((
                    &group.id,
                    PoseGroup {
                        id: id.clone(),
                        name: names.next("pose", &group.name),
                        entries: group.entries.iter().map(copy_entry).collect(),
                    },
                ));
                continue;
            }
            for entry in &group.entries {
                if map.contains_key(&entry.id) {
                    let parent = match destination {
                        PasteDestination::PoseGroup(id) => id,
                        PasteDestination::Original => &group.id,
                        _ => return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", &entry.id)),
                    };
                    entries
                        .entry(parent)
                        .or_default()
                        .push((&entry.id, copy_entry(entry)));
                    continue;
                }
                for link in entry
                    .links
                    .iter()
                    .flatten()
                    .filter(|l| map.contains_key(&l.id))
                {
                    let parent = match destination {
                        PasteDestination::PoseEntry(id) => id,
                        PasteDestination::Original => &entry.id,
                        _ => return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", &link.id)),
                    };
                    links
                        .entry(parent)
                        .or_default()
                        .push((&link.id, copy_link(link)));
                }
            }
        }
        if !groups.is_empty() {
            insert_records(&mut asset.groups, groups, previous, false, |g| Some(&g.id));
        }
        let append = *destination != PasteDestination::Original;
        for (id, items) in entries {
            let group = asset
                .groups
                .iter_mut()
                .find(|g| &g.id == id)
                .ok_or_else(|| Status::error("MISSING_POSE_OBJECT", id))?;
            insert_records(&mut group.entries, items, previous, append, |e| Some(&e.id));
        }
        for (id, items) in links {
            let entry = asset
                .groups
                .iter_mut()
                .flat_map(|g| &mut g.entries)
                .find(|e| &e.id == id)
                .ok_or_else(|| Status::error("MISSING_POSE_OBJECT", id))?;
            insert_records(
                entry.links.get_or_insert_with(Default::default),
                items,
                previous,
                append,
                |l| Some(&l.id),
            );
        }
        // Native validation checks resolved and unresolved aliases and all locks.
        builder.replace_pose(Some(asset))
    }

    fn install_physics(
        &self,
        builder: &mut DocumentBuilder,
        destination: &PasteDestination,
        previous: &BTreeMap<String, String>,
        mut names: Names<'_>,
        map: &BTreeMap<String, String>,
    ) -> Result<Vec<String>, Status> {
        let source = self.source.physics().as_deref().unwrap();
        let mut asset = builder
            .physics()
            .as_deref()
            .filter(|a| a.id == source.id)
            .cloned()
            .ok_or_else(|| Status::error("MISSING_PHYSICS_GROUP", &source.id))?;
        names.used.insert(
            "physics".into(),
            asset
                .data
                .meta
                .dictionary
                .iter()
                .map(|d| d.name.clone())
                .collect(),
        );
        let mut external: HashSet<_> = asset
            .data
            .settings
            .iter()
            .map(|g| g.external_id.clone())
            .collect();
        let mut groups = vec![];
        let mut labels = vec![];
        let mut inputs: BTreeMap<&String, Vec<_>> = BTreeMap::new();
        let mut outputs: BTreeMap<&String, Vec<_>> = BTreeMap::new();
        for group in &source.data.settings {
            if let Some(id) = map.get(&group.id) {
                if *destination != PasteDestination::Original {
                    return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", &group.id));
                }
                let mut copy = group.as_ref().clone();
                copy.id.clone_from(id);
                copy.external_id = unique(&group.external_id, &mut external);
                for node in &mut copy.vertices {
                    node.id = map[&node.id].clone();
                }
                for input in &mut copy.inputs {
                    input.id = map[&input.id].clone();
                }
                for output in &mut copy.outputs {
                    output.id = map[&output.id].clone();
                    output.node_id = map[&output.node_id].clone();
                }
                let mut label = source
                    .data
                    .meta
                    .dictionary
                    .iter()
                    .find(|d| d.id == group.id)
                    .cloned()
                    .ok_or_else(|| Status::error("MISSING_PHYSICS_GROUP", &group.id))?;
                label.id.clone_from(id);
                names.assign("physics", &mut label.name);
                labels.push((&group.id, label));
                groups.push((&group.id, Arc::new(copy)));
                continue;
            }
            for input in group.inputs.iter().filter(|i| map.contains_key(&i.id)) {
                let parent = match destination {
                    PasteDestination::PhysicsGroup(id) => id,
                    PasteDestination::Original => &group.id,
                    _ => return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", &input.id)),
                };
                let mut copy = input.clone();
                copy.id = map[&input.id].clone();
                inputs.entry(parent).or_default().push((&input.id, copy));
            }
            for output in group.outputs.iter().filter(|o| map.contains_key(&o.id)) {
                let (parent, node) = match destination {
                    PasteDestination::PhysicsNode { group, node } => (group, node),
                    PasteDestination::Original => (&group.id, &output.node_id),
                    PasteDestination::PhysicsGroup(id) if id == &group.id => (id, &output.node_id),
                    PasteDestination::PhysicsGroup(_) => {
                        return Err(Status::error("CHOOSE_PHYSICS_NODE", &output.id))
                    }
                    _ => return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", &output.id)),
                };
                let mut copy = output.clone();
                copy.id = map[&output.id].clone();
                copy.node_id.clone_from(node);
                outputs.entry(parent).or_default().push((&output.id, copy));
            }
        }
        if !groups.is_empty() {
            insert_records(&mut asset.data.settings, groups, previous, false, |g| {
                Some(&g.id)
            });
            insert_records(
                &mut asset.data.meta.dictionary,
                labels,
                previous,
                false,
                |d| Some(&d.id),
            );
        }
        let append = *destination != PasteDestination::Original;
        for (id, items) in inputs {
            let group = asset
                .data
                .settings
                .iter_mut()
                .find(|g| &g.id == id)
                .ok_or_else(|| Status::error("MISSING_PHYSICS_GROUP", id))?;
            insert_records(
                &mut Arc::make_mut(group).inputs,
                items,
                previous,
                append,
                |i| Some(&i.id),
            );
        }
        for (id, items) in outputs {
            let group = asset
                .data
                .settings
                .iter_mut()
                .find(|g| &g.id == id)
                .ok_or_else(|| Status::error("MISSING_PHYSICS_GROUP", id))?;
            for (_, item) in &items {
                if !group.vertices.iter().skip(1).any(|n| n.id == item.node_id) {
                    return Err(Status::error("CHOOSE_PHYSICS_NODE", &item.node_id));
                }
            }
            insert_records(
                &mut Arc::make_mut(group).outputs,
                items,
                previous,
                append,
                |o| Some(&o.id),
            );
        }
        // Only warn about parameters affected by the new outputs, not pre-existing conflicts.
        let copied: HashSet<_> = map.values().collect();
        let mut counts = BTreeMap::<&String, (usize, bool)>::new();
        for output in asset
            .data
            .settings
            .iter()
            .filter(|g| g.enabled)
            .flat_map(|g| &g.outputs)
        {
            if let PhysicsTarget::Resolved { parameter_id } = &output.destination {
                let count = counts.entry(parameter_id).or_default();
                count.0 += 1;
                count.1 |= copied.contains(&output.id);
            }
        }
        let shared = counts
            .into_iter()
            .filter(|(_, (count, added))| *added && *count > 1)
            .filter_map(|(id, _)| {
                builder.parameter(id).map(|p| {
                    if p.name.is_empty() {
                        p.runtime_id.clone()
                    } else {
                        p.name.clone()
                    }
                })
            })
            .collect();
        builder.replace_physics(Some(asset))?;
        // A single copied group is independent. Preserve links within a
        // copied selection, without making any new use refer to the original.
        let mut masters = BTreeMap::new();
        for (group, owner) in self.source.physics_links() {
            if let Some(new) = map.get(&group) {
                let target = masters
                    .entry(owner.clone())
                    .or_insert_with(|| map.get(&owner).unwrap_or(new));
                if new != *target {
                    builder.edit_function(crate::function::FunctionEdit::SharePhysics {
                        group: new.clone(),
                        source: (*target).clone(),
                    })?;
                }
            }
        }
        Ok(shared)
    }
}
