//! Parameter and hierarchy presentation derived from the current document.
use super::*;
use crate::HierarchyKind;
use zipzi_core::{
    document::ReferenceEntryAllocation,
    state::{ContentId, DocumentState},
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ObjectKind, ObjectRef};
    use std::sync::atomic::Ordering;

    #[test]
    fn parameter_visuals_keep_shared_base_across_preview_and_selection() -> Result<()> {
        let mut doc = Document::new_blank()?;
        let id = doc.create_parameter(crate::ParameterDraft {
            runtime_id: "Drive".into(),
            ..Default::default()
        })?;
        let base = doc.parameter_visuals();
        doc.set_preview_parameter(&id, 0.5)?;
        assert!(Arc::ptr_eq(&base, &doc.parameter_visuals()));
        let targets = ["selected target".to_owned()];
        let selection = doc.parameter_visuals_for_targets(&targets);
        assert!(Arc::ptr_eq(
            &selection,
            &doc.parameter_visuals_for_targets(&targets)
        ));
        assert!(Arc::ptr_eq(&base, &doc.parameter_visuals()));
        doc.create_parameter(crate::ParameterDraft {
            runtime_id: "Second".into(),
            ..Default::default()
        })?;
        assert_eq!(doc.parameter_visuals().len(), 2);
        assert_eq!(base.len(), 1);
        Ok(())
    }

    #[test]
    fn parameter_links_refresh_reference_rows_and_keep_unrelated_index_slots() -> Result<()> {
        let mut doc = Document::new_blank()?;
        let a = doc.create_parameter(crate::ParameterDraft {
            runtime_id: "ParamX".into(),
            ..Default::default()
        })?;
        let b = doc.create_parameter(crate::ParameterDraft {
            runtime_id: "ParamY".into(),
            ..Default::default()
        })?;
        let parameter = ObjectRef::new(ObjectKind::Parameter, &a);
        let baseline = doc.object_index();
        let layout = doc.evaluation_layout_id();
        let builds = doc.projections.object_index_builds.load(Ordering::Relaxed);

        doc.toggle_parameter_link(&a)?;
        let linked = doc.object_index();
        let set = linked
            .objects
            .iter()
            .find(|row| row.reference.kind == ObjectKind::CdiCombinedSet)
            .unwrap();
        assert_eq!(linked.outgoing(&set.reference).count(), 2);
        assert_eq!(
            linked
                .incoming(&parameter)
                .filter(|r| r.kind == crate::RelationKind::ReferenceTarget)
                .count(),
            1
        );
        assert_eq!(doc.parameter_links(), vec![(a.clone(), b.clone())]);
        assert!(std::ptr::eq(
            baseline.get(&parameter).unwrap(),
            linked.get(&parameter).unwrap()
        ));
        assert!(baseline.get(&set.reference).is_none());
        assert_eq!(doc.evaluation_layout_id(), layout);

        doc.undo()?;
        assert!(doc.object_index().get(&set.reference).is_none());
        doc.redo()?;
        assert!(doc.object_index().get(&set.reference).is_some());
        doc.toggle_parameter_link(&b)?;
        assert!(doc.object_index().get(&set.reference).is_none());
        assert_eq!(
            doc.object_index()
                .incoming(&parameter)
                .filter(|r| r.kind == crate::RelationKind::ReferenceTarget)
                .count(),
            0
        );
        assert_eq!(linked.outgoing(&set.reference).count(), 2);
        assert!(doc.parameter_links().is_empty());
        assert_eq!(
            doc.projections.object_index_builds.load(Ordering::Relaxed),
            builds
        );
        Ok(())
    }
}

impl Document {
    pub fn parameters(&self) -> Vec<ParameterValue> {
        let model = self.model();
        let groups: HashMap<_, _> = model
            .display_info()
            .parameters
            .iter()
            .flatten()
            .filter_map(|entry| match entry {
                zipzi_core::document::CdiParameterEntry::Resolved {
                    parameter_id,
                    group_id,
                    ..
                } => Some((parameter_id.as_str(), group_id.clone())),
                _ => None,
            })
            .collect();
        sorting::ordered_parameter_ids(&model)
            .iter()
            .filter_map(|id| {
                let parameter = model.parameter(id)?;
                Some(ParameterValue {
                    id: id.clone(),
                    group_id: groups.get(id.as_str()).cloned().flatten(),
                    name: if parameter.name.is_empty() {
                        parameter.runtime_id.clone()
                    } else {
                        parameter.name.clone()
                    },
                    minimum: parameter.minimum,
                    maximum: parameter.maximum,
                    default_value: parameter.default_value,
                    value: self.parameter_edit_input(parameter),
                    decimal_places: parameter.decimal_places.clamp(0, 9) as usize,
                })
            })
            .collect()
    }

    pub fn parameter_model_revision(&self) -> u64 {
        self.projection_revision
    }

    /// Adjacent parameter pairs `(top_id, bottom_id)` persisted in `DisplayInfo::combined_parameters`
    /// that currently sit on consecutive rows in the same parameter group.
    pub fn parameter_links(&self) -> Vec<(String, String)> {
        let parameters = self.parameters();
        let layout = crate::ParameterLayout::new(&self.parameter_groups(), &parameters, "");
        let mut adjacent_next = HashMap::new();
        for window in layout.rows().windows(2) {
            if let [
                crate::ParameterRow::Parameter { index: top, .. },
                crate::ParameterRow::Parameter { index: bottom, .. },
            ] = window
            {
                let a = &parameters[*top];
                let b = &parameters[*bottom];
                if a.group_id == b.group_id {
                    adjacent_next.insert(a.id.as_str(), b.id.as_str());
                }
            }
        }
        let model = self.model();
        let mut used = std::collections::HashSet::new();
        let mut links = Vec::new();
        for set in model.display_info().combined_parameters.iter().flatten() {
            let mut resolved = set
                .members
                .iter()
                .filter_map(|member| match &member.target {
                    zipzi_core::document::CdiParameterRef::Resolved { parameter_id } => {
                        Some(parameter_id.as_str())
                    }
                    _ => None,
                });
            let (Some(first), Some(second)) = (resolved.next(), resolved.next()) else {
                continue;
            };
            if adjacent_next.get(first) == Some(&second)
                && !used.contains(first)
                && !used.contains(second)
            {
                used.insert(first);
                used.insert(second);
                links.push((first.to_owned(), second.to_owned()));
            }
        }
        links
    }

    pub fn parameter_link_partner(&self, parameter_id: &str) -> Option<(String, String)> {
        self.parameter_links()
            .into_iter()
            .find(|(top, bottom)| top == parameter_id || bottom == parameter_id)
    }

    pub fn adjacent_next_parameter(&self, parameter_id: &str) -> Option<String> {
        let parameters = self.parameters();
        let layout = crate::ParameterLayout::new(&self.parameter_groups(), &parameters, "");
        layout.rows().windows(2).find_map(|window| match window {
            [
                crate::ParameterRow::Parameter { index: top, .. },
                crate::ParameterRow::Parameter { index: bottom, .. },
            ] => {
                let a = &parameters[*top];
                let b = &parameters[*bottom];
                (a.id == parameter_id && a.group_id == b.group_id).then(|| b.id.clone())
            }
            _ => None,
        })
    }

    pub fn toggle_parameter_link(&mut self, parameter_id: &str) -> Result<crate::OperationResult> {
        ensure!(
            self.gesture().is_none(),
            "Finish the active editor gesture first"
        );
        ensure!(
            self.model().parameter(parameter_id).is_some(),
            "Parameter no longer exists"
        );
        if let Some((top_id, bottom_id)) = self.parameter_link_partner(parameter_id) {
            let ids: Vec<_> = self
                .model()
                .display_info()
                .combined_parameters
                .iter()
                .flatten()
                .filter(|set| {
                    set.members.iter().any(|member| {
                        matches!(
                            &member.target,
                            zipzi_core::document::CdiParameterRef::Resolved { parameter_id }
                                if parameter_id == &top_id || parameter_id == &bottom_id
                        )
                    })
                })
                .map(|set| set.id.clone())
                .collect();
            let plan =
                self.plan_reference_authoring(zipzi_contract::document::ReferenceEdit::Delete {
                    ids,
                })?;
            return self.execute_reference_authoring(&plan);
        }
        let next_id = self
            .adjacent_next_parameter(parameter_id)
            .ok_or_else(|| anyhow!("Select a parameter with an adjacent next parameter"))?;
        ensure!(
            self.parameter_link_partner(&next_id).is_none(),
            "The next parameter is already linked"
        );
        let version = self.session.version();
        let before = self.session.document();
        let mut edit = self.session.begin_draft("Link parameters", Some(version))?;
        edit.apply(|candidate| {
            let mut info = candidate.read_document()?.display_info().clone();
            let sets = info.combined_parameters.get_or_insert_with(Vec::new);
            sets.retain(|set| {
                !set.members.iter().any(|member| {
                    matches!(
                        &member.target,
                        zipzi_core::document::CdiParameterRef::Resolved {
                            parameter_id: existing
                        } if existing == parameter_id || existing == &next_id
                    )
                })
            });
            sets.push(zipzi_core::document::CdiCombinedSet {
                id: Uuid::new_v4().to_string(),
                members: vec![
                    zipzi_core::document::ReferenceEntry::new(
                        zipzi_core::document::CdiParameterRef::Resolved {
                            parameter_id: parameter_id.to_owned(),
                        },
                    ),
                    zipzi_core::document::ReferenceEntry::new(
                        zipzi_core::document::CdiParameterRef::Resolved {
                            parameter_id: next_id.clone(),
                        },
                    ),
                ],
            });
            Ok(candidate.replace_display_info(info)?)
        })?;
        let receipt = edit.commit_to(&mut self.session)?;
        self.pristine_blank = None;
        self.consume_authoring_receipt(&receipt, Some(&before));
        Ok(self.authoring_result(receipt))
    }

    pub fn parameter_visuals(&self) -> Arc<HashMap<String, ParameterVisual>> {
        self.parameter_visuals_for_selection(
            &self
                .context
                .selections
                .iter()
                .map(|target| target.id.as_str())
                .collect::<Vec<_>>(),
        )
    }

    /// Aggregate keys for an explicit selection without losing target coverage.
    pub fn parameter_visuals_for_targets(
        &self,
        selected_targets: &[String],
    ) -> Arc<HashMap<String, ParameterVisual>> {
        let targets = selected_targets
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>();
        self.parameter_visuals_for_selection(&targets)
    }

    fn parameter_visuals_for_selection(
        &self,
        targets: &[&str],
    ) -> Arc<HashMap<String, ParameterVisual>> {
        let view = self.view();
        let model = view.model();
        let mut cache = self.projections.parameter_visuals.lock().unwrap();
        if cache.content != Some(model.content_id()) {
            cache.content = Some(model.content_id());
            cache.base = Arc::new(build_parameter_visuals(model));
            cache.selected = None;
        }
        if targets.is_empty() {
            return cache.base.clone();
        }
        if let Some(selection) = &cache.selected
            && selection
                .targets
                .iter()
                .map(String::as_str)
                .eq(targets.iter().copied())
        {
            return selection.visuals.clone();
        }
        let selected_targets: std::collections::HashSet<_> = targets.iter().copied().collect();
        let mut visuals = cache.base.as_ref().clone();
        for visual in visuals.values_mut() {
            for key in &mut visual.keys {
                let count = key
                    .targets
                    .iter()
                    .filter(|id| selected_targets.contains(id.as_str()))
                    .count();
                for grid in &mut key.grids {
                    grid.selected = selected_targets.contains(grid.target.as_ref());
                    grid.selection_size = selected_targets.len();
                }
                key.selected = count > 0;
                key.partial = count > 0 && count < selected_targets.len();
            }
        }
        let visuals = Arc::new(visuals);
        cache.selected = Some(SelectedParameterVisuals {
            targets: targets.iter().map(|&target| target.to_owned()).collect(),
            visuals: visuals.clone(),
        });
        visuals
    }

    pub fn parameter_keyform_availability(
        &self,
        parameter_id: &str,
    ) -> ParameterKeyformAvailability {
        use crate::ObjectKind::{Bone, Deformer, Mesh, MeshBinding, Part, SceneBinding};
        use ParameterKeyformAvailability::*;
        let view = self.view();
        let model = view.model();
        let Some(parameter) = model.parameter(parameter_id) else {
            return SelectParameter;
        };
        if parameter.kind != ParameterKind::Normal {
            return NormalOnly;
        }
        let targets = self
            .context
            .selections
            .iter()
            .filter(|target| matches!(target.kind, Mesh | Deformer | Part | Bone))
            .collect::<Vec<_>>();
        if targets.is_empty() {
            return SelectTarget;
        }

        let grid = self.keyform_grid_selection(parameter_id);
        let current = if let Some(axis) = &grid {
            axis.cursor
        } else if let Ok(value) = self.keyform_coordinate(model, parameter) {
            value
        } else {
            return Unavailable;
        };
        let content = model.content_id();
        let mut coverage = self.projections.parameter_keyforms.lock().unwrap();
        if coverage.content != Some(content)
            || coverage.parameter != parameter_id
            || !coverage.targets.iter().eq(targets.iter().copied())
        {
            let index = view.object_index();
            let endpoints = [parameter.minimum, parameter.maximum];
            let midpoint = endpoints[0] + (endpoints[1] - endpoints[0]) / 2.;
            let mut requires_review = false;
            let axes: Vec<_> = targets
                .iter()
                .map(|&target| {
                    index
                        .bindings
                        .iter()
                        .find(|binding| {
                            !binding.blend
                                && matches!(binding.reference.kind, MeshBinding | SceneBinding)
                                && &binding.target == target
                        })
                        .and_then(|binding| {
                            let axis = binding
                                .axes
                                .iter()
                                .find(|axis| axis.parameter_id == parameter_id)?;
                            requires_review |= binding.axes.len() > 1 || axis.keys.len() == 1;
                            Some(axis)
                        })
                        .map(|axis| axis.keys.clone())
                })
                .collect();
            *coverage = KeyformCoverage {
                content: Some(content),
                parameter: parameter_id.to_owned(),
                targets: targets.into_iter().cloned().collect(),
                requires_review,
                endpoints_present: axes.iter().all(|axis| {
                    axis.as_ref()
                        .is_some_and(|keys| endpoints.iter().all(|key| keys.contains(key)))
                }),
                midpoints_present: axes
                    .iter()
                    .all(|axis| axis.as_ref().is_some_and(|keys| keys.contains(&midpoint))),
                axes,
            };
        }
        let covered = coverage
            .axes
            .iter()
            .filter(|axis| axis.as_ref().is_some_and(|keys| keys.contains(&current)))
            .count();
        Actions {
            add_current: grid
                .as_ref()
                .map_or(covered != coverage.axes.len(), |view| {
                    view.missing_selected_rows().next().is_some()
                        || (view.selected_rows.len() < coverage.axes.len()
                            && covered != coverage.axes.len())
                }),
            delete_current: covered != 0 && !coverage.requires_review,
            requires_review: coverage.requires_review,
            add_endpoints: !coverage.endpoints_present,
            add_three: !(coverage.endpoints_present && coverage.midpoints_present),
            delete_all: !coverage.requires_review && coverage.axes.iter().any(Option::is_some),
        }
    }

    pub fn part_tree(&self) -> Vec<TreeNode> {
        self.structure_tree(HierarchyKind::Part)
    }
    pub fn deformer_tree(&self) -> Vec<TreeNode> {
        self.structure_tree(HierarchyKind::Deformer)
    }
    pub fn bone_tree(&self) -> Vec<TreeNode> {
        self.structure_tree(HierarchyKind::Bone)
    }

    pub fn structure_tree(&self, hierarchy: HierarchyKind) -> Vec<TreeNode> {
        self.view().structure_tree(hierarchy)
    }
}

pub enum ParameterKeyformAvailability {
    Unavailable,
    SelectParameter,
    NormalOnly,
    SelectTarget,
    Actions {
        add_current: bool,
        delete_current: bool,
        requires_review: bool,
        add_endpoints: bool,
        add_three: bool,
        delete_all: bool,
    },
}

#[derive(Default)]
pub(super) struct KeyformCoverage {
    content: Option<ContentId>,
    parameter: String,
    targets: Vec<crate::ObjectRef>,
    axes: Vec<Option<Vec<f32>>>,
    requires_review: bool,
    endpoints_present: bool,
    midpoints_present: bool,
}

#[derive(Default)]
pub(super) struct ParameterVisualCache {
    content: Option<ContentId>,
    base: Arc<HashMap<String, ParameterVisual>>,
    selected: Option<SelectedParameterVisuals>,
}

struct SelectedParameterVisuals {
    targets: Vec<String>,
    visuals: Arc<HashMap<String, ParameterVisual>>,
}

impl ParameterVisual {
    /// Join by binding before combining coordinates. Only actual grid points
    /// are clickable, even if independent bindings happen to share a target.
    pub fn joint_keys(&self, vertical: &Self) -> Vec<ParameterGridPoint> {
        use std::collections::{BTreeMap, HashSet};
        let mut columns = HashMap::new();
        for (x, key) in self.keys.iter().enumerate() {
            for grid in &key.grids {
                columns
                    .entry(&grid.binding)
                    .or_insert_with(Vec::new)
                    .push(x);
            }
        }
        let mut points = BTreeMap::new();
        for (y, key) in vertical.keys.iter().enumerate() {
            for grid in &key.grids {
                let Some(xs) = columns.get(&grid.binding) else {
                    continue;
                };
                for &x in xs {
                    let (size, targets) = points
                        .entry((x, y))
                        .or_insert_with(|| (grid.selection_size, HashSet::new()));
                    if grid.selected {
                        targets.insert(grid.target.as_ref());
                    }
                    debug_assert_eq!(*size, grid.selection_size);
                }
            }
        }
        points
            .into_iter()
            .map(|((x, y), (size, targets))| ParameterGridPoint {
                x: self.keys[x].value,
                y: vertical.keys[y].value,
                selected: !targets.is_empty(),
                partial: !targets.is_empty() && targets.len() < size,
            })
            .collect()
    }
}

fn build_parameter_visuals(model: &DocumentState) -> HashMap<String, ParameterVisual> {
    let mut visuals: HashMap<_, _> = model
        .parameter_order()
        .iter()
        .filter_map(|id| {
            let p = model.parameter(id)?;
            Some((
                id.clone(),
                ParameterVisual {
                    kind: p.kind,
                    repeat: p.repeat,
                    keys: Vec::new(),
                },
            ))
        })
        .collect();
    let mut add_axis = |parameter_id: &str,
                        values: &[f32],
                        target: &str,
                        base: Option<f32>,
                        grid: Option<&ParameterGridSource>,
                        property: Option<&str>| {
        if let Some(visual) = visuals.get_mut(parameter_id) {
            for &value in values {
                if let Some(key) = visual.keys.iter_mut().find(|key| key.value == value) {
                    if !key.targets.iter().any(|id| id == target) {
                        key.targets.push(target.to_owned());
                    }
                    key.base |= base == Some(value);
                    key.grids.extend(grid.cloned());
                    key.shape |= property.is_none();
                    key.properties.extend(property.map(str::to_owned));
                } else {
                    visual.keys.push(ParameterKey {
                        value,
                        selected: false,
                        partial: false,
                        targets: vec![target.to_owned()],
                        base: base == Some(value),
                        grids: grid.cloned().into_iter().collect(),
                        shape: property.is_none(),
                        properties: property.map(str::to_owned).into_iter().collect(),
                    });
                }
            }
        }
    };
    let joint = |kind, id: &str, target: &str, dimensions: usize| {
        (dimensions > 1).then(|| ParameterGridSource {
            binding: Arc::new(crate::ObjectRef::new(kind, id)),
            target: target.into(),
            selected: false,
            selection_size: 0,
        })
    };
    for id in model.binding_order() {
        if let Some(binding) = model.binding(id) {
            let grid = joint(
                crate::ObjectKind::MeshBinding,
                id,
                &binding.mesh_id,
                binding.axes.len(),
            );
            for axis in &binding.axes {
                add_axis(
                    &axis.parameter_id,
                    &axis.keys,
                    &binding.mesh_id,
                    None,
                    grid.as_ref(),
                    None,
                );
            }
        }
    }
    for id in model.scene_binding_order() {
        if let Some(binding) = model.scene_binding(id) {
            let grid = joint(
                crate::ObjectKind::SceneBinding,
                id,
                binding.target_id(),
                binding.axes.len(),
            );
            for axis in &binding.axes {
                add_axis(
                    &axis.parameter_id,
                    &axis.keys,
                    binding.target_id(),
                    None,
                    grid.as_ref(),
                    None,
                );
            }
        }
    }
    for id in model.glue_order() {
        if let Some(binding) = model.glue(id).and_then(|glue| glue.binding.as_ref()) {
            let grid = joint(crate::ObjectKind::GlueBinding, id, id, binding.axes.len());
            for axis in &binding.axes {
                add_axis(
                    &axis.parameter_id,
                    &axis.keys,
                    id,
                    None,
                    grid.as_ref(),
                    None,
                );
            }
        }
    }
    // A key table alone is not an object binding (it can exist unused).
    for id in model.blend_binding_order() {
        if let Some(binding) = model.blend_binding(id) {
            if let Some(table) = model.blend_key_table(&binding.key_table_id) {
                add_axis(
                    &table.parameter_id,
                    &table.keys,
                    &binding.target_id,
                    table.keys.get(table.base_key_idx).copied(),
                    None,
                    None,
                );
            }
        }
    }
    if let Some(program) = model.function_program() {
        for row in crate::timeline::projected_properties(model, None) {
            let Some(target) = row.property.channel.object() else {
                continue;
            };
            let Some(zipzi_core::function::FunctionDef::Curve(c)) = program.definition(&row.source)
            else {
                continue;
            };
            let times = std::iter::once(c.initial.time)
                .chain(c.segments.iter().map(|s| s.end.time))
                .collect::<Vec<_>>();
            add_axis(
                &row.axis,
                &times,
                &target.id,
                None,
                None,
                Some(&row.property.name),
            );
        }
    }
    for visual in visuals.values_mut() {
        for key in &mut visual.keys {
            key.targets.sort();
        }
        visual.keys.sort_by(|a, b| a.value.total_cmp(&b.value));
    }
    visuals
}

impl view::DocumentProjections {
    pub(super) fn retain_hierarchy_trees(
        &self,
        previous: &Arc<crate::ObjectIndex>,
        current: &Arc<crate::ObjectIndex>,
    ) {
        for tree in self.trees.lock().unwrap().iter_mut().flatten() {
            if Arc::ptr_eq(&tree.index, previous) {
                tree.index = current.clone();
            }
        }
    }
}

impl DocumentView {
    pub fn structure_tree(&self, hierarchy: HierarchyKind) -> Vec<TreeNode> {
        let index = self.object_index();
        let mut cache = self.projections.trees.lock().unwrap();
        let cached = &mut cache[hierarchy as usize];
        if cached
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(&old.index, &index))
        {
            *cached = Some(crate::tree::TreeProjection {
                nodes: self.build_structure_tree(hierarchy, &index),
                index,
            });
        }
        let mut nodes = cached.as_ref().unwrap().nodes.clone();
        drop(cache);
        let model = self.model();
        fn refresh(nodes: &mut [TreeNode], model: &zipzi_core::state::DocumentState) {
            for node in nodes {
                if node.visible.is_some() {
                    node.visible = Some(!model.editor_state().get(&node.id).hidden_in_editor);
                }
                (node.display_color, node.display_opacity) = node.display_color_and_opacity(model);
                match node.kind {
                    TreeNodeKind::Skeletal(crate::ObjectKind::Bone) => {
                        node.bone_icon = node.bone_icon_in(model).map(str::to_owned);
                    }
                    TreeNodeKind::Mesh => {
                        node.triangles = model.mesh(&node.id).map(|mesh| mesh.triangles.len());
                    }
                    _ => {}
                }
                refresh(&mut node.children, model);
            }
        }
        refresh(&mut nodes, model);
        nodes
    }

    fn build_structure_tree(
        &self,
        hierarchy: HierarchyKind,
        index: &crate::ObjectIndex,
    ) -> Vec<TreeNode> {
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("editor.build_structure_tree");
        use crate::ObjectKind as K;
        let mut nodes = Vec::new();
        let mut references = Vec::new();
        let model = self.model();
        let rig = model.rig();
        let mesh_slots: std::collections::HashMap<_, _> = rig
            .into_iter()
            .filter(|_| hierarchy == HierarchyKind::Bone)
            .flat_map(|rig| rig.slot_members())
            .filter_map(|(slot, m)| Some((m.mesh_id()?, (slot, m))))
            .collect();
        let mut active = std::collections::HashSet::new();
        if hierarchy == HierarchyKind::Bone
            && let Some(rig) = rig
            && let Ok(Some(prepared)) = model.prepared_rig()
            && let Ok(selected) = prepared.slot_members(None, &[])
        {
            active.extend(
                rig.slots
                    .iter()
                    .zip(selected)
                    .filter_map(|(slot, index)| Some(slot.members.get(index?)?.target_id())),
            );
        }
        let layout = model.hierarchy_layout(hierarchy.projection().hierarchy().unwrap());
        for x in index.tree_objects() {
            if layout.rank(&x.reference.id).is_none() {
                continue;
            }
            let kind = match x.reference.kind {
                K::Part if hierarchy == HierarchyKind::Part => TreeNodeKind::Part,
                K::Bone => TreeNodeKind::Skeletal(K::Bone),
                kind @ (K::Slot | K::Placeholder | K::ControlShape)
                    if hierarchy == HierarchyKind::Bone =>
                {
                    TreeNodeKind::Skeletal(kind)
                }
                K::Mesh => TreeNodeKind::Mesh,
                K::Deformer if hierarchy != HierarchyKind::Bone => {
                    match model.transform(&x.reference.id).map(|t| t.kind()) {
                        Some(zipzi_core::TransformKind::Rotation) => TreeNodeKind::RotationDeformer,
                        _ => TreeNodeKind::WarpDeformer,
                    }
                }
                _ => continue,
            };
            let mesh_member = mesh_slots.get(x.reference.id.as_str()).copied();
            let mut node = TreeNode::new(x.reference.id.clone(), x.name.clone(), kind);
            node.slot_setup_active = mesh_member
                .is_some_and(|(_, member)| active.contains(member.target_id()))
                || (x.reference.kind == K::ControlShape
                    && active.contains(x.reference.id.as_str()));
            node.region = mesh_member.is_some_and(|(_, m)| {
                matches!(
                    m,
                    zipzi_core::skeleton::SlotMember::Mesh { region: true, .. }
                )
            });
            node.offscreen =
                kind == TreeNodeKind::Part && model.offscreen_for_part(&node.id).is_some();
            node.diagnostic = x.diagnostic.clone();
            node.visible = x
                .reference
                .kind
                .supports_tree_state()
                .then(|| !model.editor_state().get(&node.id).hidden_in_editor);
            references.push(x.reference.clone());
            nodes.push(node);
        }
        let slots: HashMap<_, _> = references
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.as_str(), i))
            .collect();
        let mut parents = Vec::new();
        let mut unowned = Vec::new();
        let mut broken = Vec::new();
        for (i, r) in references.iter().enumerate() {
            let target = layout.parent(&r.id);
            let parent = target.and_then(|r| slots.get(r)).copied();
            if let Some(target) = target.filter(|_| parent.is_none()) {
                nodes[i].diagnostic = Some(format!("Missing parent: {target}"));
                broken.push(i);
            } else if hierarchy != HierarchyKind::Bone
                && parent.is_none()
                && (r.kind == K::Mesh
                    || (hierarchy == HierarchyKind::Part && r.kind == K::Deformer))
            {
                unowned.push(i);
            }
            parents.push(parent);
        }
        for i in 0..nodes.len() {
            let mut visited = std::collections::HashSet::new();
            let mut cursor = Some(i);
            while let Some(j) = cursor {
                if !visited.insert(j) {
                    nodes[i].diagnostic = Some("Parent cycle".into());
                    broken.push(i);
                    break;
                }
                cursor = parents[j];
            }
        }
        let mut add_group = |id: &str, name: &str, items: &[usize], nodes: &mut Vec<TreeNode>| {
            if !items.is_empty() {
                let slot = nodes.len();
                nodes.push(TreeNode::new(id.into(), name.into(), TreeNodeKind::Group));
                for &i in items {
                    parents[i] = Some(slot);
                }
                parents.push(None);
            }
        };
        unowned.retain(|i| !broken.contains(i));
        add_group(
            "unowned",
            if hierarchy == HierarchyKind::Deformer {
                "No deformer parent"
            } else {
                "Unassigned to Part"
            },
            &unowned,
            &mut nodes,
        );
        add_group(
            "invalid",
            "Missing references / cycles",
            &broken,
            &mut nodes,
        );
        let mut tree = nest_nodes(nodes, parents);
        fn sort(nodes: &mut [TreeNode], layout: &zipzi_core::state::HierarchyLayout<'_>) {
            nodes.sort_by_key(|node| layout.rank(&node.id).unwrap_or(usize::MAX));
            for node in nodes {
                sort(&mut node.children, layout);
            }
        }
        sort(&mut tree, &layout);
        tree
    }
}
