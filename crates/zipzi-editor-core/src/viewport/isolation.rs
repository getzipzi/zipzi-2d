//! Transient viewport isolation. Evaluation and document visibility stay intact.
mod compositing;
use crate::{
    CanvasScene, Editor, ObjectKind, ObjectRef, SceneSnapshot, ViewportBinding,
    ViewportInteractionKind,
};
use anyhow::{Result, ensure};
use std::{collections::HashSet, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IsolationDisplay {
    #[default]
    Dim,
    Hide,
}

#[derive(Default)]
pub(crate) struct ViewportIsolation {
    document: Option<crate::DocumentId>,
    scope: Option<Arc<HashSet<ObjectRef>>>,
    cache: Option<(Arc<CanvasScene>, SceneSnapshot, Arc<CanvasScene>)>,
}
impl ViewportIsolation {
    pub fn bind_document(&mut self, document: crate::DocumentId) {
        if self.document != Some(document) {
            self.document = Some(document);
            self.scope = None;
            self.cache = None;
        }
    }
    pub fn project(
        &mut self,
        source: &SceneSnapshot,
        geometry: &Arc<CanvasScene>,
        display: IsolationDisplay,
    ) -> Option<(SceneSnapshot, Arc<CanvasScene>)> {
        let scope = self.scope.as_ref()?;
        if let Some((base, scene, canvas)) = &self.cache
            && Arc::ptr_eq(base, geometry)
            && Arc::ptr_eq(&scene.runtime_frame, &source.runtime_frame)
        {
            return Some((scene.clone(), canvas.clone()));
        }
        let scene = Self::project_artwork(source, scope, display);
        let canvas = Arc::new(geometry.isolate(scope.clone()));
        self.cache = Some((geometry.clone(), scene.clone(), canvas.clone()));
        Some((scene, canvas))
    }
    fn project_artwork(
        source: &SceneSnapshot,
        scope: &Arc<HashSet<ObjectRef>>,
        display: IsolationDisplay,
    ) -> SceneSnapshot {
        let mut scene = source.clone();
        let frame = Arc::make_mut(&mut scene.viewport_frame);
        // The full-image reference belongs to the same isolation scope as its mesh.
        let mut render_scope = scope.as_ref().clone();
        for drawable in &frame.drawables {
            if let Some(id) = drawable.id.strip_prefix("__manual_mesh_reference_") {
                if scope.contains(&ObjectRef::new(ObjectKind::Mesh, id)) {
                    render_scope.insert(ObjectRef::new(ObjectKind::Mesh, &drawable.id));
                }
            }
        }
        match display {
            IsolationDisplay::Dim => compositing::dim_context(frame, &render_scope),
            IsolationDisplay::Hide => {
                for mesh in &mut frame.drawables {
                    if !render_scope.contains(&ObjectRef::new(ObjectKind::Mesh, &mesh.id)) {
                        mesh.visible = false;
                    }
                }
            }
        }
        scene
    }
}
impl Editor {
    /// Apply a viewport-local filter after evaluation. The shared pose, export
    /// frame and other viewports must retain the complete scene.
    pub fn project_animation_viewport(
        &self,
        binding: ViewportBinding,
        source: &crate::AnimationEvaluated,
    ) -> crate::AnimationEvaluated {
        let mut output = source.clone();
        self.project_animation_scene(binding, &mut output.scene, &mut output.geometry);
        output
    }
    pub fn project_playback_viewport(
        &self,
        binding: ViewportBinding,
        source: &crate::AnimationEvaluated<crate::ViewportScene>,
    ) -> Option<crate::AnimationEvaluated<crate::ViewportScene>> {
        let mut output = source.clone();
        match &mut output.scene {
            crate::ViewportScene::Full(scene) => {
                self.project_animation_scene(binding, scene, &mut output.geometry)
            }
            crate::ViewportScene::Playback { .. } if self.viewport_isolated(binding) => {
                return None;
            }
            _ => {}
        }
        Some(output)
    }
    fn project_animation_scene(
        &self,
        binding: ViewportBinding,
        scene: &mut SceneSnapshot,
        geometry: &mut Option<Arc<crate::AnimationCanvasGeometry>>,
    ) {
        let Some(scope) = self
            .viewport_presentation(binding.viewport)
            .filter(|_| self.viewport_binding_valid(binding))
            .and_then(|p| p.isolation.scope.as_ref())
        else {
            return;
        };
        if let Some(onion) = &mut scene.onion {
            onion.isolate(scope.clone());
        }
        *scene = ViewportIsolation::project_artwork(
            scene,
            scope,
            self.viewport_isolation_display(binding),
        );
        if let Some(geometry) = geometry.as_mut()
            && let Some(meshes) = &geometry.meshes
        {
            let projected = Arc::new(meshes.isolate(scope.clone()));
            Arc::make_mut(geometry).meshes = Some(projected);
        }
    }
    pub(crate) fn onion_scope(&self, binding: ViewportBinding) -> Option<Arc<HashSet<ObjectRef>>> {
        self.viewport_presentation(binding.viewport)?
            .isolation
            .scope
            .clone()
    }

    pub(crate) fn viewport_contains(&self, binding: ViewportBinding, object: &ObjectRef) -> bool {
        self.viewport_presentation(binding.viewport)
            .and_then(|p| p.isolation.scope.as_ref())
            .is_none_or(|s| s.contains(object))
    }

    pub fn viewport_isolated(&self, binding: ViewportBinding) -> bool {
        self.viewport_binding_valid(binding)
            && self
                .viewport_presentation(binding.viewport)
                .is_some_and(|state| state.isolation.scope.is_some())
    }
    pub fn viewport_isolation_display(&self, binding: ViewportBinding) -> IsolationDisplay {
        self.viewport_state(binding.document, binding.viewport)
            .map_or(IsolationDisplay::Dim, |state| state.isolation_display)
    }
    pub fn can_toggle_viewport_isolation(&self, binding: ViewportBinding) -> bool {
        self.viewport_binding_valid(binding)
            && !self.gesture_active()
            && self
                .viewport_interaction
                .is_none_or(|token| token.kind == ViewportInteractionKind::Navigation)
            && (self.viewport_isolated(binding)
                || self.workspace_selection().iter().any(|object| {
                    matches!(
                        object.kind,
                        ObjectKind::Mesh
                            | ObjectKind::Part
                            | ObjectKind::Deformer
                            | ObjectKind::Bone
                            | ObjectKind::Offscreen
                            | ObjectKind::Glue
                    )
                }))
    }
    pub fn toggle_viewport_isolation(&mut self, binding: ViewportBinding) -> Result<()> {
        ensure!(
            self.can_toggle_viewport_isolation(binding),
            "Viewport isolation is unavailable"
        );
        let scope = if self.viewport_isolated(binding) {
            None
        } else {
            let selection = self.workspace_selection().to_vec();
            let session = self.active_session_mut().unwrap();
            let (_, geometry) = session.scene()?;
            let mut roots = selection;
            // Offscreens own a Part's composite; glue owns both endpoint meshes.
            for object in roots.clone() {
                if object.kind == ObjectKind::Offscreen {
                    if let Some(info) = geometry.index.get(&object) {
                        roots.push(ObjectRef::new(ObjectKind::Part, &info.part_id));
                    }
                }
                if object.kind == ObjectKind::Glue {
                    if let Some(glue) = geometry.topology.glues.iter().find(|g| g.object == object)
                    {
                        roots.push(ObjectRef::new(ObjectKind::Mesh, &glue.mesh_a));
                        roots.push(ObjectRef::new(ObjectKind::Mesh, &glue.mesh_b));
                    }
                }
            }
            let mut scope: HashSet<_> = geometry
                .index
                .objects
                .iter()
                .filter(|info| {
                    if roots.contains(&info.reference) {
                        return true;
                    }
                    if geometry.ancestors(&info.reference).iter().any(|parent| {
                        matches!(parent.kind, ObjectKind::Deformer | ObjectKind::Bone)
                            && roots.contains(parent)
                    }) {
                        return true;
                    }
                    // Part membership follows ownership only, never a deformation link
                    // from a mesh in another Part.
                    let mut part = info.part_id.as_str();
                    let mut seen = HashSet::new();
                    while !part.is_empty() && seen.insert(part) {
                        let reference = ObjectRef::new(ObjectKind::Part, part);
                        if roots.contains(&reference) {
                            return true;
                        }
                        part = geometry
                            .index
                            .get(&reference)
                            .map_or("", |parent| &parent.part_id);
                    }
                    false
                })
                .map(|info| info.reference.clone())
                .collect();
            if roots.iter().any(|root| root.kind == ObjectKind::Bone) {
                include_bone_artwork(session.document(), &mut scope);
            }
            ensure!(!scope.is_empty(), "Select canvas objects to isolate");
            Some(Arc::new(scope))
        };
        let session = self.active_session_mut().unwrap();
        let tools = match binding.kind {
            crate::ViewportKind::Modeling => &mut session.modeling.tools,
            crate::ViewportKind::Animation => {
                session.animation.playback.selection.vertices.clear();
                &mut session.animation.tools
            }
        };
        if !tools.manual_active() {
            tools.clear_selection();
        }
        let presentation = self.viewport_presentation_mut(binding.viewport).unwrap();
        presentation.isolation.scope = scope;
        presentation.isolation.cache = None;
        presentation.invalidate();
        Ok(())
    }
    pub fn set_viewport_isolation_display(
        &mut self,
        binding: ViewportBinding,
        display: IsolationDisplay,
    ) -> Result<()> {
        ensure!(
            self.viewport_binding_valid(binding)
                && !self.gesture_active()
                && self
                    .viewport_interaction
                    .is_none_or(|token| { token.kind == ViewportInteractionKind::Navigation }),
            "Viewport isolation is unavailable"
        );
        let state = self
            .active_session_mut()
            .unwrap()
            .views
            .entry(binding.viewport)
            .or_default();
        if state.isolation_display != display {
            state.isolation_display = display;
            let presentation = self.viewport_presentation_mut(binding.viewport).unwrap();
            presentation.isolation.cache = None;
            if presentation.isolation.scope.is_some() {
                presentation.invalidate();
            }
        }
        Ok(())
    }
}

fn include_bone_artwork(document: &crate::Document, scope: &mut HashSet<ObjectRef>) {
    let model = document.model();
    let index = document.object_index();
    let bones: HashSet<_> = scope
        .iter()
        .filter(|object| object.kind == ObjectKind::Bone)
        .map(|bone| bone.id.clone())
        .collect();

    for (mesh, bone) in &model.hierarchy_order().mesh_bone_owners {
        if bones.contains(bone) {
            scope.insert(ObjectRef::new(ObjectKind::Mesh, mesh));
        }
    }
    // A weighted Warp carries all of its descendants, even across Part boundaries.
    // Traverse deformation links only, without including unrelated Part members.
    let mut pending = Vec::new();
    for bone in &bones {
        pending.extend(index.skinning_targets(&ObjectRef::new(ObjectKind::Bone, bone)));
    }
    let mut visited = HashSet::new();
    while let Some(target) = pending.pop() {
        scope.insert(target.clone());
        if target.kind == ObjectKind::Deformer && visited.insert(target) {
            pending.extend(
                index
                    .incoming(target)
                    .filter(|edge| edge.kind == crate::RelationKind::DeformParent)
                    .map(|edge| &edge.source),
            );
        }
    }
    // A slot can display artwork weighted to bones outside the slot's branch.
    for slot in model
        .slot_order()
        .iter()
        .filter_map(|id| model.slot(id))
        .filter(|slot| bones.contains(&slot.bone_id))
    {
        scope.extend(
            slot.members
                .iter()
                .filter_map(|m| m.mesh_id())
                .map(|mesh| ObjectRef::new(ObjectKind::Mesh, mesh)),
        );
    }
}
