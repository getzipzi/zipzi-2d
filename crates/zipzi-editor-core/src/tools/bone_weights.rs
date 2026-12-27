//! Weight edits retain authored bind points and pick vertices in the displayed pose.
use super::{
    gesture::{Gesture, Press},
    region::SelectionRegion,
    *,
};
use anyhow::{Result, anyhow, ensure};
use std::collections::{HashMap, HashSet};
use zipzi_core::skeleton::{
    BoneWorld, MeshSkinning,
    weights::{assign_weight, bind_unbound_bone, bone_weight},
};
use zipzi_sdk::skin_weights::{mixed_weight_rgba, weight_bone_color};

impl crate::EditorCommand {
    /// Commands shared with a paused motion. Structural changes such as
    /// removing skinning go through the regular Setup-only authoring gate.
    pub(crate) fn supports_setup_weights(&self) -> bool {
        matches!(
            self,
            Self::SetBoneBrushSettings(_)
                | Self::SetWeightBone(_)
                | Self::SetBoneWeightMode(_)
                | Self::CancelBoneBinding
                | Self::ToggleWeightBinding
                | Self::StartWeightIslandBinding
                | Self::UpdateWeightBindings
                | Self::AutoBoneWeights
                | Self::PruneBoneWeights { .. }
        )
    }
}

impl crate::DocumentSession {
    pub(crate) fn execute_weight_command(
        &mut self,
        command: crate::EditorCommand,
        animation: bool,
    ) -> Result<()> {
        use crate::{EditorCommand::*, document::WeightBindingEdit};
        let tools = if animation {
            &mut self.animation.tools
        } else {
            &mut self.modeling.tools
        };
        match command {
            SetBoneBrushSettings(settings) => {
                tools.brush_tools.presets.bone = settings.validate()?;
                return Ok(());
            }
            SetWeightBone(id) => {
                ensure!(
                    tools.pick_weight_bone(&self.document, &id, false),
                    "Choose a bone bound to this mesh"
                );
                return Ok(());
            }
            SetBoneWeightMode(mode) => {
                tools.bone_weights.mode = mode;
                return Ok(());
            }
            _ => {}
        }
        ensure!(
            tools.active == ToolId::BoneWeights,
            "Select the weight tool"
        );
        if let SetSkinBindingPreview(enabled) = command {
            let pick = tools
                .bone_weights
                .binding
                .as_ref()
                .ok_or_else(|| anyhow!("Choose bones first"))?;
            ensure!(
                !animation
                    && !pick.follow
                    && pick.bound.is_empty()
                    && pick.island_seeds.is_none()
                    && !pick.chosen.is_empty()
                    && pick.current(&self.document, tools.weight_mesh(&self.document)),
                "Choose bones for an initial skin binding"
            );
            let preview = if enabled {
                let id = pick.mesh.clone();
                let bones = pick.chosen.clone();
                let base = self.scene()?.1;
                let (model, scene) = self.document.binding_preview(&base, &id, bones)?;
                Some(BindingPreview {
                    preview_revision: self.document.preview_revision(),
                    model,
                    scene,
                })
            } else {
                None
            };
            self.modeling
                .tools
                .bone_weights
                .binding
                .as_mut()
                .unwrap()
                .preview = preview;
            return Ok(());
        }
        let edit = match command {
            CancelBoneBinding => {
                if let Some(pick) = tools.bone_weights.binding.take()
                    && pick.follow
                {
                    tools.set_tool(ToolId::Select, &mut self.document);
                }
                return Ok(());
            }
            StartBoneFollow => {
                ensure!(
                    !animation && tools.bone_weights.binding.is_none(),
                    "Finish choosing bones first"
                );
                return tools.start_binding(&self.document, BindingMode::Follow);
            }
            ToggleWeightBinding | StartWeightIslandBinding => {
                let Some(pick) = &tools.bone_weights.binding else {
                    return tools.start_binding(
                        &self.document,
                        if matches!(command, StartWeightIslandBinding) {
                            BindingMode::Islands
                        } else {
                            BindingMode::Skin
                        },
                    );
                };
                ensure!(!pick.follow, "Review the bone parent before moving");
                if pick.chosen.is_empty() {
                    tools.bone_weights.binding = None;
                    return Ok(());
                }
                ensure!(
                    pick.current(&self.document, tools.weight_mesh(&self.document)),
                    "Mesh binding changed"
                );
                let bones = pick.chosen.clone();
                match &pick.island_seeds {
                    Some(seeds) => WeightBindingEdit::Islands(seeds.clone(), bones),
                    None => WeightBindingEdit::Bind(bones),
                }
            }
            _ => {
                ensure!(
                    tools.bone_weights.binding.is_none(),
                    "Finish choosing bones first"
                );
                match command {
                    UnbindSkinning => WeightBindingEdit::UnbindSkinning,
                    UpdateWeightBindings => WeightBindingEdit::Update,
                    PruneBoneWeights {
                        max_influences,
                        threshold,
                    } => WeightBindingEdit::Prune(max_influences, threshold),
                    AutoBoneWeights => WeightBindingEdit::Auto,
                    _ => unreachable!("weight tool command"),
                }
            }
        };
        let object = tools
            .weight_mesh(&self.document)
            .ok_or_else(|| anyhow!("Select one mesh"))?
            .clone();
        // Binding commands always use the setup scene, including from a posed Animation frame.
        let scene = self.scene()?.1;
        let tools = if animation {
            &mut self.animation.tools
        } else {
            &mut self.modeling.tools
        };
        let last = tools
            .bone_weights
            .binding
            .as_ref()
            .and_then(|pick| pick.chosen.last().cloned());
        self.document
            .edit_weight_bindings(&scene, &object, edit, &tools.components)?;
        if last.is_some() {
            tools.bone_weights.active_bone = last;
            tools.bone_weights.pending_mesh = None;
        }
        tools.bone_weights.binding = None;
        Ok(())
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoneWeightMode {
    #[default]
    Direct,
    Add,
    Remove,
    Replace,
}

impl BoneWeightMode {
    fn with_alt(self, held: bool) -> Self {
        match (self, held) {
            (Self::Add, true) => Self::Remove,
            (Self::Remove, true) => Self::Add,
            _ => self,
        }
    }
}

pub struct BoneWeightControls {
    pub bones: Vec<(String, String)>,
    pub colors: HashMap<String, u32>,
    pub active: String,
    pub mode: BoneWeightMode,
    pub selected: usize,
    pub uniform: Option<f32>,
    selected_ids: HashSet<zipzi_core::VertexId>,
}

impl BoneWeightControls {
    pub fn selected_ids(&self) -> &HashSet<zipzi_core::VertexId> {
        &self.selected_ids
    }
}

enum BindingMode {
    Follow,
    Skin,
    Islands,
}

pub(crate) struct BindingPreview {
    preview_revision: u64,
    pub scene: Arc<CanvasScene>,
    pub model: zipzi_core::state::DocumentState,
}

impl BoneWeightTool {
    pub(crate) fn preview(&self) -> Option<&BindingPreview> {
        self.binding.as_ref()?.preview.as_ref()
    }
}

pub(crate) struct BindSelection {
    pub preview: Option<BindingPreview>,
    pub follow: bool,
    pub mesh: String,
    pub chosen: Vec<String>,
    pub available: HashSet<String>,
    pub bound: HashSet<String>,
    pub island_seeds: Option<Vec<zipzi_core::VertexId>>,
    version: zipzi_sdk::Version,
}

impl BindSelection {
    fn can_pick(&self, id: &str) -> bool {
        self.available.contains(id) && !self.bound.contains(id)
    }

    fn bone_hits<'a>(
        &self,
        states: &crate::ObjectStateIndex,
        frame: &'a CanvasFrame,
        point: ViewportPoint,
    ) -> impl Iterator<Item = &'a ObjectRef> {
        frame
            .geometry
            .skeleton
            .hits(
                point,
                frame.transform,
                states,
                move |bone| self.can_pick(&bone.id) && frame.geometry.in_isolation_scope(bone),
                false,
            )
            .map(|(bone, ..)| &bone.object)
    }

    pub(super) fn hit_bone<'a>(
        &self,
        document: &Document,
        frame: &'a CanvasFrame,
        point: ViewportPoint,
    ) -> Option<&'a ObjectRef> {
        self.bone_hits(&document.object_state_index(), frame, point)
            .next()
    }

    pub(crate) fn candidates(
        &self,
        document: &Document,
        frame: &CanvasFrame,
        point: ViewportPoint,
    ) -> Vec<crate::PickCandidate> {
        self.bone_hits(&document.object_state_index(), frame, point)
            .map(|object| crate::PickCandidate {
                label: format!("{} · {:?}", frame.geometry.index.name(object), object.kind),
                object: object.clone(),
            })
            .collect()
    }

    pub(super) fn current(&self, document: &Document, target: Option<&ObjectRef>) -> bool {
        self.version == document.session.version()
            && self
                .preview
                .as_ref()
                .is_none_or(|t| t.preview_revision == document.preview_revision())
            && target.is_some_and(|m| m.id == self.mesh)
    }
}

// Canvas lattice slots are zero-based. Only skin records use one-based IDs.
impl ComponentRef {
    pub(crate) fn weight_vertex(&self) -> Option<u32> {
        if self.object.kind == ObjectKind::Deformer {
            return crate::warp_bezier::component(self.id)
                .is_none()
                .then(|| self.id + 1);
        }
        Some(self.id)
    }

    fn from_weight_vertex(object: &ObjectRef, vertex: u32) -> Self {
        Self {
            object: object.clone(),
            id: if object.kind == ObjectKind::Deformer {
                vertex - 1
            } else {
                vertex
            },
        }
    }
}

fn weight_points(frame: &CanvasFrame, id: &str) -> Option<HashMap<u32, ViewportPoint>> {
    if let Some(mesh) = frame.geometry.mesh(id) {
        return Some(
            mesh.vertices
                .iter()
                .map(|&(i, p)| (i, frame.transform.to_viewport(p)))
                .collect(),
        );
    }
    let grid = frame
        .geometry
        .control(id)
        .filter(|c| c.visible && c.enabled)?;
    Some(
        grid.points
            .iter()
            .enumerate()
            .map(|(i, &p)| (i as u32 + 1, frame.transform.to_viewport(p)))
            .collect(),
    )
}

fn weight_triangles(
    frame: &CanvasFrame,
    model: &zipzi_core::state::DocumentState,
    id: &str,
    values: &HashMap<u32, (ViewportPoint, u32)>,
) -> Vec<[(ViewportPoint, u32); 3]> {
    let triangles;
    let faces = if let Some(mesh) = frame.geometry.mesh(id) {
        mesh.triangles.as_ref()
    } else if let Some(warp) = model.transform(id).map(|t| &t.warp) {
        triangles = warp.lattice_triangles();
        &triangles[..]
    } else {
        return Vec::new();
    };
    faces
        .iter()
        .filter_map(|ids| {
            let [a, b, c] = ids.map(|i| values.get(&i));
            Some([*a?, *b?, *c?])
        })
        .collect()
}

impl CanvasFrame {
    /// Use the same displayed vertices and faces as the weight tool without changing selection.
    pub fn preview_bone_influence(
        &self,
        document: &Document,
        bone: &str,
        target: &str,
        overlay: &mut OverlaySnapshot,
    ) {
        let model = document.model();
        if model.mesh(target).is_some() && !self.geometry.mesh_visible(target) {
            return;
        }
        let Some(skin) = model.geometry_skinning(target) else {
            return;
        };
        let Some(points) = weight_points(self, target) else {
            return;
        };
        let mut values = HashMap::with_capacity(points.len());
        for vertex in &skin.vertices {
            let Some(&p) = points.get(&vertex.vertex_id) else {
                continue;
            };
            let w = bone_weight(vertex, bone).clamp(0., 1.);
            // Keep the underlying artwork visible where the selected bone has little weight.
            let color = mixed_weight_rgba(&[(0x3573e5, 1. - w), (0xff922b, w)]);
            let rgba = (color & 0xffffff00) | (88. + 136. * w) as u32;
            values.insert(vertex.vertex_id, (p, rgba));
        }
        overlay.weight_triangles = weight_triangles(self, &model, target, &values);
        overlay.weight_pies.clear();
    }
}

fn selected_mesh(selection: &[ObjectRef]) -> Option<&ObjectRef> {
    match selection {
        [mesh] if matches!(mesh.kind, ObjectKind::Mesh | ObjectKind::Deformer) => Some(mesh),
        _ => None,
    }
}

impl Document {
    pub fn can_bind_skin(&self, object: &ObjectRef) -> bool {
        let model = self.model();
        model.solver_bone_ids().next().is_some()
            && (model
                .mesh(&object.id)
                .is_some_and(|m| !m.vertex_ids.is_empty())
                || model
                    .transform(&object.id)
                    .is_some_and(|t| t.part_id.is_some()))
    }

    fn follow_bones<'a>(
        &self,
        model: &'a zipzi_core::state::DocumentState,
        source: &ObjectRef,
    ) -> impl Iterator<Item = &'a String> {
        let states = self.object_state_index();
        let warp = model.transform(&source.id);
        model.bone_order().iter().filter(move |id| {
            if states
                .state(&ObjectRef::new(ObjectKind::Bone, *id))
                .locked()
            {
                return false;
            }
            // Rigid children can follow any bone across Parts, including
            // a delayed bone, provided this would not form a mixed cycle.
            if let Some(source) = warp {
                let mut parent = model.scene_deformer_parent(id);
                while let Some(p) = parent.filter(|id| !id.is_empty()) {
                    if p == source.id {
                        return false;
                    }
                    parent = model.scene_deformer_parent(p);
                }
            }
            true
        })
    }

    pub fn can_start_bone_follow(&self, source: &ObjectRef) -> bool {
        if self.object_state(source).locked() || !self.supports_bone_parent(source) {
            return false;
        }
        let model = self.model();
        let parent = model
            .mesh(&source.id)
            .map(|m| m.parent())
            .or_else(|| model.transform(&source.id).map(|t| t.parent()));
        // The current parent can still be picked to back out of a proposed change.
        self.follow_bones(&model, source)
            .any(|id| Some(id.as_str()) != parent)
    }
}

impl crate::Editor {
    pub fn can_preview_skin_binding(&self) -> bool {
        self.edit_target() == crate::EditTarget::Setup
            && self.editing_context() == Some(crate::EditingContext::Modeling)
            && self
                .weight_tools()
                .and_then(|t| t.bone_weights.binding.as_ref())
                .is_some_and(|pick| {
                    !pick.follow
                        && pick.bound.is_empty()
                        && pick.island_seeds.is_none()
                        && !pick.chosen.is_empty()
                })
    }
    pub fn previewing_skin_binding(&self) -> bool {
        self.weight_tools()
            .is_some_and(|t| t.bone_weights.preview().is_some())
    }
    pub fn adding_binding_bones(&self) -> bool {
        self.weight_tools()
            .and_then(|t| t.bone_weights.binding.as_ref())
            .is_some_and(|p| !p.bound.is_empty())
    }

    /// Report one shared influence on the same deformation path. Siblings may
    /// share bones freely, even when they belong to the same Part.
    pub fn overlapping_binding_bone(&self) -> Option<(String, String)> {
        let doc = self.document()?;
        let tools = self.weight_tools()?;
        let weights = &tools.bone_weights;
        let mesh = &tools.weight_mesh(doc)?.id;
        let model = doc.skeletal_document();
        let chosen = match &weights.binding {
            Some(pick) if !pick.follow && !pick.chosen.is_empty() => pick.chosen.as_slice(),
            None if weights.pending_mesh.as_ref() == Some(mesh) => {
                let active = weights.active_bone.as_ref()?;
                if model.geometry_skinning(mesh)?.references_bone(active) {
                    return None;
                }
                std::slice::from_ref(active)
            }
            _ => return None,
        };
        let index = doc.object_index();
        let below = |child: &str, parent: &str| {
            let mut current = model.scene_deformer_parent(child);
            while let Some(id) = current.filter(|id| !id.is_empty()) {
                if id == parent {
                    return true;
                }
                current = model.scene_deformer_parent(id);
            }
            false
        };
        for id in chosen {
            let bone = ObjectRef::new(ObjectKind::Bone, id);
            if below(mesh, id) {
                return Some((
                    index.name(&bone).to_owned(),
                    index.name(tools.weight_mesh(doc)?).to_owned(),
                ));
            }
            for other in index.skinning_targets(&bone) {
                if &other.id != mesh && (below(&other.id, mesh) || below(mesh, &other.id)) {
                    return Some((index.name(&bone).to_owned(), index.name(other).to_owned()));
                }
            }
        }
        None
    }

    pub fn picking_bone_follow(&self) -> bool {
        self.weight_tools()
            .and_then(|t| t.bone_weights.binding.as_ref())
            .is_some_and(|p| p.follow)
    }
    pub fn picked_binding_bones(&self) -> &[String] {
        self.weight_tools()
            .and_then(|t| t.bone_weights.binding.as_ref())
            .map_or(&[], |p| p.chosen.as_slice())
    }
    pub fn bone_follow_move(&self) -> Option<crate::PaletteMove> {
        let tools = self.weight_tools()?;
        let doc = self.document()?;
        let pick = tools.bone_weights.binding.as_ref()?;
        let source = tools.weight_mesh(doc)?;
        let [bone] = pick.chosen.as_slice() else {
            return None;
        };
        if !pick.follow || !pick.current(doc, Some(source)) || !pick.can_pick(bone) {
            return None;
        }
        let model = doc.model();
        let parent = match source.kind {
            ObjectKind::Mesh => model.mesh(&source.id)?.parent_id.as_ref(),
            ObjectKind::Deformer => model.transform(&source.id)?.parent_id.as_ref(),
            _ => return None,
        };
        if matches!(parent,Some(zipzi_core::SpaceParentId::Bone(id)) if id==bone) {
            return None;
        }
        Some(crate::PaletteMove {
            projection: crate::PaletteProjection::Deformation,
            sources: vec![source.clone()],
            target: Some(ObjectRef::new(ObjectKind::Bone, bone)),
            position: crate::PalettePosition::Inside,
        })
    }
    pub fn weight_grid(&self) -> Option<(u32, u32, Vec<String>)> {
        let target = selected_mesh(self.workspace_selection())?;
        let doc = self.document()?.skeletal_document();
        let grid = &doc.transform(&target.id)?.warp;
        let meshes = doc
            .mesh_order()
            .iter()
            .filter(|id| {
                let mut parent = doc.mesh(id).unwrap().parent();
                while let Some(t) = doc.transform(parent) {
                    if t.id == target.id {
                        return true;
                    }
                    parent = t.parent();
                }
                false
            })
            .map(|id| doc.mesh(id).unwrap().name.clone())
            .collect();
        Some((grid.columns, grid.rows, meshes))
    }
    pub fn can_bind_selected_mesh(&self) -> bool {
        self.document().is_some_and(|document| {
            selected_mesh(self.workspace_selection())
                .is_some_and(|mesh| document.can_bind_skin(mesh))
        })
    }

    /// Identifies a change of paint target without recomputing per-vertex controls.
    /// The explicit pick can be absent or belong to the previous mesh.
    pub fn weight_edit_target(&self) -> Option<(&str, Option<&str>)> {
        let tools = self.weight_tools()?;
        if tools.active != ToolId::BoneWeights || tools.bone_weights.binding.is_some() {
            return None;
        }
        Some((
            &selected_mesh(self.workspace_selection())?.id,
            tools.bone_weights.active_bone.as_deref(),
        ))
    }
}

impl ToolController {
    pub(crate) fn sync_weight_selection(&mut self, selection: &[ObjectRef]) {
        let target = selected_mesh(selection).map_or(&[][..], std::slice::from_ref);
        if self.bone_weights.animation_selection.as_deref() != Some(target) {
            self.clear_selection();
            self.bone_weights.binding = None;
            self.bone_weights.pending_mesh = None;
            self.bone_weights.animation_selection = Some(target.to_vec());
        }
    }

    pub(crate) fn weight_mesh<'a>(&'a self, document: &'a Document) -> Option<&'a ObjectRef> {
        selected_mesh(
            self.bone_weights
                .animation_selection
                .as_deref()
                .unwrap_or(&document.context().selections),
        )
    }

    fn start_binding(&mut self, document: &Document, mode: BindingMode) -> Result<()> {
        let follow = matches!(mode, BindingMode::Follow);
        let islands = matches!(mode, BindingMode::Islands);
        let object = self
            .weight_mesh(document)
            .ok_or_else(|| anyhow!("Select a mesh"))?;
        document.ensure_editable(std::slice::from_ref(object))?;
        let model = document.model();
        ensure!(
            !islands || object.kind == ObjectKind::Mesh,
            "A Warp has one continuous grid. Use Auto."
        );
        let available: HashSet<_> = if follow {
            ensure!(
                document.can_start_bone_follow(object),
                "No eligible bones for this object"
            );
            document.follow_bones(&model, object).cloned().collect()
        } else {
            ensure!(
                document.can_bind_skin(object),
                "Select a Mesh or a Warp in a Part"
            );
            model.solver_bone_ids().cloned().collect()
        };
        let island_seeds = if islands {
            let ids: Vec<_> = self
                .components
                .iter()
                .filter(|c| &c.object == object)
                .map(|c| c.id)
                .collect();
            ensure!(!ids.is_empty(), "Select a vertex on each target island");
            Some(ids)
        } else {
            None
        };
        let bound = model
            .geometry_skinning(&object.id)
            .into_iter()
            .filter(|_| !islands)
            .flat_map(|s| s.referenced_bones().into_keys().map(str::to_owned))
            .collect();
        let chosen = model
            .mesh(&object.id)
            .and_then(|m| m.parent_id.as_ref())
            .or_else(|| model.transform(&object.id)?.parent_id.as_ref())
            .into_iter()
            .filter(|_| !islands && !follow && model.geometry_skinning(&object.id).is_none())
            .filter(|id| available.contains(id.as_str()))
            .map(|id| id.as_str().to_owned())
            .collect();
        self.bone_weights.binding = Some(BindSelection {
            preview: None,
            follow,
            mesh: object.id.clone(),
            available,
            bound,
            chosen,
            island_seeds,
            version: document.session.version(),
        });
        Ok(())
    }

    pub(crate) fn bone_weight_controls(&self, document: &Document) -> Option<BoneWeightControls> {
        let object = self.weight_mesh(document)?;
        self.weight_controls_for(&document.model(), object)
    }

    pub(super) fn weight_controls_for(
        &self,
        model: &zipzi_core::state::DocumentState,
        object: &ObjectRef,
    ) -> Option<BoneWeightControls> {
        let skin = model.geometry_skinning(&object.id)?;
        let bound = skin.referenced_bones();
        let pending = self
            .bone_weights
            .active_bone
            .as_deref()
            .filter(|_| self.bone_weights.pending_mesh.as_deref() == Some(object.id.as_str()));
        let mut bones = Vec::new();
        let mut colors = HashMap::new();
        for (index, record) in model
            .bone_order()
            .iter()
            .filter_map(|id| model.bone_record(id))
            .enumerate()
        {
            let bone = &record.bone;
            if bound.contains_key(bone.id.as_str()) || pending == Some(bone.id.as_str()) {
                // Use model order so a shared bone keeps its color across Parts.
                colors.insert(bone.id.clone(), weight_bone_color(index));
                bones.push((bone.id.clone(), bone.name.clone()));
            }
        }
        let active = self
            .bone_weights
            .active_bone
            .as_ref()
            .filter(|id| colors.contains_key(*id))
            .or_else(|| {
                bones
                    .iter()
                    .find(|(id, _)| bound.get(id.as_str()) == Some(&true))
                    .map(|b| &b.0)
            })
            .or_else(|| bones.first().map(|b| &b.0))?
            .clone();
        // The toolbar and pies use the same provisional IDs. Keep the actual
        // component selection (and therefore the brush mask) intact until release.
        let preview = match &self.gesture {
            Some(Gesture::BoneWeights(gesture)) if gesture.press.dragged => gesture
                .edit
                .as_ref()
                .filter(|edit| edit.marquee && &edit.mesh == object)
                .map(|edit| (gesture, edit)),
            _ => None,
        };
        let mut ids = HashSet::new();
        if preview.is_none_or(|(_, edit)| edit.append) {
            ids.extend(
                self.components
                    .iter()
                    .filter(|c| &c.object == object)
                    .filter_map(ComponentRef::weight_vertex),
            );
        }
        if let Some((gesture, edit)) = preview {
            ids.extend(edit.marquee_hits(&gesture.press));
        }
        let mut values = skin
            .vertices
            .iter()
            .filter(|v| ids.contains(&v.vertex_id))
            .map(|v| bone_weight(v, &active));
        let uniform = values
            .next()
            .filter(|w| values.all(|v| (v - *w).abs() < 0.00001));
        Some(BoneWeightControls {
            bones,
            colors,
            active,
            mode: self.bone_weights.mode.with_alt(self.alt),
            selected: ids.len(),
            selected_ids: ids,
            uniform,
        })
    }

    pub(crate) fn pick_weight_bone(
        &mut self,
        document: &Document,
        id: &str,
        allow_unbound: bool,
    ) -> bool {
        let model = document.model();
        let Some(mesh) = self.weight_mesh(document).cloned() else {
            return false;
        };
        if let Some(pick) = &mut self.bone_weights.binding {
            if pick.preview.is_none() && pick.can_pick(id) {
                if let Some(index) = pick.chosen.iter().position(|b| b == id) {
                    pick.chosen.remove(index);
                } else {
                    if pick.follow {
                        pick.chosen.clear();
                    }
                    pick.chosen.push(id.to_owned());
                }
            }
            return true;
        }
        let Some(skin) = model.geometry_skinning(&mesh.id) else {
            return false;
        };
        if !model.is_solver_bone(id) {
            return false;
        }
        let bound = skin.references_bone(id);
        if !bound
            && !allow_unbound
            && !(self.bone_weights.active_bone.as_deref() == Some(id)
                && self.bone_weights.pending_mesh.as_deref() == Some(mesh.id.as_str()))
        {
            return false;
        }
        self.bone_weights.pending_mesh = (!bound).then(|| mesh.id.clone());
        self.bone_weights.active_bone = Some(id.to_owned());
        true
    }

    /// Direct handles and bone controls sit above the artwork, even when another
    /// mesh covers it. Hover and press use the same displayed pose and priority.
    pub(super) fn weight_control_hit(
        &self,
        document: &Document,
        frame: &CanvasFrame,
        controls: &BoneWeightControls,
        point: ViewportPoint,
    ) -> Option<HitTarget> {
        let object = self.weight_mesh(document)?;
        let locks = document.object_state_index();
        if object.kind == ObjectKind::Deformer {
            if locks.is_locked(object) || !frame.geometry.in_isolation_scope(object) {
                return None;
            }
            if controls.mode == BoneWeightMode::Direct
                && let Some((id, _)) = weight_points(frame, &object.id)?
                    .into_iter()
                    .map(|(i, p)| (i, crate::picking::distance2(point, p)))
                    .filter(|(_, d)| *d <= crate::canvas_style::POINT_HIT_RADIUS.powi(2))
                    .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
            {
                return Some(HitTarget::Component(ComponentRef::from_weight_vertex(
                    object, id,
                )));
            }
        } else if !frame.geometry.mesh_points_available(object, &locks) {
            return None;
        }
        if controls.mode == BoneWeightMode::Direct
            && let Some(mesh) = frame.geometry.mesh(&object.id)
            && let Some((id, _)) = mesh
                .vertex_hits(point, frame.transform)
                .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            return Some(HitTarget::Component(ComponentRef {
                object: object.clone(),
                id,
            }));
        }
        if self.alt || self.shift {
            return None;
        }
        let visibility = self.deformer_visibility_for(frame);
        frame
            .geometry
            .skeleton
            .hits(
                point,
                frame.transform,
                &locks,
                |bone| {
                    frame.geometry.in_isolation_scope(bone)
                        && controls.colors.contains_key(&bone.id)
                        && (!visibility.hide_unselected_bone_controls || controls.active == bone.id)
                },
                false,
            )
            .next()
            .map(|(bone, ..)| HitTarget::Object(bone.object.clone()))
    }

    pub(super) fn weight_mesh_hit(
        &self,
        document: &Document,
        frame: &CanvasFrame,
        point: ViewportPoint,
    ) -> Option<HitTarget> {
        if self.alt
            || self.shift
            || self
                .weight_mesh(document)
                .is_some_and(|o| o.kind == ObjectKind::Deformer)
        {
            return None;
        }
        // Pass no preferred selection so the top visible, unlocked mesh wins overlaps.
        let mesh = frame.geometry.selectable_mesh_at(
            frame.transform.to_model(point),
            &[],
            &document.object_state_index(),
        )?;
        (Some(&mesh) != self.weight_mesh(document) && document.can_bind_skin(&mesh))
            .then_some(HitTarget::Object(mesh))
    }

    pub(super) fn begin_weight_gesture(
        &mut self,
        document: &Document,
        frame: &CanvasFrame,
        press: Press,
        primary: bool,
    ) -> Option<Gesture> {
        if document.session.observed_version() != document.session.version() {
            return None;
        }
        let controls = self.bone_weight_controls(document);
        let hit = if primary {
            None
        } else {
            controls
                .as_ref()
                .and_then(|c| self.weight_control_hit(document, frame, c, press.point))
                .or_else(|| self.weight_mesh_hit(document, frame, press.point))
        };
        let direct = self.bone_weights.mode == BoneWeightMode::Direct;
        let marquee = primary || (direct && !matches!(hit, Some(HitTarget::Component(_))));
        let pick_on_click = match hit {
            Some(HitTarget::Component(component)) => {
                if !self.components.contains(&component) {
                    self.components = vec![component];
                }
                None
            }
            Some(HitTarget::Object(bone)) if direct && bone.kind == ObjectKind::Bone => {
                self.pick_weight_bone(document, &bone.id, false);
                return None;
            }
            Some(HitTarget::Object(target)) => Some(target),
            _ => None,
        };
        // An unbound mesh has no stroke to start, but must still allow switching back.
        let edit = controls.and_then(|controls| {
            self.weight_edit(document, frame, press.point, controls, marquee, primary)
        });
        if edit.is_none() && pick_on_click.is_none() {
            return None;
        }
        Some(Gesture::BoneWeights(WeightGesture {
            press,
            version: document.session.version(),
            pick_on_click,
            edit,
        }))
    }

    fn weight_edit(
        &self,
        document: &Document,
        frame: &CanvasFrame,
        point: ViewportPoint,
        controls: BoneWeightControls,
        marquee: bool,
        append: bool,
    ) -> Option<WeightEdit> {
        let object = self.weight_mesh(document)?.clone();
        if !frame.geometry.in_isolation_scope(&object)
            || document.object_state_index().is_locked(&object)
            || (object.kind == ObjectKind::Mesh && !frame.geometry.mesh_visible(&object.id))
        {
            return None;
        }
        let model = document.model();
        let skin = if let Some(m) = model.mesh(&object.id) {
            m.skinning.clone()?
        } else {
            Arc::new(model.geometry_skinning(&object.id)?.clone())
        };
        let positions = weight_points(frame, &object.id)?;
        let points: Vec<_> = skin
            .vertices
            .iter()
            .map(|v| positions.get(&v.vertex_id).copied())
            .collect::<Option<_>>()?;
        let ids: HashSet<_> = self
            .components
            .iter()
            .filter(|c| c.object == object)
            .filter_map(ComponentRef::weight_vertex)
            .collect();
        let eligible = skin
            .vertices
            .iter()
            .map(|v| ids.is_empty() || ids.contains(&v.vertex_id))
            .collect();
        let new_bone_worlds = if !marquee && !skin.references_bone(&controls.active) {
            let rig = model.prepared_rig().ok()??;
            Some(
                model
                    .bone_order()
                    .iter()
                    .cloned()
                    .zip(rig.skin_bind().iter().copied())
                    .collect(),
            )
        } else {
            None
        };
        Some(WeightEdit {
            mesh: object,
            previous: point,
            base_mode: self.bone_weights.mode,
            segment_mode: controls.mode,
            active: controls.active,
            settings: self.brush_tools.presets.bone,
            peak: vec![0.; points.len()],
            points,
            eligible,
            new_bone_worlds,
            // A mesh click or marquee never needs a writable copy of the skin.
            candidate: skin.clone(),
            baseline: skin,
            marquee,
            append,
        })
    }
}

pub(super) struct WeightGesture {
    pub press: Press,
    version: zipzi_sdk::Version,
    pick_on_click: Option<ObjectRef>,
    edit: Option<WeightEdit>,
}

struct WeightEdit {
    mesh: ObjectRef,
    base_mode: BoneWeightMode,
    segment_mode: BoneWeightMode,
    active: String,
    settings: BrushSelectionSettings,
    points: Vec<ViewportPoint>,
    eligible: Vec<bool>,
    peak: Vec<f32>,
    new_bone_worlds: Option<HashMap<String, BoneWorld>>,
    baseline: Arc<MeshSkinning>,
    candidate: Arc<MeshSkinning>,
    previous: ViewportPoint,
    marquee: bool,
    append: bool,
}
impl WeightGesture {
    pub fn current(&self, d: &Document) -> bool {
        d.session.version() == self.version
    }
    pub fn accepts_frame(&self, v: FrameVersion) -> bool {
        v.binding == self.press.version.binding
            && v.viewport == self.press.version.viewport
            && v.scene >= self.press.version.scene
    }
    pub fn selection_operation(&self) -> Option<CanvasSelectionOperation> {
        let edit = self.edit.as_ref()?;
        edit.marquee.then_some(if edit.append {
            CanvasSelectionOperation::Add
        } else {
            CanvasSelectionOperation::Replace
        })
    }
    pub fn kind(&self) -> CanvasGestureKind {
        match &self.edit {
            Some(edit) if !edit.marquee && edit.base_mode == BoneWeightMode::Direct => {
                CanvasGestureKind::Move
            }
            Some(edit) if !edit.marquee => CanvasGestureKind::BrushWeights,
            _ => CanvasGestureKind::BoxSelect,
        }
    }
    pub fn overlay(&self, out: &mut OverlaySnapshot) {
        if self.selection_operation().is_some() && self.press.dragged {
            out.marquee = Some((self.press.point, self.press.current));
        }
    }
    pub fn update(&mut self, d: &mut Document) -> Result<bool> {
        ensure!(self.current(d), "Mesh changed during the weight edit");
        // Leave the first sample at the press until a drag wins. The first
        // stroke segment then covers the entire distance, including the threshold.
        if self.pick_on_click.is_some() {
            if !self.press.dragged {
                return Ok(false);
            }
            self.pick_on_click = None;
        }
        match &mut self.edit {
            Some(edit) if !edit.marquee => edit.update(d, &self.press),
            _ => Ok(false),
        }
    }
    pub fn take_click(&mut self) -> Option<(ObjectRef, Option<String>)> {
        let target = self.pick_on_click.take()?;
        Some((target, self.edit.as_ref().map(|edit| edit.active.clone())))
    }
    pub fn finish(&self, d: &mut Document, components: &mut Vec<ComponentRef>) -> Result<()> {
        let Some(edit) = &self.edit else {
            return Ok(());
        };
        if edit.marquee {
            let operation = if edit.append {
                region::SelectionOperation::Add
            } else {
                region::SelectionOperation::Replace
            };
            let hits = edit
                .marquee_hits(&self.press)
                .map(|id| ComponentRef::from_weight_vertex(&edit.mesh, id));
            operation.apply(components, hits.collect());
        } else if d.has_bone_weight_edit() {
            d.finish_edit()?;
        }
        Ok(())
    }
    pub fn cancel(&self, d: &mut Document, c: &mut Vec<ComponentRef>) -> bool {
        c.clone_from(&self.press.components);
        if d.has_bone_weight_edit() {
            d.cancel_edit();
            true
        } else {
            false
        }
    }
}

impl WeightEdit {
    fn marquee_hits(&self, press: &Press) -> impl Iterator<Item = zipzi_core::VertexId> {
        let area = SelectionRegion::rectangle(press.point, press.current);
        self.points
            .iter()
            .zip(&self.baseline.vertices)
            .filter_map(move |(&p, v)| {
                let hit = if press.dragged {
                    area.contains(p)
                } else {
                    crate::picking::distance2(p, press.point)
                        <= crate::canvas_style::POINT_HIT_RADIUS.powi(2)
                };
                hit.then_some(v.vertex_id)
            })
    }

    fn update(&mut self, d: &mut Document, press: &Press) -> Result<bool> {
        let current = press.current;
        let mode = self.base_mode.with_alt(press.alt);
        if mode != self.segment_mode {
            // A modifier changes the cursor immediately. Only paint when the pointer moves.
            if current == self.previous {
                return Ok(false);
            }
            self.segment_mode = mode;
            self.baseline = self.candidate.clone();
            self.peak.fill(0.);
        }
        if mode == BoneWeightMode::Direct && !press.dragged {
            return Ok(false);
        }
        if let Some(worlds) = self.new_bone_worlds.take() {
            bind_unbound_bone(Arc::make_mut(&mut self.candidate), &self.active, &worlds)?;
            self.baseline = self.candidate.clone();
        }
        let mut changed = false;
        for (i, &p) in self.points.iter().enumerate() {
            if !self.eligible[i] {
                continue;
            }
            let source = &self.baseline.vertices[i];
            let old = bone_weight(source, &self.active);
            let target = if mode == BoneWeightMode::Direct {
                old + (press.point.y - current.y) / 100.
            } else {
                let mut brush = self.settings;
                brush.weight = 1.;
                let coverage = brush.influence(p, self.previous, current);
                if coverage <= self.peak[i] {
                    continue;
                }
                self.peak[i] = coverage;
                match mode {
                    BoneWeightMode::Add => old + coverage * self.settings.weight,
                    BoneWeightMode::Remove => old - coverage * self.settings.weight,
                    BoneWeightMode::Replace => old + (self.settings.weight - old) * coverage,
                    BoneWeightMode::Direct => unreachable!(),
                }
            };
            let mut next = source.clone();
            assign_weight(&mut next, &self.active, target)?;
            if self.candidate.vertices[i] != next {
                Arc::make_mut(&mut self.candidate).vertices[i] = next;
                changed = true;
            }
        }
        self.previous = current;
        if changed {
            d.preview_bone_weights(&self.mesh.id, (*self.candidate).clone())?;
        }
        Ok(changed)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeightPie {
    pub position: ViewportPoint,
    pub selected: bool,
    pub slices: Vec<(u32, f32)>,
}

impl ToolController {
    pub(super) fn weight_overlay(
        &self,
        d: &Document,
        f: &CanvasFrame,
        model: &zipzi_core::state::DocumentState,
        controls: &BoneWeightControls,
        out: &mut OverlaySnapshot,
    ) {
        out.handles.clear();
        out.feedback.glue_labels.clear();
        let Some(object) = self.weight_mesh(d) else {
            return;
        };
        if !f.geometry.in_isolation_scope(object)
            || (object.kind == ObjectKind::Mesh && !f.geometry.mesh_visible(&object.id))
        {
            return;
        }
        out.feedback.point_unavailable = d
            .ensure_editable(std::slice::from_ref(object))
            .err()
            .map(|e| e.to_string());
        let Some(skin) = model.geometry_skinning(&object.id) else {
            return;
        };
        let Some(vertices) = weight_points(f, &object.id) else {
            return;
        };
        // Overlay the skinning pose in this target's display space. Preserve the
        // physical skeleton for constraint handles and bone manipulation.
        let parent = model
            .mesh(&object.id)
            .map(|m| m.parent())
            .or_else(|| model.transform(&object.id).map(|t| t.parent()))
            .unwrap_or("");
        if (skin.reference.is_some() || !f.geometry.skeleton.skin_worlds.is_empty())
            && let Ok(space) = crate::control_edit::ControlSpace::new(d, &f.geometry, parent)
        {
            let reference = skin.reference.map(BoneWorld::skin_reference);
            for key in skin.referenced_bones().into_keys() {
                let Some(bone) = model.bone_record(key) else {
                    continue;
                };
                let skeleton = &f.geometry.skeleton;
                let Some(world) = skeleton
                    .skin_worlds
                    .get(key)
                    .or_else(|| skeleton.worlds.get(key))
                else {
                    continue;
                };
                let mut prev = None;
                for step in 0..=16 {
                    let p = world.point([f64::from(bone.bone.length) * f64::from(step) / 16., 0.]);
                    let Some([x, y]) = reference.map_or(Some(p), |r| r.inverse_point(p)) else {
                        break;
                    };
                    let current = f
                        .transform
                        .to_viewport(space.to_model(zipzi_core::Vec2::new(x as f32, y as f32)));
                    if !current.x.is_finite() || !current.y.is_finite() {
                        break;
                    }
                    if let Some(start) = prev {
                        out.warp_frame_lines.push((start, current));
                    }
                    prev = Some(current);
                }
            }
        }
        let bone_slots: HashMap<_, _> = controls
            .bones
            .iter()
            .enumerate()
            .map(|(slot, (id, _))| (id.as_str(), slot))
            .collect();
        let mut influences = Vec::new();
        let mut values = HashMap::with_capacity(vertices.len());
        for v in &skin.vertices {
            let Some(&p) = vertices.get(&v.vertex_id) else {
                continue;
            };
            influences.clear();
            influences.extend(
                v.influences
                    .iter()
                    .filter(|i| i.bind.weight > 0.)
                    .map(|i| (bone_slots[i.bind.bone_id.as_str()], i.bind.weight)),
            );
            influences.sort_unstable_by_key(|&(slot, _)| slot);
            let slices: Vec<_> = influences
                .chunk_by(|a, b| a.0 == b.0)
                .map(|group| {
                    let id = &controls.bones[group[0].0].0;
                    (controls.colors[id], group.iter().map(|&(_, w)| w).sum())
                })
                .collect();
            values.insert(v.vertex_id, (p, mixed_weight_rgba(&slices)));
            out.weight_pies.push(WeightPie {
                position: p,
                selected: controls.selected_ids.contains(&v.vertex_id),
                slices,
            });
        }
        out.weight_triangles = weight_triangles(f, model, &object.id, &values);
        if out.feedback.active_gesture != Some(CanvasGestureKind::BoxSelect)
            && out.feedback.point_unavailable.is_none()
        {
            let operation = match controls.mode {
                BoneWeightMode::Direct => return,
                BoneWeightMode::Add => CanvasSelectionOperation::Add,
                BoneWeightMode::Remove => CanvasSelectionOperation::Remove,
                BoneWeightMode::Replace => CanvasSelectionOperation::Replace,
            };
            out.selection_brush = self.brush_footprint(f, self.brush_tools.presets.bone, operation);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_core::{
        Vec2,
        skeleton::{BoneInfluence, MeshSkinInfluence, MeshSkinVertex},
    };

    fn influence(id: u32, bone: &str, x: f32, weight: f32) -> MeshSkinInfluence {
        MeshSkinInfluence {
            id,
            bind: BoneInfluence {
                bone_id: bone.into(),
                local: Vec2::new(x, 2.),
                weight,
            },
        }
    }

    #[test]
    fn duplicates_keep_bind_points_and_proportions_in_an_unlimited_influence_list() {
        let mut vertex = MeshSkinVertex {
            vertex_id: 32,
            influences: vec![
                influence(7, "a", 1., 0.125),
                influence(2, "b", 2., 0.125),
                influence(9, "a", 3., 0.375),
                influence(6, "c", 4., 0.125),
                influence(3, "d", 5., 0.25),
            ],
        };
        let mut expected = vertex.clone();
        for (i, weight) in expected
            .influences
            .iter_mut()
            .zip([0.0625, 0.1875, 0.1875, 0.1875, 0.375])
        {
            i.bind.weight = weight;
        }
        assign_weight(&mut vertex, "a", 0.25).unwrap();
        assert_eq!(vertex, expected);
        assign_weight(&mut vertex, "a", 1.).unwrap();
        assert_eq!(vertex.influences.len(), 5);
        assert_eq!(bone_weight(&vertex, "a"), 1.);
        assert_eq!(bone_weight(&vertex, "d"), 0.);
        let sole = vertex.clone();
        assert_eq!(
            assign_weight(&mut vertex, "a", 0.).unwrap_err().code,
            "WEIGHT_REMAINDER_UNASSIGNED"
        );
        assert_eq!(vertex, sole);
    }

    #[test]
    fn absent_bind_point_and_explicit_zero_weight_bind_point_are_distinct() {
        let mut sparse = MeshSkinVertex {
            vertex_id: 37,
            influences: vec![influence(4, "sleeve", 80., 1.)],
        };
        let mut bound = sparse.clone();
        bound.influences.push(influence(9, "shoulder", 42., 0.));
        assign_weight(&mut sparse, "shoulder", 0.25).unwrap();
        assign_weight(&mut bound, "shoulder", 0.25).unwrap();
        assert_eq!(sparse.influences[1].bind.local, Vec2::default());
        assert_eq!(bound.influences[1], influence(9, "shoulder", 42., 0.25));
        for v in [sparse, bound] {
            assert_eq!(bone_weight(&v, "sleeve"), 0.75);
            assert_eq!(bone_weight(&v, "shoulder"), 0.25);
        }
    }

    #[test]
    fn new_influence_uses_setup_position_and_a_free_local_id() {
        let source = BoneWorld {
            origin: [10., 2.],
            x_axis: [1., 0.],
            y_axis: [0., 1.],
            direction_scale: None,
        };
        let target = BoneWorld {
            origin: [15., 0.],
            x_axis: [0., 2.],
            y_axis: [-1., 0.],
            direction_scale: None,
        };
        let mut worlds = HashMap::from([("a".into(), source), ("b".into(), target)]);
        let original = MeshSkinVertex {
            vertex_id: 3,
            influences: vec![influence(u32::MAX, "a", 3., 1.)],
        };
        let mut skin = MeshSkinning {
            reference: None,
            vertices: vec![original.clone()].into(),
        };
        bind_unbound_bone(&mut skin, "b", &worlds).unwrap();
        let vertex = &mut skin.vertices[0];
        assign_weight(vertex, "b", 0.25).unwrap();
        assert_eq!(vertex.influences[0].id, u32::MAX);
        assert_eq!(vertex.influences[0].bind.weight, 0.75);
        assert_eq!(vertex.influences[1], influence(0, "b", 2., 0.25));
        assign_weight(vertex, "b", 0.).unwrap();
        assert_eq!(vertex.influences[1].id, 0);
        worlds.get_mut("b").unwrap().x_axis = [0., 0.];
        let mut unchanged = MeshSkinning {
            reference: None,
            vertices: vec![original.clone()].into(),
        };
        assert!(bind_unbound_bone(&mut unchanged, "b", &worlds).is_err());
        assert_eq!(unchanged.vertices[0], original);
    }
}
