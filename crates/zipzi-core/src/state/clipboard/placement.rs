use super::*;

impl ObjectClipboard {
    /// Rebuild only the affected sibling lists, including implicitly ranked rows.
    /// Each projection has its own parent relation and tie-breaking order.
    pub(super) fn place_rows(
        &self,
        builder: &mut DocumentBuilder,
        map: &BTreeMap<String, String>,
        previous: &BTreeMap<String, String>,
        destination: &PasteDestination,
    ) {
        let reverse: HashMap<_, _> = map.iter().map(|(old, new)| (new.as_str(), old)).collect();
        let mut hierarchy = builder.hierarchy_order().clone();
        let document_rank: HashMap<_, _> = self
            .objects
            .iter()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        for projection in [
            HierarchyProjection::Part,
            HierarchyProjection::Deformer,
            HierarchyProjection::Bone,
        ] {
            let before = self.source.hierarchy_layout(projection);
            let after = HierarchyLayout::new(&builder.content, projection);
            let mut seen = HashSet::new();
            let mut changed = vec![];
            for id in &self.objects {
                let copy = map[id].as_str();
                if seen.contains(copy) {
                    continue;
                }
                let Some(group) = after.siblings(copy) else {
                    continue;
                };
                seen.extend(group.iter().copied());
                let mut batch = Vec::new();
                let mut kept = Vec::new();
                for &row in group {
                    if let Some(&old) = reverse.get(row) {
                        batch.push(old.clone());
                    } else {
                        kept.push(row.to_owned());
                    }
                }
                let append = match destination {
                    PasteDestination::Deformer(_) => projection == HierarchyProjection::Deformer,
                    PasteDestination::Part(_) | PasteDestination::DrawingGroup { .. } => {
                        projection == HierarchyProjection::Part
                    }
                    PasteDestination::Bone(_) => {
                        projection == HierarchyProjection::Bone
                            || projection == HierarchyProjection::Deformer
                    }
                    _ => false,
                };
                if append && batch.iter().any(|id| !before.are_siblings(&batch[0], id)) {
                    batch.sort_by_key(|id| document_rank.get(id).copied().unwrap_or(usize::MAX));
                } else {
                    batch.sort_by_key(|id| before.rank(id).unwrap_or(usize::MAX));
                }
                insert_batch(&mut kept, &batch, map, previous, append);
                changed.extend(kept);
            }
            let order = hierarchy.ranks_mut(projection);
            order.retain(|id| !seen.contains(id.as_str()));
            order.extend(changed);
        }
        if &hierarchy != builder.hierarchy_order() {
            *builder.hierarchy_order_mut() = hierarchy;
        }
    }

    pub(super) fn copy_drawing(
        &self,
        builder: &DocumentBuilder,
        plan: &mut OrganizationChanges,
        previous: &BTreeMap<String, String>,
        outcome: &mut PasteOutcome,
        destination: &PasteDestination,
    ) -> Result<(), Status> {
        if plan.delta.meshes.is_empty() && plan.delta.parts.is_empty() {
            return Ok(());
        }
        let map = &plan.copied;
        let mut groups = builder.content.model().resolved_drawing_groups();
        for mut group in self.source.resolved_drawing_groups() {
            if let PasteDestination::DrawingGroup { source, target } = destination {
                if &group.owner == source {
                    let dest = groups
                        .iter_mut()
                        .find(|g| &g.owner == target)
                        .ok_or_else(|| Status::error("MISSING_DRAWING_GROUP", target))?;
                    dest.items = group.items.iter().map(|id| map[id].clone()).collect();
                    dest.min_order = dest.min_order.min(group.min_order);
                    dest.max_order = dest.max_order.max(group.max_order);
                    continue;
                }
            }
            if let Some(owner) = map.get(&group.owner) {
                outcome.external_drawing_members.extend(
                    group
                        .items
                        .iter()
                        .filter(|id| !map.contains_key(*id))
                        .cloned(),
                );
                group.owner = owner.clone();
                group.items = group
                    .items
                    .iter()
                    .filter_map(|id| map.get(id).cloned())
                    .collect();
                groups.push(group);
            } else {
                let items: Vec<_> = group
                    .items
                    .iter()
                    .filter(|id| map.contains_key(*id))
                    .collect();
                if items.is_empty() {
                    continue;
                }
                let target = groups
                    .iter_mut()
                    .find(|g| g.owner == group.owner)
                    .ok_or_else(|| Status::error("MISSING_DRAWING_GROUP", &group.owner))?;
                if !group.owner.is_empty() {
                    builder.authoring_unlocked(&group.owner)?;
                }
                // Equal ranks are resolved by the drawing list, independently
                // of insertion into the Part tree. Each run follows its source.
                let mut after = HashMap::new();
                let mut tail = vec![];
                let existing: HashSet<_> = target.items.iter().collect();
                for id in items {
                    let anchor = previous
                        .get(id)
                        .filter(|p| existing.contains(*p))
                        .unwrap_or(id);
                    if existing.contains(anchor) {
                        after.insert(anchor, map[id].clone());
                    } else {
                        tail.push(map[id].clone());
                    }
                }
                let mut merged = Vec::new();
                for id in &target.items {
                    merged.push(id.clone());
                    if let Some(copy) = after.remove(id) {
                        merged.push(copy);
                    }
                }
                merged.extend(tail);
                target.items = merged;
                target.min_order = target.min_order.min(group.min_order);
                target.max_order = target.max_order.max(group.max_order);
            }
        }
        plan.delta.drawing = Some(groups);
        Ok(())
    }

    pub(super) fn copy_metadata(
        &self,
        builder: &DocumentBuilder,
        plan: &mut OrganizationChanges,
        parameters: &[String],
        destination: &PasteDestination,
        previous: &BTreeMap<String, String>,
        suffix: &str,
    ) -> Result<(), Status> {
        let map = &plan.copied;
        let current = builder.content.model();
        if parameters.is_empty() && plan.delta.parts.is_empty() {
            return Ok(());
        }
        let mut info = if parameters.is_empty() {
            current.display_info().clone()
        } else {
            current.explicit_parameter_info()
        };
        if !parameters.is_empty() {
            let mut runtime: HashSet<_> = builder
                .content
                .character_inputs
                .ordered()
                .map(|p| p.runtime_id().to_owned())
                .collect();
            let mut group_runtime: HashSet<_> = info
                .parameter_groups
                .iter()
                .flatten()
                .map(|g| g.runtime_id.clone())
                .collect();
            let mut names = Names {
                suffix,
                used: HashMap::new(),
            };
            for g in info.parameter_groups.iter().flatten() {
                names
                    .used
                    .entry(g.parent_id.clone().unwrap_or_default())
                    .or_default()
                    .insert(g.name.clone());
            }
            for e in info.parameters.iter().flatten() {
                match e {
                    CdiParameterEntry::Resolved {
                        parameter_id,
                        group_id,
                        ..
                    } => {
                        names
                            .used
                            .entry(group_id.clone().unwrap_or_default())
                            .or_default()
                            .insert(builder.parameter(parameter_id).unwrap().name.clone());
                    }
                    CdiParameterEntry::Unresolved { runtime_id, .. } => {
                        runtime.insert(runtime_id.clone());
                    }
                }
            }
            let frozen = self.source.content.model();
            let source = frozen.explicit_parameter_info();
            let entries: HashMap<_, _> = source
                .parameters
                .iter()
                .flatten()
                .filter_map(|e| match e {
                    CdiParameterEntry::Resolved { parameter_id, .. } => Some((parameter_id, e)),
                    _ => None,
                })
                .collect();
            let mut groups = BTreeMap::<Option<String>, Vec<_>>::new();
            let mut rows = BTreeMap::<Option<String>, Vec<_>>::new();
            for id in parameters {
                let original = frozen.organization_owner(id).map(str::to_owned);
                let owner = if let Some(copy) = original.as_ref().and_then(|p| map.get(p)) {
                    Some(copy.clone())
                } else if let PasteDestination::ParameterGroup(target) = destination {
                    Some(target.clone())
                } else {
                    if let Some(parent) = &original {
                        if current.get_parameter_group(parent).is_none() {
                            return Err(Status::error("MISSING_CDI_GROUP", parent));
                        }
                        current.organization_unlocked(parent)?;
                    }
                    original
                };
                let parent = owner.as_deref().unwrap_or("");
                if let Some(g) = self.source.parameter_group(id) {
                    let mut g = g.clone();
                    g.id.clone_from(&map[id]);
                    g.runtime_id = unique(&g.runtime_id, &mut group_runtime);
                    g.parent_id = owner.clone();
                    names.assign(parent, &mut g.name);
                    groups.entry(owner).or_default().push((id, g));
                } else {
                    let mut p = self.source.parameter(id).unwrap().clone();
                    p.id.clone_from(&map[id]);
                    p.runtime_id = unique(&p.runtime_id, &mut runtime);
                    names.assign(parent, &mut p.name);
                    plan.delta.parameters.push(p);
                    rows.entry(owner.clone()).or_default().push((
                        id,
                        CdiParameterEntry::Resolved {
                            parameter_id: map[id].clone(),
                            group_id: owner,
                            extensions: entries[id].extensions().clone(),
                        },
                    ));
                }
            }
            let append = matches!(destination, PasteDestination::ParameterGroup(_));
            for (parent, copies) in groups {
                let list = info.parameter_groups.get_or_insert_with(Vec::new);
                insert_records(list, copies, previous, append, |g| {
                    (g.parent_id == parent).then_some(&g.id)
                });
            }
            for (parent, copies) in rows {
                insert_records(
                    info.parameters.as_mut().unwrap(),
                    copies,
                    previous,
                    append,
                    |e| match e {
                        CdiParameterEntry::Resolved {
                            group_id,
                            parameter_id,
                            ..
                        } if *group_id == parent => Some(parameter_id),
                        _ => None,
                    },
                );
            }
        }
        if let Some(entries) = &mut info.parts {
            for e in self.source.display_info().parts.iter().flatten() {
                if let CdiPartEntry::Resolved {
                    part_id,
                    extensions,
                } = e
                {
                    let Some(copy) = map.get(part_id) else {
                        continue;
                    };
                    entries.push(CdiPartEntry::Resolved {
                        part_id: copy.clone(),
                        extensions: extensions.clone(),
                    });
                }
            }
        }
        if &info != current.display_info() {
            plan.delta.groups = Some(info);
        }
        Ok(())
    }
}

pub(super) fn insert_records<T>(
    list: &mut Vec<T>,
    copies: Vec<(&String, T)>,
    previous: &BTreeMap<String, String>,
    append: bool,
    id: impl Fn(&T) -> Option<&String>,
) {
    let after = |prior: bool| {
        let anchors: HashSet<_> = copies
            .iter()
            .filter_map(|(old, _)| {
                if prior {
                    previous.get(*old)
                } else {
                    Some(*old)
                }
            })
            .collect();
        list.iter()
            .rposition(|entry| id(entry).is_some_and(|v| anchors.contains(v)))
            .map(|i| i + 1)
    };
    let at = if append {
        list.len()
    } else {
        after(true).or_else(|| after(false)).unwrap_or(list.len())
    };
    list.splice(at..at, copies.into_iter().map(|(_, v)| v));
}

impl ObjectClipboard {
    pub(super) fn install_each(
        &self,
        builder: &mut DocumentBuilder,
        targets: &[PasteDestination],
        previous: &BTreeMap<String, String>,
        suffix: &str,
    ) -> Result<PasteOutcome, Status> {
        use PasteDestination::*;
        let invalid = || Status::error("INCOMPATIBLE_PASTE_TARGET", &self.objects[0]);
        let mut seen = HashSet::new();
        if targets.len() < 2 {
            return Err(invalid());
        }
        for target in targets {
            let id = match target {
                Part(id)
                | Bone(id)
                | Deformer(id)
                | ParameterGroup(id)
                | MotionGroup(id)
                | Expression(id)
                | ModelParameterGroup(id)
                | CdiCombinedSet(id)
                | PoseGroup(id)
                | PoseEntry(id)
                | PhysicsGroup(id) => id,
                _ => return Err(invalid()),
            };
            if std::mem::discriminant(target) != std::mem::discriminant(&targets[0])
                || !seen.insert(id)
            {
                return Err(invalid());
            }
        }
        let bytes = match self.domain {
            Domain::Modeling => self.source.scene_payload_bytes(&self.objects),
            Domain::Library => cost::library_copy_bytes(
                &self.source,
                &self.objects.iter().map(String::as_str).collect(),
            ),
            Domain::Pose | Domain::Physics => {
                cost::simulation_copy_bytes(&self.source, self.domain == Domain::Physics)
            }
            Domain::Metadata => cost::metadata_copy_bytes(&self.source),
            Domain::Special => return Err(invalid()),
        };
        ConversionLimits::default().check_conversion(
            self.objects.len().saturating_mul(targets.len()),
            bytes.saturating_mul(targets.len()),
        )?;
        // All batches use the same isolated builder. Later targets see IDs,
        // names and dependency changes introduced by earlier ones.
        let mut all = self.install(builder, &targets[0], previous, suffix)?;
        for target in &targets[1..] {
            let anchors = all.additional_batches.last().unwrap_or(&all.copied_ids);
            let batch = self.install(builder, target, anchors, suffix)?;
            all.created += batch.created;
            all.additional_batches.push(batch.copied_ids);
            all.affected_skins.extend(batch.affected_skins);
            all.shared_physics_parameters
                .extend(batch.shared_physics_parameters);
            all.shared_glue_endpoints
                .extend(batch.shared_glue_endpoints);
            all.detached_meshes.extend(batch.detached_meshes);
            all.external_drawing_members
                .extend(batch.external_drawing_members);
        }
        Ok(all)
    }
}
