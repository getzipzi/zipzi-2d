//! Shared editor visibility and protection policy for trees, canvas, and tools.
use super::{Document, DocumentView};
use crate::{ObjectKind as K, ObjectRef};
use anyhow::{Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};
use zipzi_core::{
    document::{EditorState, ObjectEditorState},
    state::{ContentId, DocumentState},
};

/// One resolved editor state for every scene object. Only `explicit` is persisted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObjectState {
    pub explicit: ObjectEditorState,
    pub locked_by: Vec<ObjectRef>,
    pub hidden_by: Vec<ObjectRef>,
}
impl ObjectState {
    pub fn locked(&self) -> bool {
        self.explicit.locked || !self.locked_by.is_empty()
    }
    pub fn visible(&self) -> bool {
        !self.explicit.hidden_in_editor && self.hidden_by.is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub struct ObjectStateIndex {
    states: crate::objects::SnapshotTable<ObjectState>,
    layout: Arc<ObjectStateLayout>,
}

/// The membership and edges are shared across editor-state edits.
#[derive(Debug, Default)]
struct ObjectStateLayout {
    objects: Vec<ObjectRef>,
    by_id: HashMap<String, usize>,
    part_owners: Vec<Option<usize>>,
    part_children: Vec<Vec<usize>>,
    part_ancestors: Vec<Vec<usize>>,
    hierarchy_children: Vec<Vec<usize>>,
}

impl ObjectStateLayout {
    fn build(model: &zipzi_core::state::DocumentState) -> Self {
        let mut layout = Self::default();
        let mut add = |kind, id: &str| {
            layout.by_id.insert(id.to_owned(), layout.objects.len());
            layout.objects.push(ObjectRef::new(kind, id));
        };
        if let Some(rig) = model.rig() {
            for bone in &rig.bones {
                add(K::Bone, &bone.id);
            }
            for slot in &rig.slots {
                add(K::Slot, &slot.id);
                for placeholder in &slot.placeholders {
                    add(K::Placeholder, &placeholder.id);
                }
            }
            for member in rig.members().filter(|m| m.control().is_some()) {
                add(K::ControlShape, member.target_id());
            }
        }
        for id in model.part_order() {
            add(K::Part, id);
        }
        for id in model.transform_order() {
            add(K::Deformer, id);
        }
        for id in model.mesh_order() {
            add(K::Mesh, id);
        }
        for id in model.offscreen_order() {
            add(K::Offscreen, id);
        }
        for id in model.glue_order() {
            add(K::Glue, id);
        }

        let count = layout.objects.len();
        layout.part_owners = vec![None; count];
        layout.part_children = vec![Vec::new(); count];
        layout.hierarchy_children = vec![Vec::new(); count];
        model.visit_scene_lock_parents(
            layout.objects.iter().map(|object| object.id.as_str()),
            |id, parents| {
                let child = layout.by_id[id];
                if let Some(&part) = parents.part().and_then(|id| layout.by_id.get(id)) {
                    layout.part_owners[child] = Some(part);
                    layout.part_children[part].push(child);
                }
                for parent in parents.hierarchy() {
                    if let Some(&parent) = layout.by_id.get(parent) {
                        layout.hierarchy_children[parent].push(child);
                    }
                }
            },
        );
        let mut visited = vec![usize::MAX; count];
        layout.part_ancestors = (0..count)
            .map(|slot| {
                let mut parts = Vec::new();
                let mut parent = layout.part_owners[slot];
                visited[slot] = slot;
                while let Some(part) = parent.filter(|part| visited[*part] != slot) {
                    visited[part] = slot;
                    parts.push(part);
                    parent = layout.part_owners[part];
                }
                parts
            })
            .collect();

        layout
    }

    fn slot(&self, object: &ObjectRef) -> Option<usize> {
        self.kind_slot(object.kind, &object.id)
    }

    fn kind_slot(&self, kind: K, id: &str) -> Option<usize> {
        self.by_id
            .get(id)
            .copied()
            .filter(|&slot| self.objects[slot].kind == kind)
    }

    fn visit_descendants(
        edges: &[Vec<usize>],
        root: usize,
        mut visit: impl FnMut(usize) -> std::ops::ControlFlow<()>,
    ) {
        if edges[root].is_empty() {
            return;
        }
        let mut remaining = vec![root];
        let mut seen = HashSet::from([root]);
        while let Some(parent) = remaining.pop() {
            for &child in &edges[parent] {
                // A drawable can be below a bone through both its Slot and its space parent.
                if seen.insert(child) {
                    if visit(child).is_break() {
                        return;
                    }
                    remaining.push(child);
                }
            }
        }
    }

    fn restriction_order(&self, target: usize, source: usize) -> (u8, usize, usize, &str) {
        let object = &self.objects[source];
        match object.kind {
            K::Part | K::Offscreen => {
                let composite = object.kind == K::Offscreen;
                let part = if composite {
                    self.part_owners[source].unwrap()
                } else {
                    source
                };
                let distance = self.part_ancestors[target]
                    .iter()
                    .position(|&id| id == part)
                    .unwrap();
                // Offscreens are registered in document order.
                (u8::from(composite), distance, source, "")
            }
            _ => (2, 0, 0, &object.id),
        }
    }

    fn set_restriction(
        &self,
        sources: &mut Vec<ObjectRef>,
        target: usize,
        source: usize,
        restricted: bool,
    ) {
        let rank = self.restriction_order(target, source);
        match sources.binary_search_by_key(&rank, |object| {
            self.restriction_order(target, self.by_id[&object.id])
        }) {
            Ok(index) if !restricted => {
                sources.remove(index);
            }
            Err(index) if restricted => sources.insert(index, self.objects[source].clone()),
            _ => {}
        }
    }
}

impl ObjectStateIndex {
    pub(crate) fn hides_artwork(&self) -> bool {
        self.layout.objects.iter().any(|object| {
            matches!(object.kind, K::Mesh | K::Offscreen) && !self.state(object).visible()
        })
    }
    pub fn state(&self, object: &ObjectRef) -> &ObjectState {
        static EMPTY: ObjectState = ObjectState {
            explicit: ObjectEditorState {
                locked: false,
                hidden_in_editor: false,
                display_color: None,
            },
            locked_by: Vec::new(),
            hidden_by: Vec::new(),
        };
        self.layout
            .slot(object)
            .map_or(&EMPTY, |slot| &self.states[slot])
    }

    pub fn is_locked(&self, object: &ObjectRef) -> bool {
        self.state(object).locked()
    }

    pub(crate) fn is_kind_locked(&self, kind: K, id: &str) -> bool {
        self.layout
            .kind_slot(kind, id)
            .is_some_and(|slot| self.states[slot].locked())
    }

    pub fn contains(&self, object: &ObjectRef) -> bool {
        self.layout.slot(object).is_some()
    }

    pub(crate) fn build(model: &zipzi_core::state::DocumentState) -> Self {
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("editor.object_state_index_build");
        let layout = Arc::new(ObjectStateLayout::build(model));
        let mut states = crate::objects::SnapshotTable::default();
        for _ in &layout.objects {
            states.push(ObjectState::default());
        }
        let mut index = Self { states, layout };
        for (id, &flags) in &model.editor_state().objects {
            index.update(id, flags);
        }
        index
    }

    fn update(&mut self, id: &str, explicit: ObjectEditorState) {
        let Some(&source) = self.layout.by_id.get(id) else {
            return;
        };
        let before = self.states[source].explicit;
        if before == explicit {
            return;
        }
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("editor.object_state_index_update");
        #[cfg(feature = "bench-instrumentation")]
        zipzi_core::benchmark::count("editor.object_state_rows_updated", 1);
        self.states[source].explicit = explicit;
        let mut lock = (before.locked != explicit.locked).then_some(explicit.locked);
        let hidden = (before.hidden_in_editor != explicit.hidden_in_editor)
            .then_some(explicit.hidden_in_editor);
        let layout = &self.layout;
        let kind = layout.objects[source].kind;
        let (edges, root) = match kind {
            K::Part => (&layout.part_children, source),
            K::Offscreen => {
                lock = None;
                let Some(owner) = layout.part_owners[source] else {
                    return;
                };
                (&layout.part_children, owner)
            }
            _ => (&layout.hierarchy_children, source),
        };
        if lock.is_none() && hidden.is_none() {
            return;
        }
        ObjectStateLayout::visit_descendants(edges, root, |target| {
            if kind == K::Offscreen
                && (target == source
                    || !matches!(layout.objects[target].kind, K::Mesh | K::Offscreen))
            {
                return std::ops::ControlFlow::Continue(());
            }
            #[cfg(feature = "bench-instrumentation")]
            zipzi_core::benchmark::count("editor.object_state_rows_updated", 1);
            let state = &mut self.states[target];
            if let Some(locked) = lock {
                layout.set_restriction(&mut state.locked_by, target, source, locked);
            }
            if let Some(hidden) = hidden {
                layout.set_restriction(&mut state.hidden_by, target, source, hidden);
            }
            std::ops::ControlFlow::Continue(())
        });
    }
}

pub(super) struct CachedObjectStates {
    capture: u64,
    layout: ContentId,
    editor: Arc<EditorState>,
    index: Arc<ObjectStateIndex>,
}

fn refresh_explicit_states(
    index: &mut Arc<ObjectStateIndex>,
    before: &EditorState,
    after: &EditorState,
) {
    for (id, &flags) in &after.objects {
        if before.objects.get(id) != Some(&flags) {
            Arc::make_mut(index).update(id, flags);
        }
    }
    for id in before.objects.keys() {
        if !after.objects.contains_key(id) {
            Arc::make_mut(index).update(id, ObjectEditorState::default());
        }
    }
}

pub(super) fn read_object_states(
    model: &DocumentState,
    capture: u64,
    cache: &Mutex<Option<CachedObjectStates>>,
) -> Arc<ObjectStateIndex> {
    let layout = model.scene_lock_layout_id();
    let editor = model.editor_state_handle();
    let mut cache = cache.lock().unwrap();
    if let Some(cached) = cache.as_mut() {
        if cached.layout == layout && Arc::ptr_eq(&cached.editor, &editor) {
            cached.capture = cached.capture.max(capture);
            return cached.index.clone();
        }
        if cached.layout == layout {
            if capture < cached.capture {
                let mut index = cached.index.clone();
                refresh_explicit_states(&mut index, &cached.editor, &editor);
                return index;
            }
            refresh_explicit_states(&mut cached.index, &cached.editor, &editor);
            cached.capture = capture;
            cached.editor = editor;
            return cached.index.clone();
        }
        if capture < cached.capture {
            return Arc::new(ObjectStateIndex::build(model));
        }
    }
    let index = Arc::new(ObjectStateIndex::build(model));
    *cache = Some(CachedObjectStates {
        capture,
        layout,
        editor,
        index: index.clone(),
    });
    index
}

impl Document {
    pub fn object_state_index(&self) -> Arc<ObjectStateIndex> {
        self.view().object_state_index()
    }
    pub fn object_state(&self, object: &ObjectRef) -> ObjectState {
        self.object_state_index().state(object).clone()
    }
    /// Explicit lock IDs in stable order. Inherited locks also depend on the hierarchy.
    pub fn locked_object_ids(&self) -> Vec<String> {
        self.model()
            .editor_state()
            .objects
            .iter()
            .filter(|(_, state)| state.locked)
            .map(|(id, _)| id.clone())
            .collect()
    }
    pub fn ensure_editable(&self, objects: &[ObjectRef]) -> Result<()> {
        ensure!(
            self.tabs.mode != crate::timeline::TargetMode::SetupPreview,
            "Parameter preview is read-only. Click Setup or press Esc to edit."
        );
        let view = self.view();
        view.ensure_objects_editable(&view.object_state_index(), objects)
    }
    pub(crate) fn ensure_tree_editable(&self, object: &ObjectRef, deformer: bool) -> Result<()> {
        let view = self.view();
        let locks = view.object_state_index();
        view.ensure_objects_editable(&locks, std::slice::from_ref(object))?;
        // Reordering a deformer does not edit the objects it deforms.
        if deformer {
            return Ok(());
        }
        if let Some(part) = locks.layout.slot(object) {
            use std::ops::ControlFlow;
            let mut locked = None;
            ObjectStateLayout::visit_descendants(&locks.layout.part_children, part, |slot| {
                if locks.states[slot].locked() {
                    locked = Some(&locks.layout.objects[slot]);
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            });
            if let Some(locked) = locked {
                anyhow::bail!("Object is locked: {}", view.object_index().name(locked));
            }
        }
        Ok(())
    }
    pub fn set_object_visible(&mut self, object: &ObjectRef, visible: bool) -> Result<()> {
        self.set_objects_visible(std::slice::from_ref(object), visible)
    }
    pub fn set_objects_visible(&mut self, objects: &[ObjectRef], visible: bool) -> Result<()> {
        self.edit_object_state(objects, StateEdit::Hidden(!visible))
    }
    pub fn set_objects_locked(&mut self, objects: &[ObjectRef], locked: bool) -> Result<()> {
        self.edit_object_state(objects, StateEdit::Locked(locked))
    }
    fn edit_object_state(&mut self, objects: &[ObjectRef], change: StateEdit) -> Result<()> {
        ensure!(!objects.is_empty(), "Select an object first");
        let index = self.object_state_index();
        for object in objects {
            ensure!(
                index.contains(object),
                "Object does not support editor state: {}",
                object.id
            );
        }
        drop(index);
        match change {
            StateEdit::Locked(_) => self.cancel_edit(),
            StateEdit::Hidden(_) => self.finish_edit()?,
        }
        let view = self.view();
        let zipzi_sdk::QuerySource::Published(version) = view.source() else {
            unreachable!("editor state edit settles the active candidate");
        };
        let mut state = view.model().editor_state().clone();
        for object in objects {
            let flags = state.objects.entry(object.id.clone()).or_default();
            match change {
                StateEdit::Locked(value) => flags.locked = value,
                StateEdit::Hidden(value) => flags.hidden_in_editor = value,
            }
        }
        let label = match change {
            StateEdit::Locked(true) => "Lock objects",
            StateEdit::Locked(false) => "Unlock objects",
            StateEdit::Hidden(true) => "Hide in editor",
            StateEdit::Hidden(false) => "Show in editor",
        };
        let (_, receipt) = self.session.edit(label, Some(version), |edit| {
            edit.replace_editor_state(state)
        })?;
        self.consume_authoring_receipt(&receipt, Some(view.model()));
        Ok(())
    }

    pub(crate) fn invalidate_editor_state_projection(&mut self) {
        let animation_revision = self.animation_input_revision;
        self.invalidate_projection(false);
        self.animation_input_revision = animation_revision;
    }
    pub fn select_canvas_objects(&mut self, objects: Vec<ObjectRef>) -> Result<()> {
        self.ensure_editable(&objects)?;
        self.select_objects(objects)
    }
    pub(crate) fn evaluation_revision(&self) -> u64 {
        self.animation_input_revision
    }
}

impl DocumentView {
    fn ensure_objects_editable(
        &self,
        locks: &ObjectStateIndex,
        objects: &[ObjectRef],
    ) -> Result<()> {
        let index = objects
            .iter()
            .any(|object| object.kind.is_binding())
            .then(|| self.object_index());
        for object in objects {
            let target = index
                .as_ref()
                .and_then(|index| index.binding(object))
                .map_or(object, |binding| &binding.target);
            ensure!(
                !locks.is_locked(target),
                "Object is locked: {}",
                self.object_index().name(target)
            );
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum StateEdit {
    Hidden(bool),
    Locked(bool),
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn object_state_cache_reuses_scene_layout_across_editor_and_model_edits() -> Result<()> {
        let mut doc = Document::new_blank()?;
        let part = ObjectRef::new(K::Part, uuid::Uuid::new_v4().to_string());
        doc.session.edit("Part fixture", None, |edit| {
            crate::test_sdk::insert_fixture_part(
                edit,
                zipzi_core::Part {
                    id: part.id.clone(),
                    ..Default::default()
                },
            )
        })?;
        let baseline = doc.object_state_index();
        assert!(baseline.contains(&part));

        let document = ObjectRef::new(K::Document, doc.model().id());
        doc.set_object_property(&document, "export_settings.padding_pixels", json!(200.))?;
        assert!(Arc::ptr_eq(&baseline, &doc.object_state_index()));

        let path = crate::property::display_color::PATH;
        let patch = doc.object_property_patch(&part, path, &json!([18, 99, 240]))?;
        let serial = doc.begin_property_edit(&part, &patch)?;
        doc.update_property_edit(&part, serial, &patch)?;
        let candidate = doc.view();
        let colored = candidate.object_state_index();
        assert!(Arc::ptr_eq(&baseline.layout, &colored.layout));
        assert_eq!(
            colored.state(&part).explicit.display_color,
            Some([18, 99, 240])
        );
        assert_eq!(baseline.state(&part).explicit.display_color, None);
        doc.finish_edit()?;
        assert!(Arc::ptr_eq(&colored, &doc.object_state_index()));
        doc.undo()?;
        let restored = doc.object_state_index();
        assert!(Arc::ptr_eq(&baseline.layout, &restored.layout));
        assert_eq!(restored.state(&part).explicit.display_color, None);
        let old_view = candidate.object_state_index();
        assert!(Arc::ptr_eq(&baseline.layout, &old_view.layout));
        assert_eq!(
            old_view.state(&part).explicit.display_color,
            Some([18, 99, 240])
        );
        doc.redo()?;
        assert!(Arc::ptr_eq(
            &baseline.layout,
            &doc.object_state_index().layout
        ));

        let another = ObjectRef::new(K::Part, uuid::Uuid::new_v4().to_string());
        doc.session.edit("Add part fixture", None, |edit| {
            crate::test_sdk::insert_fixture_part(
                edit,
                zipzi_core::Part {
                    id: another.id.clone(),
                    ..Default::default()
                },
            )
        })?;
        let expanded = doc.object_state_index();
        assert!(expanded.contains(&another));
        assert!(!Arc::ptr_eq(&baseline.layout, &expanded.layout));
        Ok(())
    }
}
