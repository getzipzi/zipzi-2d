//! Parameter and hierarchy presentation derived from the current document.
use super::*;
use crate::HierarchyKind;
use zipzi_core::document::ReferenceEntryAllocation;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ObjectKind, ObjectRef};
    use std::sync::atomic::Ordering;

    #[test]
    fn parameter_links_refresh_reference_rows_and_keep_unrelated_index_slots() -> Result<()> {
        let mut doc = Document::new_blank()?;
        let a = doc.create_parameter(crate::NewParameter {
            runtime_id: "ParamX".into(),
            ..Default::default()
        })?;
        let b = doc.create_parameter(crate::NewParameter {
            runtime_id: "ParamY".into(),
            ..Default::default()
        })?;
        let parameter = ObjectRef::new(ObjectKind::Parameter, &a);
        let baseline = doc.object_index();
        let layout = doc.evaluation_layout_id();
        let builds = doc.object_index_builds.load(Ordering::Relaxed);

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
        assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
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
                    value: self
                        .session
                        .preview_values()
                        .get(id)
                        .copied()
                        .unwrap_or(parameter.default_value)
                        .clamp(parameter.minimum, parameter.maximum),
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
            self.pending.is_none(),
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

    pub fn parameter_visuals(&self) -> HashMap<String, ParameterVisual> {
        let mut visuals = self.parameter_visuals_for_targets(
            &self
                .context
                .selections
                .iter()
                .map(|r| r.id.clone())
                .collect::<Vec<_>>(),
        );
        if let Some(b) = self
            .context
            .active_binding
            .as_ref()
            .and_then(|r| self.object_index().binding(r).cloned())
        {
            for axis in &b.axes {
                if let Some(v) = visuals.get_mut(&axis.parameter_id) {
                    v.keys = axis
                        .keys
                        .iter()
                        .map(|&value| ParameterKey {
                            value,
                            selected: true,
                            partial: false,
                            targets: vec![b.target.id.clone()],
                            base: false,
                        })
                        .collect();
                }
            }
        }
        visuals
    }

    /// Aggregate keys for an explicit selection without losing target coverage.
    pub fn parameter_visuals_for_targets(
        &self,
        selected_targets: &[String],
    ) -> HashMap<String, ParameterVisual> {
        let selected_targets: std::collections::HashSet<_> = selected_targets.iter().collect();
        let model = self.model();
        let mut visuals: HashMap<_, _> = self
            .session
            .parameter_ids()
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
        let mut add_axis = |parameter_id: &str, values: &[f32], target: &str, base: Option<f32>| {
            if let Some(visual) = visuals.get_mut(parameter_id) {
                for &value in values {
                    if let Some(key) = visual.keys.iter_mut().find(|key| key.value == value) {
                        if !key.targets.iter().any(|id| id == target) {
                            key.targets.push(target.to_owned());
                        }
                        key.base |= base == Some(value);
                    } else {
                        visual.keys.push(ParameterKey {
                            value,
                            selected: false,
                            partial: false,
                            targets: vec![target.to_owned()],
                            base: base == Some(value),
                        });
                    }
                }
            }
        };
        for id in model.binding_order() {
            if let Some(binding) = model.binding(id) {
                for axis in &binding.axes {
                    add_axis(&axis.parameter_id, &axis.keys, &binding.mesh_id, None);
                }
            }
        }
        for id in model.scene_binding_order() {
            if let Some(binding) = model.scene_binding(id) {
                for axis in &binding.axes {
                    add_axis(&axis.parameter_id, &axis.keys, binding.target_id(), None);
                }
            }
        }
        for id in model.glue_order() {
            if let Some(binding) = model.glue(id).and_then(|glue| glue.binding.as_ref()) {
                for axis in &binding.axes {
                    add_axis(&axis.parameter_id, &axis.keys, id, None);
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
                    );
                }
            }
        }
        for visual in visuals.values_mut() {
            for key in &mut visual.keys {
                key.targets.sort();
                let count = key
                    .targets
                    .iter()
                    .filter(|id| selected_targets.contains(id))
                    .count();
                key.selected = count > 0;
                key.partial = count > 0 && count < selected_targets.len();
            }
            visual.keys.sort_by(|a, b| a.value.total_cmp(&b.value));
        }
        visuals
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
        let index = self.object_index();
        let mut cache = self.tree_cache.lock().unwrap();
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
        fn refresh(nodes: &mut [TreeNode], state: &zipzi_core::document::EditorState) {
            for node in nodes {
                if node.visible.is_some() {
                    node.visible = Some(!state.get(&node.id).hidden_in_editor);
                }
                refresh(&mut node.children, state);
            }
        }
        refresh(&mut nodes, model.editor_state());
        nodes
    }

    fn build_structure_tree(
        &self,
        hierarchy: HierarchyKind,
        index: &crate::ObjectIndex,
    ) -> Vec<TreeNode> {
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("editor.build_structure_tree");
        use crate::{ObjectKind as K, RelationKind as R};
        let mut nodes = Vec::new();
        let mut references = Vec::new();
        let mut parent_refs = Vec::new();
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
        // The default skin's direct attachments already have a row under the slot.
        let mut direct_keys = std::collections::HashSet::new();
        if hierarchy == HierarchyKind::Bone
            && let Some(rig) = rig
        {
            if let Some(default) = rig
                .skins
                .iter()
                .find(|s| Some(&s.id) == rig.default_skin_id.as_ref())
            {
                direct_keys.extend(default.entries.iter().map(|e| e.placeholder_id.as_str()));
            }
            for skin in rig
                .skins
                .iter()
                .filter(|s| Some(&s.id) != rig.default_skin_id.as_ref())
            {
                for entry in &skin.entries {
                    direct_keys.remove(entry.placeholder_id.as_str());
                }
            }
        }
        for x in &index.objects {
            if x.reference.kind == K::Placeholder && direct_keys.contains(x.reference.id.as_str()) {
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
            let relation = match hierarchy {
                HierarchyKind::Part => R::PartOwner,
                HierarchyKind::Deformer => R::DeformParent,
                HierarchyKind::Bone if kind == TreeNodeKind::Mesh => R::DeformParent,
                HierarchyKind::Bone => R::RigParent,
            };
            let parent = if let Some((slot, _)) = mesh_member {
                Some(crate::ObjectRef::new(K::Slot, &slot.id))
            } else if hierarchy == HierarchyKind::Bone
                && let Some(bone) = model
                    .hierarchy_order()
                    .mesh_bone_owners
                    .get(&x.reference.id)
            {
                Some(crate::ObjectRef::new(K::Bone, bone))
            } else {
                index
                    .outgoing(&x.reference)
                    .find(|edge| edge.kind == relation)
                    .map(|edge| edge.target.clone())
            };
            if hierarchy == HierarchyKind::Bone
                && kind == TreeNodeKind::Mesh
                && !parent
                    .as_ref()
                    .is_some_and(|p| matches!(p.kind, K::Slot | K::Bone))
            {
                continue;
            }
            parent_refs.push(parent);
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
            if x.reference.kind == K::Bone {
                let display = rig.and_then(|r| r.bone_display.get(&x.reference.id));
                node.bone_icon = Some(
                    display
                        .map(|d| d.icon.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(if x.properties["length"].as_f64() == Some(0.) {
                            "cross"
                        } else {
                            "bone"
                        })
                        .to_owned(),
                );
                node.bone_color = display.and_then(|d| d.color);
            }
            node.offscreen =
                kind == TreeNodeKind::Part && self.model().offscreen_for_part(&node.id).is_some();
            node.diagnostic = x.diagnostic.clone();
            node.visible = x
                .reference
                .kind
                .supports_tree_state()
                .then(|| !model.editor_state().get(&node.id).hidden_in_editor);
            if kind == TreeNodeKind::Mesh {
                node.triangles = self.model().mesh(&node.id).map(|m| m.triangles.len());
            }
            references.push(x.reference.clone());
            nodes.push(node);
        }
        let slots: HashMap<_, _> = references.iter().enumerate().map(|(i, r)| (r, i)).collect();
        let mut parents = Vec::new();
        let mut unowned = Vec::new();
        let mut broken = Vec::new();
        for (i, r) in references.iter().enumerate() {
            let target = parent_refs[i].as_ref();
            let parent = target.and_then(|r| slots.get(r)).copied();
            if let Some(target) = target.filter(|_| parent.is_none()) {
                nodes[i].diagnostic = Some(format!("Missing parent: {}", target.id));
                broken.push(i);
            } else if parent.is_none()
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
        let order = model.hierarchy_order();
        let ids: &[String] = match hierarchy {
            HierarchyKind::Part => &order.organization,
            HierarchyKind::Deformer => &order.deformation,
            HierarchyKind::Bone => &[],
        };
        let ranks: HashMap<_, _> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        fn sort(nodes: &mut [TreeNode], ranks: &HashMap<&str, usize>, hierarchy: HierarchyKind) {
            nodes.sort_by_key(|node| ranks.get(node.id.as_str()).copied().unwrap_or(usize::MAX));
            for node in nodes {
                sort(&mut node.children, ranks, hierarchy);
                if hierarchy == HierarchyKind::Bone && node.kind == TreeNodeKind::Skeletal(K::Bone)
                {
                    // Compare digit runs numerically (Pelvis2 precedes Pelvis10).
                    let name_key = |name: &str| {
                        name.to_lowercase()
                            .as_bytes()
                            .chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit())
                            .map(|run| {
                                let digits = run[0].is_ascii_digit();
                                (digits, if digits { run.len() } else { 0 }, run.to_vec())
                            })
                            .collect::<Vec<_>>()
                    };
                    node.children.sort_by_cached_key(|n| match n.kind {
                        TreeNodeKind::Skeletal(K::Slot) => (0, name_key(&n.name)),
                        TreeNodeKind::Skeletal(K::Bone) => (1, name_key(&n.name)),
                        _ => (2, Vec::new()),
                    });
                }
            }
        }
        sort(&mut tree, &ranks, hierarchy);
        tree
    }
}
