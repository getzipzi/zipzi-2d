//! Expression-owned edits install fragments into the same tracked candidate.
use super::*;

document_reads! {
    pub fn expression_entry(&self, id: &str) -> Option<(&ExpressionAsset, &ExpressionEntry)> {
        self.content
            .expressions
            .shared_map()
            .values()
            .find_map(|asset| {
                asset
                    .entries
                    .iter()
                    .find(|e| e.id == id)
                    .map(|e| (asset.view().as_ref(), e))
            })
    }
    pub fn references_to(&self, id: &str) -> Vec<String> {
        self.content.model().references_to(id)
    }
}

impl DocumentState {
    pub fn expression_projection(&self, id: &str) -> Result<ExpressionProjection, Status> {
        let source = self
            .expression_function(id)
            .ok_or_else(|| Status::error("MISSING_EXPRESSION", id))?;
        let mut projection = self
            .content
            .model()
            .project_contributions(source.entries())?;
        if !source.links.is_empty() {
            let mut seen = std::collections::HashSet::new();
            let bound: std::collections::HashSet<_> = source
                .links
                .values()
                .flat_map(|l| l.outputs.keys())
                .collect();
            let outputs: Vec<_> = projection
                .entries
                .iter()
                .filter_map(|e| {
                    let ExpressionTarget::Resolved { parameter_id } = &e.target else {
                        return None;
                    };
                    (seen.insert(parameter_id) && bound.contains(&e.id)).then(|| e.id.clone())
                })
                .collect();
            if !outputs.is_empty() {
                projection.linked = Some((
                    self.function_snapshot()?,
                    source.binding.instance_id.clone(),
                    outputs,
                ));
            }
        }
        for item in &source.calls {
            if let Some(curve) = item.curve() {
                let crate::function::Domain::Seconds {
                    fps,
                    restricted_beziers,
                    ..
                } = curve.signature.unwrap().domain
                else {
                    unreachable!()
                };
                projection.curves.insert(
                    item.call.id.clone(),
                    (
                        crate::curve::CompiledCurve::compile(
                            curve.initial.point(),
                            &curve.segments,
                            fps,
                        ),
                        restricted_beziers,
                    ),
                );
            }
        }
        Ok(projection)
    }
}
impl DocumentBuilder {
    pub fn expression_projection(&self, id: &str) -> Result<ExpressionProjection, Status> {
        // A domain-shaped candidate has only the initial values. Resolve the
        // same pending curves (including removals and moves) as publication.
        if self.touched.contains_key(&RecordDomain::Expression)
            || !self.touched_parameters.is_empty()
        {
            return self.preview()?.expression_projection(id);
        }
        self.base.expression_projection(id)
    }

    fn put_expression(&mut self, asset: ExpressionAsset) {
        self.touched
            .entry(RecordDomain::Expression)
            .or_default()
            .insert(asset.id.clone());
        self.content
            .expressions
            .insert(asset.id.clone(), asset.into());
    }
    pub(super) fn clear_owned_editor_objects(&mut self, removed: &[String]) {
        if !removed.is_empty()
            && self
                .hierarchy_order()
                .skeleton
                .iter()
                .any(|id| removed.contains(id))
        {
            self.hierarchy_order_mut()
                .skeleton
                .retain(|id| !removed.contains(id));
        }
        if removed
            .iter()
            .any(|id| self.editor_state().objects.contains_key(id))
        {
            self.roots_touched.insert(RootDomain::EditorState);
            let state = Arc::make_mut(&mut self.content.editor_state).edit();
            for id in removed {
                state.objects.remove(id);
            }
        }
    }
    pub fn create_expression(&mut self, asset: ExpressionAsset) -> Result<(), Status> {
        self.write(|this| {
            this.check_new_id(&asset.id)?;
            this.put_expression(asset);
            Ok(())
        })
    }
    pub fn replace_expression(&mut self, asset: ExpressionAsset) -> Result<(), Status> {
        self.write(|this| {
            let old = this
                .expression(&asset.id)
                .ok_or_else(|| Status::error("MISSING_EXPRESSION", &asset.id))?;
            let model = this.content.model();
            model.validate_expression_unlocked(&asset)?;
            let removed: Vec<_> = old
                .entries
                .iter()
                .filter(|e| !asset.entries.iter().any(|next| next.id == e.id))
                .map(|e| e.id.clone())
                .collect();
            this.clear_owned_editor_objects(&removed);
            this.put_expression(asset);
            Ok(())
        })
    }
    pub fn remove_expression(&mut self, id: &str) -> Result<(), Status> {
        self.edit_expression(ExpressionEdit::Delete { id: id.into() })
    }

    /// Plan against this exact working candidate and immediately install the
    /// affected records. Publication and query provenance belong to SDK Draft.
    pub fn edit_expression(&mut self, edit: ExpressionEdit) -> Result<(), Status> {
        self.write(|this| {
            let changes = this.content.model().expression_changes(edit)?;
            let copied = changes
                .copied_entries
                .iter()
                .cloned()
                .collect::<BTreeMap<_, _>>();
            if !changes.copied_entries.is_empty() {
                // The edit planner pairs IDs in document order, which can
                // differ from selection order. Include earlier edits in this draft.
                let originals: HashMap<_, _> = this
                    .base
                    .expression_order()
                    .iter()
                    .filter_map(|id| this.base.expression_function(id))
                    .flat_map(|s| &s.calls)
                    .filter_map(|c| Some((c.call.id.as_str(), c.curve()?)))
                    .collect();
                for (old, new) in changes.copied_entries {
                    let curve = match this.contribution_edits.get(&old) {
                        Some(pending) => pending.as_ref(),
                        None => originals.get(old.as_str()).copied(),
                    };
                    if let Some(mut copy) = curve.cloned() {
                        copy.initial.id.clone_from(&new);
                        this.contribution_edits.insert(new, Some(copy));
                    }
                }
            }
            if let ExpressionEdit::PatchEntry { id, fields, .. } = changes.edit {
                let (asset, _) = this.expression_entry(&id).unwrap();
                let mut asset = asset.clone();
                let entry = asset.entries.iter_mut().find(|e| e.id == id).unwrap();
                entry.target = fields.target;
                entry.value = fields.value;
                entry.blend = fields.blend;
                this.put_expression(asset);
            } else {
                // Retain metadata of entries moving between owners; only truly
                // removed identities lose their EditorState.
                let mut removed: Vec<_> = changes
                    .affected_entries
                    .iter()
                    .filter(|id| {
                        !changes
                            .replacements
                            .iter()
                            .any(|a| a.entries.iter().any(|e| &e.id == *id))
                    })
                    .cloned()
                    .collect();
                removed.extend(changes.removed.iter().cloned());
                this.clear_owned_editor_objects(&removed);
                for id in changes.removed {
                    this.touched
                        .entry(RecordDomain::Expression)
                        .or_default()
                        .insert(id.clone());
                    this.content.expressions.remove(&id);
                }
                for asset in changes.replacements {
                    this.put_expression(asset);
                }
                if this.expression_order() != changes.order {
                    this.reorder(RecordDomain::Expression, changes.order)?;
                }
            }
            if !copied.is_empty() {
                this.copy_expression_links(&this.base.clone(), &copied)?;
            }
            Ok(())
        })
    }
}
