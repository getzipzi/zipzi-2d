//! Model3 and CDI lists own the registration records, never the referenced
//! parameters or meshes. Read their order from the frozen identity projection.
use super::*;
use placement::insert_records;

impl DocumentState {
    pub(super) fn capture_metadata(
        &self,
        selected: &[String],
    ) -> Result<Option<ObjectClipboard>, Status> {
        let model = self.content.model();
        if model.reference_identity(&selected[0]).is_none() {
            return Ok(None);
        }
        let wanted: HashSet<_> = selected.iter().collect();
        let objects: Vec<_> = model
            .reference_identities()
            .iter()
            .filter(|r| {
                wanted.contains(&r.id)
                    || r.owner.as_ref().is_some_and(|owner| wanted.contains(owner))
            })
            .map(|r| r.id.clone())
            .collect();
        for id in selected {
            if model.reference_identity(id).is_none() {
                return Err(Status::error("UNSUPPORTED_OBJECT_COPY", id));
            }
        }
        for id in &objects {
            model.reference_unlocked(id)?;
        }
        ConversionLimits::default()
            .check_conversion(objects.len(), cost::metadata_copy_bytes(self))?;
        Ok(Some(ObjectClipboard {
            source: self.clone(),
            objects,
            domain: Domain::Metadata,
        }))
    }
}

impl ObjectClipboard {
    pub(super) fn install_metadata(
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
        let mut model = builder.model3_settings().clone();
        let mut display = builder.display_info().clone();
        let mut names = Names {
            suffix,
            used: HashMap::new(),
        };
        names.used.insert(
            "model".into(),
            model
                .groups
                .iter()
                .flatten()
                .map(|g| g.name.clone())
                .collect(),
        );
        names.used.insert(
            "areas".into(),
            model
                .hit_areas
                .iter()
                .flatten()
                .map(|g| g.name.clone())
                .collect(),
        );
        let mut groups = vec![];
        let mut areas = vec![];
        let mut sets = vec![];
        let mut parameters: BTreeMap<&String, Vec<_>> = BTreeMap::new();
        let mut members: BTreeMap<&String, Vec<_>> = BTreeMap::new();
        let original = *destination == PasteDestination::Original;
        for group in self.source.model3_settings().groups.iter().flatten() {
            if let Some(id) = map.get(&group.id) {
                if !original {
                    return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", &group.id));
                }
                let mut copy = group.clone();
                copy.id.clone_from(id);
                names.assign("model", &mut copy.name);
                for p in &mut copy.parameters {
                    p.id = map[&p.id].clone();
                }
                groups.push((&group.id, copy));
                continue;
            }
            for p in group.parameters.iter().filter(|p| map.contains_key(&p.id)) {
                let parent = match destination {
                    PasteDestination::Original => &group.id,
                    PasteDestination::ModelParameterGroup(id) => id,
                    _ => return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", &p.id)),
                };
                let mut copy = p.clone();
                copy.id = map[&p.id].clone();
                parameters.entry(parent).or_default().push((&p.id, copy));
            }
        }
        for area in self
            .source
            .model3_settings()
            .hit_areas
            .iter()
            .flatten()
            .filter(|a| map.contains_key(&a.id))
        {
            if !original {
                return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", &area.id));
            }
            let mut copy = area.clone();
            copy.id = map[&area.id].clone();
            names.assign("areas", &mut copy.name);
            areas.push((&area.id, copy));
        }
        for set in self
            .source
            .display_info()
            .combined_parameters
            .iter()
            .flatten()
        {
            if let Some(id) = map.get(&set.id) {
                if !original {
                    return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", &set.id));
                }
                let mut copy = set.clone();
                copy.id.clone_from(id);
                for p in &mut copy.members {
                    p.id = map[&p.id].clone();
                }
                sets.push((&set.id, copy));
                continue;
            }
            for p in set.members.iter().filter(|p| map.contains_key(&p.id)) {
                let parent = match destination {
                    PasteDestination::Original => &set.id,
                    PasteDestination::CdiCombinedSet(id) => id,
                    _ => return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", &p.id)),
                };
                let mut copy = p.clone();
                copy.id = map[&p.id].clone();
                members.entry(parent).or_default().push((&p.id, copy));
            }
        }
        // Keep optional lists absent unless the user pasted into that collection.
        if !groups.is_empty() {
            insert_records(
                model.groups.get_or_insert_with(Vec::new),
                groups,
                previous,
                false,
                |g| Some(&g.id),
            );
        }
        if !areas.is_empty() {
            insert_records(
                model.hit_areas.get_or_insert_with(Vec::new),
                areas,
                previous,
                false,
                |a| Some(&a.id),
            );
        }
        if !sets.is_empty() {
            insert_records(
                display.combined_parameters.get_or_insert_with(Vec::new),
                sets,
                previous,
                false,
                |s| Some(&s.id),
            );
        }
        for (id, items) in parameters {
            let group = model
                .groups
                .iter_mut()
                .flatten()
                .find(|g| &g.id == id)
                .ok_or_else(|| Status::error("MISSING_MODEL_GROUP", id))?;
            insert_records(&mut group.parameters, items, previous, !original, |p| {
                Some(&p.id)
            });
        }
        for (id, items) in members {
            let set = display
                .combined_parameters
                .iter_mut()
                .flatten()
                .find(|s| &s.id == id)
                .ok_or_else(|| Status::error("MISSING_CDI_SET", id))?;
            insert_records(&mut set.members, items, previous, !original, |p| {
                Some(&p.id)
            });
        }
        if &model != builder.model3_settings() {
            builder.replace_model3_settings(model)?;
        }
        if &display != builder.display_info() {
            builder.replace_display_info(display)?;
        }
        self.copy_presentation(builder, &map)?;
        Ok(PasteOutcome {
            created: map.len(),
            copied_ids: map,
            ..Default::default()
        })
    }
}
