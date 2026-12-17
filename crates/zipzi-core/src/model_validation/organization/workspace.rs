use super::*;
pub(crate) struct SceneWorkspace<'a> {
    source: ModelContent<'a>,
    character_inputs: HashMap<String, Arc<crate::state::CharacterInput>>,
    parameter_order: Vec<String>,
    pub parts: HashMap<String, Arc<Part>>,
    part_order: Vec<String>,
    pub meshes: HashMap<String, Arc<Mesh>>,
    mesh_order: Vec<String>,
    pub transforms: HashMap<String, Arc<Transform>>,
    transform_order: Vec<String>,
    pub offscreens: HashMap<String, Arc<Offscreen>>,
    offscreen_order: Vec<String>,
    pub bindings: HashMap<String, Arc<MeshBinding>>,
    binding_order: Vec<String>,
    pub scene_bindings: HashMap<String, Arc<SceneBinding>>,
    scene_binding_order: Vec<String>,
    pub blend_bindings: HashMap<String, Arc<BlendShapeBinding>>,
    blend_binding_order: Vec<String>,
    pub glues: HashMap<String, Arc<Glue>>,
    glue_order: Vec<String>,
    hierarchy: HierarchyOrder,
    info: DisplayInfo,
    model3: Model3Settings,
    drawing: Option<Vec<DrawOrderGroup>>,
}
impl<'a> SceneWorkspace<'a> {
    pub fn new(model: &Model<'a>) -> Self {
        #[cfg(feature = "bench-instrumentation")]
        crate::benchmark::count("core.scene_workspace.build", 1);
        Self {
            source: model.content.clone(),
            character_inputs: model.content.character_inputs.shared_clones(),
            parameter_order: model.content.parameter_order.clone(),
            parts: model.content.parts.shared_clones(),
            part_order: model.content.part_order.clone(),
            meshes: model.content.meshes.shared_clones(),
            mesh_order: model.content.mesh_order.clone(),
            transforms: model.content.transforms.shared_clones(),
            transform_order: model.content.transform_order.clone(),
            offscreens: model.content.offscreens.shared_clones(),
            offscreen_order: model.content.offscreen_order.clone(),
            bindings: model.content.bindings.shared_clones(),
            binding_order: model.content.binding_order.clone(),
            scene_bindings: model.content.scene_bindings.shared_clones(),
            scene_binding_order: model.content.scene_binding_order.clone(),
            blend_bindings: model.content.blend_bindings.shared_clones(),
            blend_binding_order: model.content.blend_binding_order.clone(),
            glues: model.content.glues.shared_clones(),
            glue_order: model.content.glue_order.clone(),
            hierarchy: model.hierarchy_order().clone(),
            info: model.display_info().clone(),
            model3: model.model3_settings().clone(),
            drawing: model.content.draw_order_groups.clone(),
        }
    }
    pub fn model(&self) -> Model<'_> {
        let mut c = self.source.clone();
        c.character_inputs = RecordView::Shared(&self.character_inputs);
        c.parameter_order = &self.parameter_order;
        c.parts = RecordView::Shared(&self.parts);
        c.part_order = &self.part_order;
        c.meshes = RecordView::Shared(&self.meshes);
        c.mesh_order = &self.mesh_order;
        c.transforms = RecordView::Shared(&self.transforms);
        c.transform_order = &self.transform_order;
        c.offscreens = RecordView::Shared(&self.offscreens);
        c.offscreen_order = &self.offscreen_order;
        c.bindings = RecordView::Shared(&self.bindings);
        c.binding_order = &self.binding_order;
        c.scene_bindings = RecordView::Shared(&self.scene_bindings);
        c.scene_binding_order = &self.scene_binding_order;
        c.blend_bindings = RecordView::Shared(&self.blend_bindings);
        c.blend_binding_order = &self.blend_binding_order;
        c.glues = RecordView::Shared(&self.glues);
        c.glue_order = &self.glue_order;
        c.hierarchy_order = &self.hierarchy;
        c.display_info = &self.info;
        c.model3_settings = &self.model3;
        c.draw_order_groups = &self.drawing;
        Model::new(c)
    }
    pub fn apply(&mut self, delta: &Delta) {
        // Resolve removals once across all domains. A plain update neither
        // scans the existing maps nor walks the order vectors.
        let removed: std::collections::HashSet<_> = delta.removed.iter().collect();
        macro_rules! update {
            ($records:ident, $order:ident, $updates:ident) => {{
                if !removed.is_empty() {
                    self.$records.retain(|id, _| !removed.contains(id));
                    self.$order.retain(|id| !removed.contains(id));
                }
                for value in &delta.$updates {
                    let id = &value.id;
                    if self
                        .$records
                        .insert(id.clone(), Arc::new(value.clone().into()))
                        .is_none()
                    {
                        self.$order.push(id.clone());
                    }
                }
            }};
        }
        update!(character_inputs, parameter_order, parameters);
        update!(parts, part_order, parts);
        update!(meshes, mesh_order, meshes);
        update!(transforms, transform_order, transforms);
        update!(offscreens, offscreen_order, offscreens);
        update!(bindings, binding_order, bindings);
        update!(scene_bindings, scene_binding_order, scene_bindings);
        update!(blend_bindings, blend_binding_order, blends);
        update!(glues, glue_order, glues);
        for (id, parent) in &delta.parents {
            if let Some(p) = self.parts.get_mut(id) {
                Arc::make_mut(p).parent_id = parent.clone();
            } else if let Some(m) = self.meshes.get_mut(id) {
                Arc::make_mut(m).part_id = parent.clone();
            } else if let Some(t) = self.transforms.get_mut(id) {
                Arc::make_mut(t).part_id = (!parent.is_empty()).then(|| parent.clone().into());
            } else if let Some(o) = self.offscreens.get_mut(id) {
                Arc::make_mut(o).part_id = parent.clone();
            }
        }
        if let Some(v) = &delta.groups {
            self.info = v.clone();
        }
        if let Some(v) = &delta.hierarchy {
            self.hierarchy = v.clone();
        }
        if let Some(v) = &delta.drawing {
            self.drawing = Some(v.clone());
        }
        if let Some(v) = &delta.model3 {
            self.model3 = v.clone();
        }
    }
}
