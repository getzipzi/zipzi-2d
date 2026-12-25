//! Shared selection and atomic gestures across independently owned mesh topologies.
use super::*;
use crate::ModelVector;

#[path = "glue.rs"]
mod glue;
pub use glue::ManualGlueControls;

struct DraggedMesh {
    index: usize,
    starts: Vec<ManualVertexTarget>,
    pose: Option<PoseMapping>,
}

enum SharedGesture {
    Region(Gesture),
    GluePoint(Gesture),
    Drag {
        press: Gesture,
        meshes: Vec<DraggedMesh>,
    },
}
impl SharedGesture {
    fn press(&self) -> &Gesture {
        match self {
            Self::Region(g) | Self::GluePoint(g) | Self::Drag { press: g, .. } => g,
        }
    }
}

pub(in crate::tools) struct ManualMeshSession {
    modes: Vec<ManualMeshMode>,
    // Frozen model-space outlines never participate in picking or topology.
    pub(in crate::tools) pose_reference: Vec<(
        crate::ObjectRef,
        Vec<(crate::ModelPoint, crate::ModelPoint)>,
    )>,
    colors: Vec<usize>,
    active: usize,
    hovered: Option<usize>,
    hovered_binding: Option<(String, String)>,
    shared: Option<SharedGesture>,
    interaction: ManualInteraction,
    add_glue_point: bool,
    glue_target: Option<String>,
    retired_glue_target: Option<String>,
}
impl ManualMeshSession {
    pub fn with_colors(
        targets: Vec<ManualMeshTarget>,
        document: &Document,
        colors: Vec<usize>,
    ) -> Self {
        Self {
            pose_reference: Vec::new(),
            modes: targets
                .into_iter()
                .map(|t| ManualMeshMode::new(t, document))
                .collect(),
            active: 0,
            colors,
            hovered: None,
            hovered_binding: None,
            shared: None,
            interaction: ManualInteraction::default(),
            add_glue_point: false,
            glue_target: None,
            retired_glue_target: None,
        }
    }
    pub fn targets(&self) -> Vec<ManualMeshTarget> {
        self.modes.iter().map(|m| m.target.clone()).collect()
    }
    pub fn editable(&self) -> bool {
        self.modes.iter().all(|m| m.blocked.is_none())
    }
    pub fn target(&self) -> &ManualMeshTarget {
        &self.modes[self.active].target
    }
    pub fn diagnostic(&self) -> Option<&str> {
        self.modes[self.active].diagnostic.as_deref()
    }
    pub fn edit_viewport(&self) -> Option<crate::ViewportId> {
        self.interaction.edit_viewport
    }
    pub fn source_view(&self) -> bool {
        self.interaction.source_view
    }
    pub fn toggle_source_view(&mut self) {
        self.interaction.source_view = !self.interaction.source_view;
    }
    pub fn tool(&self) -> ManualTool {
        self.interaction.tool
    }
    pub fn clear_active_selection(&mut self) {
        let active = &mut self.modes[self.active];
        active.selected.clear();
        active.selected_edge = None;
    }
    pub fn bind_viewport(&mut self, viewport: crate::ViewportId) {
        self.interaction.edit_viewport.get_or_insert(viewport);
    }
    pub fn set_tool(&mut self, tool: ManualTool) {
        self.add_glue_point = false;
        self.hovered_binding = None;
        self.interaction.tool = tool;
    }
    pub fn dragging(&self) -> bool {
        self.pressed().is_some()
    }
    fn pressed(&self) -> Option<&Gesture> {
        self.shared
            .as_ref()
            .map(SharedGesture::press)
            .or(self.interaction.gesture.as_ref())
    }
    pub fn viewport(&self) -> Option<crate::ViewportId> {
        Some(self.pressed()?.version.binding.viewport)
    }
    pub fn accepts_frame(&self, version: FrameVersion) -> bool {
        self.pressed().is_some_and(|gesture| {
            version.binding.document == gesture.version.binding.document
                && version.scene >= gesture.version.scene
        })
    }
    fn retain_context(&self, document: &mut Document) {
        let objects: Vec<_> = self.modes.iter().map(|m| m.target.object.clone()).collect();
        document.retain_manual_mesh_context(&objects, &self.target().object);
    }
    pub fn reconcile(&mut self, document: &mut Document) {
        self.retain_context(document);
        if self
            .glue_target
            .as_deref()
            .is_some_and(|id| document.model().glue(id).is_none())
        {
            self.retired_glue_target = self.glue_target.take();
        }
        if self.glue_target.is_none()
            && self
                .retired_glue_target
                .as_deref()
                .is_some_and(|id| document.model().glue(id).is_some())
        {
            self.glue_target = self.retired_glue_target.take();
        }
        if self.dragging()
            && self
                .modes
                .iter()
                .any(|mode| document.validate_manual_target(&mode.target).is_err())
        {
            self.cancel(document);
        }
        for mode in &mut self.modes {
            mode.reconcile(document);
        }
        if !self.editable() {
            self.cancel(document);
            self.active = self
                .modes
                .iter()
                .position(|mode| mode.blocked.is_some())
                .unwrap();
        }
    }
    pub fn refresh_source(&mut self, document: &Document) -> Result<()> {
        for mode in &mut self.modes {
            mode.refresh_source(document)?;
        }
        Ok(())
    }
    pub fn cancel(&mut self, document: &mut Document) -> bool {
        let changed = self.shared.take().is_some()
            | self.interaction.gesture.take().is_some()
            | document.cancel_manual_mesh_gesture();
        for mode in &mut self.modes {
            mode.diagnostic = mode.blocked.clone();
        }
        self.hovered = None;
        self.hovered_binding = None;
        changed
    }
    pub fn settle(&mut self, document: &mut Document) -> Result<bool> {
        let active = self.shared.take().is_some() | self.interaction.gesture.take().is_some();
        let changed = document.has_manual_mesh_gesture();
        document.finish_manual_mesh_gesture()?;
        if changed {
            self.refresh_source(document)?;
        }
        Ok(active || changed)
    }
    pub fn select_all(&mut self, document: &Document) {
        for mode in &mut self.modes {
            mode.select_all(document);
        }
    }
    pub fn delete_selection(&mut self, document: &mut Document) -> Result<bool> {
        if !self.editable() {
            return Ok(false);
        }
        let operations = self
            .modes
            .iter()
            .filter_map(|mode| Some((mode.target.clone(), mode.delete_operation()?)))
            .collect::<Vec<_>>();
        if operations.is_empty() {
            return Ok(false);
        }
        if self.modes.len() == 1 {
            let (_, operation) = operations
                .into_iter()
                .next()
                .expect("selected mesh operation");
            if !self.modes[0].apply_once(document, operation)? {
                return Ok(false);
            }
        } else {
            document.preview_manual_mesh_batch(operations)?;
            document.finish_manual_mesh_gesture()?;
        }
        self.refresh_source(document)?;
        for mode in &mut self.modes {
            mode.selected.clear();
            mode.selected_edge = None;
        }
        Ok(true)
    }
    fn shown(&self, index: usize, frame: &CanvasFrame) -> bool {
        let object = &self.modes[index].target.object;
        frame.geometry.mesh_visible(&object.id) && frame.geometry.in_isolation_scope(object)
    }
    fn pick(&self, frame: &CanvasFrame, point: ViewportPoint) -> Option<usize> {
        let mut best: Option<(u8, f32, usize, usize)> = None;
        for (index, mode) in self.modes.iter().enumerate() {
            if !self.shown(index, frame) {
                continue;
            }
            let Some(mesh) = frame.geometry.mesh(&mode.target.object.id) else {
                continue;
            };
            let rank = match mode.nearest_hit(frame, point, self.source_view()) {
                Some((Hit::Vertex(_), distance)) => (0, distance),
                Some((Hit::Edge(..), distance)) => (1, distance),
                _ => {
                    let p = frame.transform.to_model(point);
                    let topology = &frame.geometry.topology.meshes[&mode.target.object.id];
                    let contains = mesh.triangles.iter().any(|ids| {
                        let vertices = ids.map(|id| mesh.vertices[topology.slots[&id]].1);
                        crate::picking::barycentric(p, vertices).is_some()
                    });
                    if !contains {
                        continue;
                    }
                    (2, 0.)
                }
            };
            let order = frame
                .geometry
                .meshes
                .iter()
                .position(|m| m.id == mode.target.object.id)
                .unwrap_or(0);
            let candidate = (rank.0, rank.1, usize::MAX - order, index);
            if best.is_none_or(|b| candidate < b) {
                best = Some(candidate);
            }
        }
        best.map(|v| v.3)
    }
    pub fn target_at(&self, frame: &CanvasFrame, point: ViewportPoint) -> &ManualMeshTarget {
        &self.modes[self.pick(frame, point).unwrap_or(self.active)].target
    }
    pub fn activate_at(
        &mut self,
        document: &mut Document,
        frame: &CanvasFrame,
        point: ViewportPoint,
    ) -> bool {
        if self.dragging() {
            return false;
        }
        let next = self.pick(frame, point).unwrap_or(self.active);
        let changed = next != self.active;
        self.active = next;
        self.retain_context(document);
        changed
    }
    pub fn edge_at(&self, frame: &CanvasFrame, point: ViewportPoint) -> Option<ManualMeshEdge> {
        if self.dragging() {
            return None;
        }
        self.modes[self.pick(frame, point).unwrap_or(self.active)].edge_at(
            frame,
            point,
            self.source_view(),
        )
    }
    pub fn input(
        &mut self,
        document: &mut Document,
        frame: &CanvasFrame,
        input: CanvasInput,
    ) -> Result<bool> {
        if matches!(input, CanvasInput::Cancel) {
            return Ok(self.cancel(document));
        }
        if !self.editable()
            || self
                .edit_viewport()
                .is_some_and(|v| v != frame.version.binding.viewport)
        {
            return Ok(false);
        }
        match input {
            CanvasInput::Down {
                point,
                shift,
                alt,
                primary,
            } => {
                self.cancel(document);
                if self.modes.len() > 1
                    && !primary
                    && matches!(self.tool(), ManualTool::Select | ManualTool::Lasso)
                    && let Some(binding) = self.pick_binding(document, frame, point)
                {
                    return self.begin_binding_drag(document, frame, binding, point, shift, alt);
                }
                if self.add_glue_point && !self.source_view() && !primary && !shift && !alt {
                    self.shared = Some(SharedGesture::GluePoint(Gesture {
                        version: frame.version,
                        transform: frame.transform,
                        start: point,
                        current: point,
                        kind: GestureKind::Create(Hit::Empty),
                        moved: false,
                    }));
                    return Ok(false);
                }
                self.active = self.pick(frame, point).unwrap_or(self.active);
                self.hovered = Some(self.active);
                let hit = self.modes[self.active].hit(frame, point, self.source_view());
                if !primary
                    && matches!(self.tool(), ManualTool::Select | ManualTool::Lasso)
                    && !shift
                    && !alt
                    && matches!(hit, Hit::Vertex(id) if !self.modes[self.active].selected.contains(&id))
                {
                    for (index, mode) in self.modes.iter_mut().enumerate() {
                        if index != self.active {
                            mode.selected.clear();
                            mode.selected_edge = None;
                        }
                    }
                }
                self.retain_context(document);
                let Some(gesture) =
                    self.modes[self.active].capture(&self.interaction, document, frame, input)
                else {
                    return Ok(false);
                };
                match gesture.kind {
                    GestureKind::Region { .. } => {
                        self.shared = Some(SharedGesture::Region(gesture))
                    }
                    GestureKind::Drag(_) => {
                        match self.capture_shared_drag(document, frame, gesture) {
                            Ok(drag) => self.shared = Some(drag),
                            Err(error) => {
                                self.modes[self.active].diagnostic = Some(error.to_string())
                            }
                        }
                    }
                    _ => self.interaction.gesture = Some(gesture),
                }
                Ok(false)
            }
            CanvasInput::Move { point, left_down } if self.shared.is_some() => {
                if !left_down {
                    return Ok(self.cancel(document));
                }
                self.update_shared(document, point)
            }
            CanvasInput::Up { point } if self.shared.is_some() => {
                let mut changed = self.update_shared(document, point)?;
                let gesture = self.shared.take().unwrap();
                match gesture {
                    SharedGesture::GluePoint(g) => {
                        if !g.moved {
                            match self.insert_overlap(document, frame, point) {
                                Ok(added) => {
                                    self.modes[self.active].diagnostic = None;
                                    changed = added;
                                }
                                Err(error) => {
                                    document.cancel_manual_mesh_gesture();
                                    self.modes[self.active].diagnostic = Some(error.to_string());
                                }
                            }
                        }
                    }
                    SharedGesture::Drag { .. } => {
                        changed |= document.has_manual_mesh_gesture();
                        document.finish_manual_mesh_gesture()?;
                        if changed {
                            self.refresh_source(document)?;
                        }
                    }
                    SharedGesture::Region(mut gesture) => {
                        gesture.update(point, true);
                        if gesture.moved {
                            let (operation, region) = match &gesture.kind {
                                GestureKind::Region {
                                    path, operation, ..
                                } => (*operation, path.region(gesture.start, point)),
                                _ => unreachable!(),
                            };
                            if let Some(region) = region {
                                let binding_vertices =
                                    self.binding_region_vertices(document, frame, &region);
                                for index in 0..self.modes.len() {
                                    if !self.shown(index, frame) {
                                        continue;
                                    }
                                    let mode = &mut self.modes[index];
                                    let mut ids = mode.region_vertices(
                                        frame,
                                        gesture.transform,
                                        &region,
                                        self.interaction.source_view,
                                    );
                                    ids.extend(
                                        binding_vertices
                                            .iter()
                                            .filter_map(|&(i, id)| (i == index).then_some(id)),
                                    );
                                    ids.sort_unstable();
                                    ids.dedup();
                                    operation.apply(&mut mode.selected, ids);
                                    mode.selected_edge = None;
                                }
                            }
                        } else {
                            let replace = matches!(
                                gesture.kind,
                                GestureKind::Region {
                                    operation: SelectionOperation::Replace,
                                    ..
                                }
                            );
                            if replace {
                                for (index, mode) in self.modes.iter_mut().enumerate() {
                                    if index != self.active {
                                        mode.selected.clear();
                                        mode.selected_edge = None;
                                    }
                                }
                            }
                            self.interaction.gesture = Some(gesture);
                            changed = self.modes[self.active].input(
                                &mut self.interaction,
                                document,
                                frame,
                                input,
                            )?;
                        }
                    }
                }
                Ok(changed)
            }
            CanvasInput::Move { point, .. } if !self.dragging() => {
                for mode in &mut self.modes {
                    mode.hover = Hit::Empty;
                }
                self.hovered_binding =
                    if matches!(self.tool(), ManualTool::Select | ManualTool::Lasso) {
                        self.pick_binding(document, frame, point).map(|h| h.key)
                    } else {
                        None
                    };
                if self.modes.len() == 1 {
                    self.hovered = self.pick(frame, point);
                    return self.modes[0].input(&mut self.interaction, document, frame, input);
                }
                if self.hovered_binding.is_some() {
                    self.hovered = None;
                    return Ok(false);
                }
                self.hovered = self.pick(frame, point);
                if let Some(index) = self.hovered {
                    self.modes[index].input(&mut self.interaction, document, frame, input)?;
                }
                Ok(false)
            }
            CanvasInput::Up { point } => {
                if self.interaction.gesture.as_ref().is_some_and(|g| {
                    matches!(
                        g.kind,
                        GestureKind::Connect(_) | GestureKind::Create(Hit::Vertex(_))
                    )
                }) && self
                    .pick(frame, point)
                    .is_some_and(|index| index != self.active)
                {
                    self.cancel(document);
                    self.modes[self.active].diagnostic =
                        Some("Connections must stay within one mesh".into());
                    return Ok(false);
                }
                self.modes[self.active].input(&mut self.interaction, document, frame, input)
            }
            CanvasInput::Leave => {
                for mode in &mut self.modes {
                    mode.hover = Hit::Empty;
                }
                self.hovered = None;
                self.hovered_binding = None;
                Ok(false)
            }
            _ => self.modes[self.active].input(&mut self.interaction, document, frame, input),
        }
    }
    fn update_shared(&mut self, document: &mut Document, point: ViewportPoint) -> Result<bool> {
        let Some(shared) = &mut self.shared else {
            return Ok(false);
        };
        match shared {
            SharedGesture::Region(gesture) | SharedGesture::GluePoint(gesture) => {
                gesture.update(point, false);
                Ok(false)
            }
            SharedGesture::Drag { press, meshes } => {
                press.update(point, false);
                if !press.moved || meshes.is_empty() {
                    return Ok(false);
                }
                let before = press.transform.to_model(press.start);
                let after = press.transform.to_model(point);
                let delta = ModelVector {
                    x: after.x - before.x,
                    y: after.y - before.y,
                };
                let selected: Vec<_> = meshes
                    .iter()
                    .flat_map(|drag| {
                        let id = &self.modes[drag.index].target.object.id;
                        drag.starts.iter().map(|v| (id.clone(), v.id))
                    })
                    .collect();
                let operations = meshes
                    .iter()
                    .map(|drag| {
                        let mode = &self.modes[drag.index];
                        let op = mode.move_operation(
                            document,
                            &drag.starts,
                            drag.pose.as_ref(),
                            delta,
                            &selected,
                        )?;
                        Ok((mode.target.clone(), op))
                    })
                    .collect::<Result<Vec<_>>>();
                let result = operations.and_then(|ops| document.preview_manual_mesh_batch(ops));
                match result {
                    Ok(changed) => {
                        self.modes[self.active].diagnostic = None;
                        Ok(changed)
                    }
                    Err(error) => {
                        self.modes[self.active].diagnostic = Some(error.to_string());
                        Ok(false)
                    }
                }
            }
        }
    }
    pub fn overlay(
        &self,
        document: &Document,
        frame: &CanvasFrame,
        shift: bool,
        alt: bool,
    ) -> OverlaySnapshot {
        let mut out = self.modes[self.active].overlay(&self.interaction, frame, shift, alt);
        let model = document.model();
        let style = |index: usize, mesh: &OverlaySnapshot, merged: &OverlaySnapshot| {
            let object = &self.modes[index].target.object;
            crate::OverlayMeshStyle {
                object: object.clone(),
                color_index: (self.modes.len() > 1).then_some(self.colors[index]),
                display_color: crate::property::display_color::read(
                    &model,
                    object.kind,
                    &object.id,
                ),
                vertices: merged.vertices.len()..merged.vertices.len() + mesh.vertices.len(),
                lines: merged.lines.len()..merged.lines.len() + mesh.lines.len(),
                automatic_lines: merged.automatic_lines.len()
                    ..merged.automatic_lines.len() + mesh.automatic_lines.len(),
                accent_lines: merged.accent_lines.len()
                    ..merged.accent_lines.len() + mesh.accent_lines.len(),
                hover_lines: merged.hover_lines.len()
                    ..merged.hover_lines.len() + mesh.hover_lines.len(),
            }
        };
        let active_style = style(self.active, &out, &OverlaySnapshot::default());
        out.mesh_styles.push(active_style);
        out.feedback.hovered_object_label = self
            .hovered
            .filter(|&index| {
                self.editable()
                    && self.shown(index, frame)
                    && self
                        .edit_viewport()
                        .is_none_or(|v| v == frame.version.binding.viewport)
            })
            .map(|index| {
                frame
                    .geometry
                    .index
                    .name(&self.modes[index].target.object)
                    .to_owned()
            });
        for (index, mode) in self.modes.iter().enumerate() {
            if index == self.active || !self.shown(index, frame) {
                continue;
            }
            let other = mode.overlay(&self.interaction, frame, shift, alt);
            let mesh_style = style(index, &other, &out);
            out.mesh_styles.push(mesh_style);
            let geometry = Arc::unwrap_or_clone(other.geometry);
            out.vertices.extend(geometry.vertices);
            out.lines.extend(geometry.lines);
            out.automatic_lines.extend(geometry.automatic_lines);
            out.accent_lines.extend(geometry.accent_lines);
            out.hover_lines.extend(geometry.hover_lines);
            out.glues.extend(geometry.glues);
            if self.hovered == Some(index) {
                out.feedback.manual_mesh_feedback = other.feedback.manual_mesh_feedback;
                out.feedback.manual_mesh_delete_unavailable =
                    other.feedback.manual_mesh_delete_unavailable;
                out.feedback.selection_operation = other.feedback.selection_operation;
            }
        }
        if !self.source_view() && self.edit_viewport() == Some(frame.version.binding.viewport) {
            for (object, lines) in &self.pose_reference {
                if frame.geometry.mesh_visible(&object.id) {
                    out.reference_lines.extend(lines.iter().map(|&(a, b)| {
                        (
                            frame.transform.to_viewport(a),
                            frame.transform.to_viewport(b),
                        )
                    }));
                }
            }
        }
        self.binding_overlay(document, frame, alt, &mut out);
        if let Some(shared) = &self.shared
            && shared.press().version.binding == frame.version.binding
        {
            out.feedback.active_gesture = Some(shared.press().kind());
            out.feedback.selection_operation = shared.press().selection_operation();
            if let SharedGesture::Region(g) = shared {
                g.selection_overlay(&mut out);
            }
        }
        out
    }
}
