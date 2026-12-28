use super::*;

impl Model<'_> {
    pub(crate) fn deletion_scope(
        &self,
        request: &DeletionRequest,
        index: &index::DeletionIndex,
        control: &ConversionControl,
    ) -> Result<(BTreeMap<DeletionObject, DeletionReason>, DeletionReport), Status> {
        let mut roots = BTreeSet::new();
        for root in &request.roots {
            control.checkpoint()?;
            roots.insert(root.clone());
        }
        let mut removed = BTreeMap::new();
        let mut requested = BTreeSet::new();
        for root in &roots {
            control.checkpoint()?;
            let key = root.object();
            if matches!(key.kind, DeletionKind::ControlShape | DeletionKind::Skin) {
                return Err(Status::error(
                    "INVALID_DELETION_TARGET_KIND",
                    "Use the Mesh deletion scope or a rig edit",
                ));
            }
            if matches!(root, DeletionTarget::Record(_))
                && matches!(
                    key.kind,
                    DeletionKind::Mesh
                        | DeletionKind::Glue
                        | DeletionKind::Offscreen
                        | DeletionKind::Part
                        | DeletionKind::Deformer
                )
            {
                return Err(Status::error(
                    "INVALID_DELETION_TARGET_KIND",
                    "Use a named scene scope",
                ));
            }
            if key.owner_id.is_some()
                && !matches!(
                    key.kind,
                    DeletionKind::ExpressionTrack
                        | DeletionKind::ExpressionKey
                        | DeletionKind::MotionEvent
                )
            {
                return Err(Status::error("INVALID_DELETION_NAMESPACE", &key.id));
            }
            let exists = match key.kind {
                DeletionKind::Mesh => self.get_mesh(&key.id).is_some(),
                DeletionKind::Glue => self.get_glue(&key.id).is_some(),
                DeletionKind::Offscreen => self.get_offscreen(&key.id).is_some(),
                DeletionKind::Part => self.get_part(&key.id).is_some(),
                DeletionKind::Deformer => self.get_transform(&key.id).is_some(),
                DeletionKind::DrawingGroup => {
                    self.get_part(&key.id).is_some()
                        && self
                            .draw_order_groups()
                            .into_iter()
                            .flatten()
                            .any(|g| g.owner == key.id)
                }
                DeletionKind::GlueBinding => {
                    self.get_glue(&key.id).is_some_and(|g| g.binding.is_some())
                }
                DeletionKind::Parameter => self.get_parameter(&key.id).is_some(),
                DeletionKind::ParameterFolder => self.get_parameter_group(&key.id).is_some(),
                DeletionKind::Texture => self.content.assets.contains_key(&key.id),
                DeletionKind::Attachment => self.get_attachment(&key.id).is_some(),
                DeletionKind::DisplayInfo | DeletionKind::ModelSettings | DeletionKind::CdiPart => {
                    false
                }
                // Curve identities are validated against the scoped index after
                // expanding scene and parameter roots.
                DeletionKind::MotionTrack
                | DeletionKind::MotionKey
                | DeletionKind::ExpressionTrack
                | DeletionKind::ExpressionKey => true,
                _ => index.objects.contains(&key),
            };
            if !exists {
                return Err(Status::error("MISSING_DELETION_TARGET", &key.id));
            }
            requested.insert(key.clone());
            removed.insert(key, DeletionReason::Requested);
        }
        let mut report = DeletionReport {
            requested: requested.into_iter().collect(),
            requested_scopes: roots.iter().cloned().collect(),
            ..Default::default()
        };
        // Each explicit root contributes its own scope before union. In particular,
        // an explicitly selected Deformer inside a selected Part is not redundant.
        for (organization, graph) in [(true, &index.organization), (false, &index.deformation)] {
            let mut pending: Vec<_> = roots
                .iter()
                .filter_map(|root| match (organization, root) {
                    (true, DeletionTarget::Part(_))
                    | (false, DeletionTarget::Deformer(_) | DeletionTarget::BoneSubtree(_)) => {
                        Some(root.object())
                    }
                    _ => None,
                })
                .collect();
            let mut seen = BTreeSet::new();
            while let Some(owner) = pending.pop() {
                control.checkpoint()?;
                if !seen.insert(owner.clone()) {
                    continue;
                }
                for child in graph.get(&owner.id).into_iter().flatten() {
                    removed
                        .entry(child.clone())
                        .or_insert(DeletionReason::Scope);
                    report.relations.push(DeletionRelation {
                        owner: owner.clone(),
                        field: DeletionField::RequestedScope,
                        target: child.clone(),
                    });
                    if (organization && child.kind == DeletionKind::Part)
                        || (!organization
                            && matches!(child.kind, DeletionKind::Deformer | DeletionKind::Bone))
                    {
                        pending.push(child.clone());
                    }
                }
            }
        }
        let mut folders: Vec<_> = roots
            .iter()
            .filter_map(|r| match r {
                DeletionTarget::ParameterFolderContents(_) => Some(r.object()),
                _ => None,
            })
            .collect();
        let mut seen = BTreeSet::new();
        while let Some(owner) = folders.pop() {
            control.checkpoint()?;
            if !seen.insert(owner.clone()) {
                continue;
            }
            for child in index.folders.get(&owner.id).into_iter().flatten() {
                removed
                    .entry(child.clone())
                    .or_insert(DeletionReason::Scope);
                report.relations.push(DeletionRelation {
                    owner: owner.clone(),
                    field: DeletionField::RequestedScope,
                    target: child.clone(),
                });
                if child.kind == DeletionKind::ParameterFolder {
                    folders.push(child.clone());
                }
            }
        }
        Ok((removed, report))
    }

    /// Include the local alias of each selected key in every using track.
    /// Do this before indexing so locks, budgets, effects and the final
    /// deletion all see the same set. Removing a track alone stays local.
    pub(super) fn expand_linked_keys(
        &self,
        removed: &mut BTreeMap<DeletionObject, DeletionReason>,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let selected: BTreeSet<_> = removed
            .keys()
            .filter(|key| key.kind == DeletionKind::MotionKey)
            .map(|key| key.id.as_str())
            .collect();
        if selected.is_empty() {
            return Ok(());
        }
        // Work in definition key IDs while deciding which edits to propagate.
        // Selecting the last key removes a track, just like the timeline.
        let mut by_function = BTreeMap::<_, BTreeSet<_>>::new();
        for id in self.motion_order() {
            let Some(curves) = self.motion_curves(id) else {
                continue;
            };
            if removed.contains_key(&object(DeletionKind::Motion, id)) {
                continue;
            }
            for usage in curves.shareable_curves() {
                control.checkpoint()?;
                let keys: Vec<_> = usage
                    .keys()
                    .filter(|key| selected.contains(usage.local_key(key)))
                    .collect();
                if keys.is_empty()
                    || keys.len() == usage.motion_channel_curve().segments.len() + 1
                    || removed.contains_key(&object(DeletionKind::MotionTrack, &usage.call.id))
                {
                    continue;
                }
                by_function
                    .entry(&usage.call.function_id)
                    .or_default()
                    .extend(keys);
            }
        }
        if by_function.is_empty() {
            return Ok(());
        }
        for id in self.motion_order() {
            let Some(curves) = self.motion_curves(id) else {
                continue;
            };
            for usage in curves.shareable_curves() {
                let Some(keys) = by_function.get(&usage.call.function_id) else {
                    continue;
                };
                if keys.len() == usage.motion_channel_curve().segments.len() + 1 {
                    // Inconsistent partial selections on different calls must
                    // never turn into an implicit removal of every track.
                    return Err(Status::error("DELETION_EMPTY_TRACK", &usage.call.id));
                }
                for &key in keys {
                    control.checkpoint()?;
                    let local = usage.local_key(key);
                    removed
                        .entry(object(DeletionKind::MotionKey, local))
                        .or_insert(DeletionReason::Dependency);
                }
            }
        }
        Ok(())
    }

    pub(super) fn validate_curve_roots(
        index: &index::DeletionIndex,
        removed: &mut BTreeMap<DeletionObject, DeletionReason>,
        report: &DeletionReport,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        for key in &report.requested {
            control.checkpoint()?;
            if matches!(
                key.kind,
                DeletionKind::MotionTrack
                    | DeletionKind::MotionKey
                    | DeletionKind::ExpressionTrack
                    | DeletionKind::ExpressionKey
            ) && !index.objects.contains(key)
            {
                return Err(Status::error("MISSING_DELETION_TARGET", &key.id));
            }
        }
        // A curve cannot survive without its first persistent key. Selecting
        // all its keys explicitly retires that track and reports the expansion.
        for (owner, children) in &index.owned {
            control.checkpoint()?;
            if matches!(
                owner.kind,
                DeletionKind::MotionTrack | DeletionKind::ExpressionTrack
            ) && !children.is_empty()
                && children.iter().all(|key| removed.contains_key(key))
            {
                removed
                    .entry(owner.clone())
                    .or_insert(DeletionReason::Dependency);
            }
        }
        Ok(())
    }

    pub(crate) fn deletion_scene_binding_target(
        &self,
        binding: &crate::SceneBinding,
    ) -> DeletionObject {
        self.deletion_scene_object(binding.target_id())
            .expect("admitted scene binding target")
    }

    pub(crate) fn deletion_scene_object(&self, id: &str) -> Option<DeletionObject> {
        let kind = if self.get_part(id).is_some() {
            DeletionKind::Part
        } else if self.content.bones.contains_key(id) {
            DeletionKind::Bone
        } else if self.get_transform(id).is_some() {
            DeletionKind::Deformer
        } else if self.get_mesh(id).is_some() {
            DeletionKind::Mesh
        } else if self.get_offscreen(id).is_some() {
            DeletionKind::Offscreen
        } else if self.get_glue(id).is_some() {
            DeletionKind::Glue
        } else {
            return None;
        };
        Some(object(kind, id))
    }
}
