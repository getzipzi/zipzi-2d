//! Parameter and hierarchy presentation derived from the current document.
use super::*;
use crate::HierarchyKind;
use zipzi_core::{document::ReferenceEntryAllocation, state::ContentId};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ObjectKind, ObjectRef};
    use std::sync::atomic::Ordering;

    #[test]
    fn split_shape_tables_project_one_occurrence_per_call_and_follow_their_own_inputs() -> Result<()>
    {
        use crate::{
            Editor, EditorCommand, PaletteProjection, ParameterDraft, ParameterRowId,
            SamplingAction, SceneObjectType,
        };
        use zipzi_core::function::{
            CHARACTER_INSTANCE, FunctionArgument, FunctionEdit, FunctionValue,
        };
        for kind in [SceneObjectType::Bone, SceneObjectType::Warp] {
            let mut doc = Document::new_blank()?;
            let mut axis = |name: &str| {
                doc.create_parameter(ParameterDraft {
                    runtime_id: name.into(),
                    minimum: -1.,
                    maximum: 1.,
                    ..Default::default()
                })
            };
            let (x, y) = (axis("Pose")?, axis("Tint")?);
            let mut editor = Editor::from_document(doc);
            let id = editor.active_id().unwrap();
            editor.enter_setup(id)?;
            let add = editor.plan_scene_object_creation_in(
                PaletteProjection::Organization,
                kind,
                "Driver".into(),
                &[],
            )?;
            let object = editor
                .execute_scene_object_creation(id, &add)?
                .suggested_selection[0]
                .clone();
            editor.open_character_axis(id, &x)?;
            editor.execute(EditorCommand::SelectObject(object.clone()))?;
            let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
            let d = editor.document().unwrap();
            let rows = d
                .sampling_targets()
                .into_iter()
                .filter(|t| {
                    matches!(
                        t.properties[0].shape_field(),
                        Some("x" | "points" | "opacity")
                    )
                })
                .collect::<Vec<_>>();
            assert_eq!(rows.len(), 2);
            let plan =
                d.plan_sampling_rows(view(&editor).source(), &rows, SamplingAction::Three)?;
            editor.execute_parameter_sampling(id, &plan)?;
            let group = &view(&editor).rows[0];
            let alpha = group
                .members
                .iter()
                .find(|m| m.property.shape_field() == Some("opacity"))
                .unwrap();
            let apply = |e: &mut Editor, edit| -> Result<()> {
                let plan = e.document().unwrap().plan_function(edit)?;
                e.execute_function(id, &plan)?;
                Ok(())
            };
            let check = |e: &Editor, count| {
                let visuals = e
                    .document()
                    .unwrap()
                    .parameter_visuals_for_targets(std::slice::from_ref(&object));
                assert_eq!(visuals[&x].keys.len(), 3);
                for key in &visuals[&x].keys {
                    assert!(key.selected && !key.partial);
                    assert_eq!(key.samples.len(), count);
                }
            };
            check(&editor, 1);
            apply(
                &mut editor,
                FunctionEdit::IsolateColumn {
                    application: alpha.application.clone(),
                },
            )?;
            check(&editor, 2);
            let split = view(&editor)
                .rows
                .iter()
                .find(|r| r.binding != group.binding)
                .unwrap()
                .binding
                .clone();
            apply(
                &mut editor,
                FunctionEdit::ExtractShapes {
                    definition: "tint".into(),
                    name: "Tint".into(),
                    call: "tint-call".into(),
                    bindings: vec![split.clone()],
                },
            )?;
            check(&editor, 2);
            apply(
                &mut editor,
                FunctionEdit::SetArgument {
                    owner: CHARACTER_INSTANCE.into(),
                    call: "tint-call".into(),
                    argument: FunctionArgument {
                        port: x.clone(),
                        value: FunctionValue::Input { input: y.clone() },
                    },
                },
            )?;
            check(&editor, 1);
            for (axis, other, binding) in [(&x, &y, &group.binding), (&y, &x, &split)] {
                editor.open_character_axis(id, axis)?;
                editor.select_parameter_row(
                    id,
                    view(&editor).source(),
                    ParameterRowId::Grid(binding.clone()),
                    false,
                )?;
                let visuals = editor.workspace_parameter_visuals().unwrap();
                assert!(visuals[axis].directly_related);
                assert!(
                    visuals[axis]
                        .keys
                        .iter()
                        .all(|k| k.selected && k.samples.len() == 1)
                );
                assert!(!visuals[other].matches_filter());
                assert!(visuals[axis].joint_keys(&visuals[other]).is_empty());
            }
        }
        Ok(())
    }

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
        let targets = [ObjectRef::new(ObjectKind::Mesh, "selected target")];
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

fn object_node(
    model: &zipzi_core::state::DocumentState,
    object: &crate::ObjectRef,
    name: String,
    region: bool,
) -> Option<TreeNode> {
    use crate::ObjectKind as K;
    let kind = match object.kind {
        K::Part => TreeNodeKind::Part,
        K::Bone | K::Slot | K::Placeholder | K::ControlShape => TreeNodeKind::Skeletal(object.kind),
        K::Mesh => TreeNodeKind::Mesh,
        K::Deformer => TreeNodeKind::WarpDeformer,
        _ => return None,
    };
    let mut node = TreeNode::new(object.id.clone(), name, kind);
    node.region = region;
    if object.kind == K::Bone {
        node.restricting_warp = model.restricting_warp(&object.id).map(|w| {
            if w.name.is_empty() {
                w.id.clone()
            } else {
                w.name.clone()
            }
        });
    }
    node.offscreen = kind == TreeNodeKind::Part && model.offscreen_for_part(&node.id).is_some();
    Some(node)
}

fn is_region(member: &zipzi_core::skeleton::SlotMember) -> bool {
    matches!(
        member,
        zipzi_core::skeleton::SlotMember::Mesh { region: true, .. }
    )
}

impl Document {
    /// Resolve a single visible object's icon without building its hierarchy.
    pub fn tree_icon_node(&self, object: &crate::ObjectRef) -> Option<TreeNode> {
        let model = self.model();
        let region = object.kind == crate::ObjectKind::Mesh
            && model
                .slot_member(&object.id)
                .is_some_and(|(_, m)| is_region(m));
        let mut node = object_node(&model, object, String::new(), region)?;
        (node.display_color, node.display_opacity) = node.display_color_and_opacity(&model);
        if object.kind == crate::ObjectKind::Bone {
            node.bone_icon = node.bone_icon_in(&model).map(str::to_owned);
        }
        Some(node)
    }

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

mod parameters;
pub(super) use parameters::ParameterVisualCache;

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
            match x.reference.kind {
                K::Part if hierarchy != HierarchyKind::Part => continue,
                K::Slot | K::Placeholder | K::ControlShape if hierarchy != HierarchyKind::Bone => {
                    continue;
                }
                _ => {}
            }
            let mesh_member = mesh_slots.get(x.reference.id.as_str()).copied();
            let Some(mut node) = object_node(
                &model,
                &x.reference,
                x.name.clone(),
                mesh_member.is_some_and(|(_, m)| is_region(m)),
            ) else {
                continue;
            };
            node.slot_setup_active = mesh_member
                .is_some_and(|(_, member)| active.contains(member.target_id()))
                || (x.reference.kind == K::ControlShape
                    && active.contains(x.reference.id.as_str()));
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
        // Classify a shared ancestor path once, even on long alternating
        // Bone/Warp chains. A revisit on the current path denotes a cycle.
        let mut cyclic = vec![None; nodes.len()];
        let mut path = Vec::new();
        for i in 0..nodes.len() {
            let mut cursor = Some(i);
            let invalid = loop {
                let Some(j) = cursor else { break false };
                if let Some(result) = cyclic[j] {
                    break result;
                }
                cyclic[j] = Some(true);
                path.push(j);
                cursor = parents[j];
            };
            for j in path.drain(..) {
                cyclic[j] = Some(invalid);
                if invalid {
                    nodes[j].diagnostic = Some("Parent cycle".into());
                    broken.push(j);
                }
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
