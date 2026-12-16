//! Library rows are registrations, not clips. Copy only the frozen registrations
//! unless clip content was requested explicitly, and never activate playback.
use super::*;
use crate::model_validation::motion_authoring::renew_motion_ids;
use placement::insert_records;

impl DocumentState {
    pub(super) fn capture_library(
        &self,
        selected: &[String],
    ) -> Result<Option<Vec<String>>, Status> {
        let first = &selected[0];
        if self.motion(first).is_none()
            && self.expression(first).is_none()
            && self.motion_group(first).is_none()
            && self.motion_registration(first).is_none()
            && self.expression_entry(first).is_none()
        {
            return Ok(None);
        }
        let wanted: HashSet<_> = selected.iter().map(String::as_str).collect();
        let mut objects = vec![];
        let mut count = 0usize;
        let mut check = |id: &str| -> Result<(), Status> {
            if self.editor_state().get(id).locked {
                return Err(Status::error("OBJECT_LOCKED", id));
            }
            count += 1;
            Ok(())
        };
        for clip in self
            .content
            .motions
            .ordered()
            .filter(|c| wanted.contains(c.id.as_str()))
        {
            check(&clip.id)?;
            for id in clip.child_ids() {
                check(id)?;
            }
            objects.push(clip.id.clone());
        }
        for group in self.motion_groups() {
            let entire = wanted.contains(group.id.as_str());
            if entire || group.entries.iter().any(|e| wanted.contains(e.id.as_str())) {
                check(&group.id)?;
                if entire {
                    objects.push(group.id.clone());
                }
                for entry in &group.entries {
                    if entire || wanted.contains(entry.id.as_str()) {
                        check(&entry.id)?;
                        objects.push(entry.id.clone());
                    }
                }
            }
        }
        for entry in self
            .motion_roots()
            .iter()
            .filter(|e| wanted.contains(e.id.as_str()))
        {
            check(&entry.id)?;
            objects.push(entry.id.clone());
        }
        for asset in self.content.expressions.ordered() {
            let entire = wanted.contains(asset.id.as_str());
            if entire || asset.entries.iter().any(|e| wanted.contains(e.id.as_str())) {
                check(&asset.id)?;
                if entire {
                    objects.push(asset.id.clone());
                }
                for entry in &asset.entries {
                    if entire || wanted.contains(entry.id.as_str()) {
                        check(&entry.id)?;
                        objects.push(entry.id.clone());
                    }
                }
            }
        }
        let copied: HashSet<_> = objects.iter().map(String::as_str).collect();
        if let Some(id) = selected.iter().find(|id| !copied.contains(id.as_str())) {
            return Err(Status::error("UNSUPPORTED_OBJECT_COPY", id));
        }
        ConversionLimits::default()
            .check_conversion(count, cost::library_copy_bytes(self, &copied))?;
        Ok(Some(objects))
    }
}

impl ObjectClipboard {
    pub(super) fn install_library(
        &self,
        builder: &mut DocumentBuilder,
        destination: &PasteDestination,
        previous: &BTreeMap<String, String>,
        suffix: &str,
    ) -> Result<PasteOutcome, Status> {
        let source = &self.source;
        let mut map: BTreeMap<_, _> = self
            .objects
            .iter()
            .map(|id| (id.clone(), new_id()))
            .collect();
        let mut names = Names {
            suffix,
            used: HashMap::new(),
        };
        let expression_ids: HashSet<_> = source
            .content
            .expressions
            .ordered()
            .flat_map(|a| std::iter::once(&a.id).chain(a.entries.iter().map(|e| &e.id)))
            .collect();
        let mut motion = false;
        let mut expressions = false;
        for id in &self.objects {
            let expression = expression_ids.contains(id);
            expressions |= expression;
            motion |= !expression;
            let compatible = match destination {
                PasteDestination::Original => true,
                PasteDestination::MotionGroup(_) => {
                    !expression && source.motion_group(id).is_none()
                }
                PasteDestination::Expression(_) => expression && source.expression(id).is_none(),
                _ => false,
            };
            if !compatible {
                return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", id));
            }
        }
        if motion {
            self.install_motions(builder, destination, previous, &mut names, &mut map)?;
        }
        if expressions {
            self.install_expressions(builder, destination, previous, &mut names, &map)?;
        }
        self.copy_presentation(builder, &map)?;
        Ok(PasteOutcome {
            copied_ids: map,
            created: self.objects.len(),
            ..Default::default()
        })
    }

    fn install_motions(
        &self,
        builder: &mut DocumentBuilder,
        destination: &PasteDestination,
        previous: &BTreeMap<String, String>,
        names: &mut Names<'_>,
        map: &mut BTreeMap<String, String>,
    ) -> Result<(), Status> {
        let source = &self.source;
        let specified = match destination {
            PasteDestination::MotionGroup(id) => Some(id),
            _ => None,
        };
        let before = builder
            .editor_state()
            .objects
            .values()
            .any(|o| o.locked)
            .then(|| builder.content.clone());
        let mut groups = builder.motion_groups().clone();
        let mut roots = builder.motion_roots().clone();
        names.used.insert(
            "groups".into(),
            groups.iter().map(|g| g.name.clone()).collect(),
        );
        names.used.insert(
            "clips".into(),
            builder
                .content
                .motions
                .ordered()
                .map(|c| c.name.clone())
                .collect(),
        );
        let mut order = builder.motion_order().to_vec();
        let clips: Vec<_> = source
            .motion_order()
            .iter()
            .filter(|id| map.contains_key(*id))
            .cloned()
            .collect();
        for id in &clips {
            let old = source.motion(id).unwrap();
            let mut clip = old.clone();
            let name = names.next("clips", &old.name);
            renew_motion_ids(&mut clip, map[id].clone(), name, |name| {
                builder
                    .content
                    .motions
                    .ordered()
                    .any(|c| c.skeletal.as_ref().is_some_and(|s| s.binding_name == name))
            });
            map.extend(
                old.child_ids()
                    .zip(clip.child_ids())
                    .map(|(from, to)| (from.to_owned(), to.to_owned())),
            );
            builder.create_motion(clip)?;
        }
        if !clips.is_empty() {
            insert_batch(&mut order, &clips, map, previous, false);
            builder.reorder(RecordDomain::Motion, order)?;
        }

        let mut copies = vec![];
        let mut independent: BTreeMap<Option<&String>, Vec<_>> = BTreeMap::new();
        let mut registered = HashSet::new();
        let mut copy_entry = |entry: &MotionRegistration| {
            registered.insert(entry.clip_id.clone());
            MotionRegistration {
                id: map[&entry.id].clone(),
                clip_id: mapped(map, &entry.clip_id),
                ..entry.clone()
            }
        };
        for group in source.motion_groups() {
            if let Some(id) = map.get(&group.id) {
                copies.push((
                    &group.id,
                    MotionGroup {
                        id: id.clone(),
                        name: names.next("groups", &group.name),
                        entries: group.entries.iter().map(&mut copy_entry).collect(),
                    },
                ));
            } else {
                for entry in group.entries.iter().filter(|e| map.contains_key(&e.id)) {
                    independent
                        .entry(specified.or(Some(&group.id)))
                        .or_default()
                        .push((&entry.id, copy_entry(entry)));
                }
            }
        }
        for entry in source
            .motion_roots()
            .iter()
            .filter(|e| map.contains_key(&e.id))
        {
            independent
                .entry(specified)
                .or_default()
                .push((&entry.id, copy_entry(entry)));
        }
        // A bare Clip has no selected registration. Give it a single entry
        // with inherited fades, without picking an arbitrary existing override.
        for id in clips.iter().filter(|id| !registered.contains(*id)) {
            independent.entry(specified).or_default().push((
                id,
                MotionRegistration {
                    id: new_id(),
                    clip_id: map[id].clone(),
                    fade_in: None,
                    fade_out: None,
                    sound: None,
                    extensions: Default::default(),
                },
            ));
        }
        if !copies.is_empty() {
            insert_records(&mut groups, copies, previous, false, |g| Some(&g.id));
        }
        for (parent, entries) in independent {
            let list = if let Some(owner) = parent {
                &mut groups
                    .iter_mut()
                    .find(|g| &g.id == owner)
                    .ok_or_else(|| Status::error("MISSING_MOTION_GROUP", owner))?
                    .entries
            } else {
                &mut roots
            };
            insert_records(list, entries, previous, specified.is_some(), |e| {
                Some(&e.id)
            });
        }
        if &groups != builder.motion_groups() {
            builder.set_motion_groups(groups)?;
        }
        if &roots != builder.motion_roots() {
            builder.set_motion_roots(roots)?;
        }
        if let Some(before) = before {
            before
                .model()
                .validate_motion_changes_unlocked(&builder.content.model())?;
        }
        Ok(())
    }

    fn install_expressions(
        &self,
        builder: &mut DocumentBuilder,
        destination: &PasteDestination,
        previous: &BTreeMap<String, String>,
        names: &mut Names<'_>,
        map: &BTreeMap<String, String>,
    ) -> Result<(), Status> {
        let target = match destination {
            PasteDestination::Expression(id) => Some(id),
            _ => None,
        };
        names.used.insert(
            "expressions".into(),
            builder
                .content
                .expressions
                .ordered()
                .map(|e| e.name.clone())
                .collect(),
        );
        let mut order = builder.expression_order().to_vec();
        let mut assets = Vec::new();
        let mut independent: BTreeMap<&String, Vec<_>> = BTreeMap::new();
        let copy = |entry: &ExpressionEntry| ExpressionEntry {
            id: map[&entry.id].clone(),
            ..entry.clone()
        };
        for asset in self.source.content.expressions.ordered() {
            for entry in &asset.entries {
                if let Some((new, curve)) = map.get(&entry.id).and_then(|new| {
                    self.source
                        .expression_curve(&asset.id, &entry.id)
                        .map(|curve| (new, curve))
                }) {
                    if !builder.base.stage_format() {
                        return Err(Status::error(
                            "PROJECT_VERSION_REQUIRED",
                            "Save a v56 copy before pasting an animated contribution",
                        ));
                    }
                    let mut copy = curve.clone();
                    copy.initial.id.clone_from(new);
                    builder.contribution_edits.insert(new.clone(), Some(copy));
                }
            }
            if let Some(id) = map.get(&asset.id) {
                assets.push(asset.id.clone());
                let mut next = ExpressionAsset {
                    id: id.clone(),
                    name: names.next("expressions", &asset.name),
                    entries: asset.entries.iter().map(copy).collect(),
                    ..asset.view().as_ref().clone()
                };
                if let Some(scene) = next.source_scene_mut() {
                    renew_motion_ids(scene, id.clone(), scene.name.clone(), |_| false);
                }
                builder.create_expression(next)?;
            } else {
                for entry in asset.entries.iter().filter(|e| map.contains_key(&e.id)) {
                    independent
                        .entry(target.unwrap_or(&asset.id))
                        .or_default()
                        .push((&entry.id, copy(entry)));
                }
            }
        }
        if !assets.is_empty() {
            insert_batch(&mut order, &assets, map, previous, false);
            builder.reorder(RecordDomain::Expression, order)?;
        }
        for (parent, entries) in independent {
            let mut asset = builder
                .expression(parent)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_EXPRESSION", parent))?;
            insert_records(
                &mut asset.entries,
                entries,
                previous,
                target.is_some(),
                |e| Some(&e.id),
            );
            builder.replace_expression(asset)?;
        }
        Ok(())
    }
}
