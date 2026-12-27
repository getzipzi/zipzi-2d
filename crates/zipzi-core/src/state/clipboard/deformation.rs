use super::*;

impl ObjectClipboard {
    pub(super) fn install_deformation(
        &self,
        builder: &mut DocumentBuilder,
        destination: &PasteDestination,
        previous: &BTreeMap<String, String>,
        suffix: &str,
    ) -> Result<PasteOutcome, Status> {
        let parent = match destination {
            PasteDestination::Deformer(p) if builder.transform(p).is_some() => p,
            PasteDestination::Deformer(p) => return Err(Status::error("MISSING_TRANSFORM", p)),
            PasteDestination::Bone(p) if builder.bone(p).is_some() => p,
            PasteDestination::Bone(p) => return Err(Status::error("MISSING_BONE", p)),
            _ => unreachable!(),
        };
        builder.authoring_unlocked(parent)?;
        let selected: HashSet<_> = self.objects.iter().map(String::as_str).collect();
        let mut roots = Vec::new();
        let mut detach = BTreeMap::<usize, Vec<String>>::new();
        for id in &self.objects {
            if self.source.mesh(id).is_none()
                && self.source.transform(id).is_none()
                && self.source.bone(id).is_none()
            {
                return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", id));
            }
            let old = self.source.scene_deformer_parent(id).unwrap_or("");
            if selected.contains(old) {
                continue;
            }
            roots.push(id);
            if !old.is_empty() {
                // The reparent solver coalesces all descendants. Separate
                // roots across unselected gaps must be released deepest first.
                let mut depth = 0;
                let mut ancestor = old;
                while !ancestor.is_empty() {
                    if selected.contains(ancestor) {
                        depth += 1;
                    }
                    ancestor = self.source.scene_deformer_parent(ancestor).unwrap_or("");
                }
                detach.entry(depth).or_default().push(id.clone());
            }
        }
        // Convert the frozen source to setup-world space first. In particular
        // no live lookup of a deleted or changed former parent is necessary.
        let mut stage = self.source.builder();
        for group in detach.into_values().rev() {
            convert(&mut stage, group, "")?;
        }
        let world = Self {
            source: stage.preview()?,
            objects: self.objects.clone(),
            domain: self.domain,
        };
        let result = world.install(builder, &PasteDestination::Original, previous, suffix)?;
        convert(
            builder,
            roots
                .into_iter()
                .map(|id| result.copied_ids[id].clone())
                .collect(),
            parent,
        )?;
        self.place_rows(builder, &result.copied_ids, previous, destination);
        Ok(result)
    }
}

fn convert(
    builder: &mut DocumentBuilder,
    sources: Vec<String>,
    parent: &str,
) -> Result<(), Status> {
    let model = builder.content.model();
    let tolerance = DeletionTolerance::default();
    let edit = ReparentEdit {
        sources,
        parent_id: parent.into(),
        strategy: ReparentStrategy::PreserveEditState,
        placement: Some(ReparentPlacement { before: None }),
        tolerance: tolerance.absolute,
        relative_tolerance: tolerance.relative,
        context: Some(ReparentContext {
            parameter_values: builder
                .content
                .character_inputs
                .ordered()
                .map(|p| (p.id().to_owned(), p.domain().default_value))
                .collect(),
            parameter_domain: vec![],
            edit_time_seconds: 0.,
        }),
    };
    let limits = ConversionLimits::default();
    let control = ConversionControl::default();
    let plan = if parent.is_empty() {
        model.plan_deletion_reparent(edit, limits, &control)?
    } else {
        model.plan_reparent_with_control(edit, limits, &control)?
    };
    if plan.baked {
        return Err(Status::error("PASTE_REQUIRES_BAKE", parent));
    }
    builder.install_scene_delta(plan.delta)
}
