use super::*;
use zipzi_core::Vec2;
use zipzi_editor_core::{
    CanvasFrame, CanvasInput, OverlaySnapshot, OverlayVertex, constraint_paths::viewport,
};
use zipzi_sdk::RigEdit;

struct NewPath {
    placeholder: String,
    skin: String,
    new_skin: bool,
    name: String,
}
pub(super) struct Sketch {
    slot: String,
    member: String,
    setup: Option<ControlShape>,
    new: Option<NewPath>,
    points: Vec<[f64; 2]>,
    original: Vec<[f64; 2]>,
    dragging: Option<usize>,
    grab: ([f64; 2], [f64; 2]),
    viewport: Option<zipzi_editor_core::ViewportBinding>,
    worlds: std::collections::HashMap<String, BoneWorld>,
    slot_world: BoneWorld,
    evaluator: zipzi_core::evaluation::FrameEvaluator,
    dirty: bool,
    installed: bool,
}
fn vec2(p: [f64; 2]) -> Vec2 {
    Vec2 {
        x: p[0] as f32,
        y: p[1] as f32,
    }
}
fn local(world: BoneWorld, p: [f64; 2]) -> anyhow::Result<Vec2> {
    world
        .authoring_point(p)
        .map(vec2)
        .ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.singular_path")))
}
impl Sketch {
    pub(super) fn drawing(&self) -> bool {
        self.new.is_some()
    }
    fn edits(&self) -> anyhow::Result<Vec<RigEdit>> {
        if let Some(new) = &self.new {
            let pts = self
                .points
                .iter()
                .map(|p| local(self.slot_world, *p))
                .collect::<anyhow::Result<Vec<_>>>()?;
            let mut vertices = vec![pts[0], pts[0]];
            for (i, ab) in pts.windows(2).enumerate() {
                let (a, b) = (ab[0], ab[1]);
                let last = pts[i.saturating_sub(1)];
                let next = pts[(i + 2).min(pts.len() - 1)];
                vertices.extend([
                    Vec2 {
                        x: a.x + (b.x - last.x) / 6.,
                        y: a.y + (b.y - last.y) / 6.,
                    },
                    Vec2 {
                        x: b.x - (next.x - a.x) / 6.,
                        y: b.y - (next.y - a.y) / 6.,
                    },
                    b,
                ]);
            }
            vertices.push(*pts.last().unwrap());
            let shape = ControlShape {
                vertices,
                kind: ControlKind::Path {
                    closed: false,
                    constant_speed: true,
                    lengths: vec![],
                },
                skinning: None,
                vertex_ids: vec![],
            };
            if self.installed {
                return Ok(vec![RigEdit::PutControlShape {
                    control: self.member.clone(),
                    shape,
                    weights: None,
                }]);
            }
            let mut edits = Vec::new();
            if new.new_skin {
                edits.extend([
                    RigEdit::CreateSkin {
                        id: new.skin.clone(),
                        name: "Default".into(),
                    },
                    RigEdit::SetDefaultSkin {
                        skin: Some(new.skin.clone()),
                    },
                ]);
            }
            edits.extend([
                RigEdit::CreatePlaceholder {
                    id: new.placeholder.clone(),
                    slot: self.slot.clone(),
                    name: new.name.clone(),
                },
                RigEdit::CreateControlShape {
                    id: self.member.clone(),
                    slot: self.slot.clone(),
                    name: new.name.clone(),
                    shape,
                    weights: None,
                },
                RigEdit::SetSkinMapping {
                    skin: new.skin.clone(),
                    slot: self.slot.clone(),
                    placeholder: new.placeholder.clone(),
                    target: Some(zipzi_contract::authoring::SkinMappingTarget::Control(
                        self.member.clone(),
                    )),
                },
                RigEdit::SetSlotPlaceholder {
                    slot: self.slot.clone(),
                    placeholder: Some(new.placeholder.clone()),
                },
            ]);
            return Ok(edits);
        }
        let mut shape = self.setup.clone().unwrap();
        for (i, (p, old)) in self
            .points
            .iter()
            .zip(&self.original)
            .enumerate()
            .filter(|(_, (p, o))| p != o)
        {
            let delta = [p[0] - old[0], p[1] - old[1]];
            if let Some(skinning) = &mut shape.skinning {
                let vertex = skinning
                    .vertices
                    .iter_mut()
                    .find(|v| v.vertex_id == shape.vertex_ids[i])
                    .ok_or_else(|| anyhow::anyhow!("Missing path vertex"))?;
                let sum: f64 = vertex
                    .influences
                    .iter()
                    .map(|w| f64::from(w.bind.weight))
                    .sum();
                anyhow::ensure!(sum > 0., "{}", t!("skeletal.singular_path"));
                for w in vertex.influences.iter_mut().filter(|w| w.bind.weight != 0.) {
                    let world = self
                        .worlds
                        .get(&w.bind.bone_id)
                        .ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.singular_path")))?;
                    let offset = world
                        .inverse_vector(delta.map(|x| x / sum))
                        .ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.singular_path")))?;
                    w.bind.local.x += offset[0] as f32;
                    w.bind.local.y += offset[1] as f32;
                }
            } else {
                shape.vertices[i] = local(self.slot_world, *p)?;
            }
        }
        Ok(vec![RigEdit::PutControlShape {
            control: self.member.clone(),
            shape,
            weights: None,
        }])
    }
    pub(super) fn update_preview(
        &mut self,
        plan: &mut SkeletalConstraintPlan,
        doc: &zipzi_editor_core::Document,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.new.is_none() || self.points.len() >= 2,
            "{}",
            t!("skeletal.draw_path_hint")
        );
        if self.dirty {
            plan.revise_path(doc, self.edits()?, &mut self.evaluator)?;
            self.installed = true;
            self.dirty = false;
        }
        Ok(())
    }
    fn visible_point(&self, i: usize) -> bool {
        !matches!(
            self.setup.as_ref().map(|s| &s.kind),
            Some(ControlKind::Path { closed: false, .. })
        ) || (i > 0 && i + 1 < self.points.len())
    }
    pub(super) fn overlay(&self, frame: &CanvasFrame, o: &mut OverlaySnapshot) {
        let t = frame.transform;
        o.constraint_captured =
            self.dragging.is_some() && self.viewport == Some(frame.version.binding);
        for (i, &p) in self
            .points
            .iter()
            .enumerate()
            .filter(|(i, _)| self.visible_point(*i))
        {
            o.vertices.push(OverlayVertex {
                id: i as u32,
                position: viewport(t, p),
                selected: true,
                hovered: self.dragging == Some(i),
                kind: Default::default(),
                editable: true,
            });
        }
        o.reference_lines.extend(
            self.points
                .windows(2)
                .map(|p| (viewport(t, p[0]), viewport(t, p[1]))),
        );
    }
}
impl EditorView {
    pub(crate) fn draw_constraint_path_slot(&mut self, cx: &mut Context<Self>) {
        if !self
            .constraint_draft()
            .is_some_and(|d| d.needs_path_slot(self.editor.document().unwrap()))
        {
            return;
        }
        self.update_constraint(cx, |d, doc| {
            let model = doc.skeletal_document();
            let first = model.bone(&d.record.bones[0]).unwrap();
            let bone = first.parent_id.clone().unwrap_or_else(|| first.id.clone());
            let id = uuid::Uuid::new_v4().to_string();
            d.new_slot = Some((id.clone(), bone, uuid::Uuid::new_v4().to_string()));
            d.record.target = id;
            d.prepare(doc)
        });
        if self.constraint_draft().is_some_and(|d| d.error.is_none()) {
            self.start_path_sketch(true, cx);
        }
    }
    pub(super) fn start_path_sketch(&mut self, new: bool, cx: &mut Context<Self>) {
        self.update_constraint(cx, |d, doc| {
            let pose = d
                .preview
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.pick_slot")))?;
            let model = doc.skeletal_document();
            let slot = &d.record.target;
            let bone = model
                .slot(slot)
                .map(|s| &s.bone_id)
                .or_else(|| {
                    d.new_slot
                        .as_ref()
                        .filter(|(id, ..)| id == slot)
                        .map(|(_, b, _)| b)
                })
                .ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.pick_slot")))?;
            let slot_world = pose
                .path_bone_world(bone)
                .ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.singular_path")))?;
            let uid = || uuid::Uuid::new_v4().to_string();
            let mut sketch = Sketch {
                slot: slot.clone(),
                member: uid(),
                setup: None,
                new: None,
                points: vec![],
                original: vec![],
                dragging: None,
                grab: Default::default(),
                viewport: None,
                worlds: Default::default(),
                slot_world,
                dirty: false,
                installed: false,
                evaluator: Default::default(),
            };
            if new {
                let skin = model
                    .skin_settings()
                    .setup_skins
                    .last()
                    .or(model.skin_settings().default_skin_id.as_ref());
                sketch.new = Some(NewPath {
                    placeholder: uid(),
                    skin: skin.cloned().unwrap_or_else(uid),
                    new_skin: skin.is_none(),
                    name: format!("{} path", d.record.name),
                });
            } else {
                let path = pose
                    .path()
                    .ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.slot_without_path")))?;
                let shape = model.control_shape(&path.member).unwrap().clone();
                if let Some(skinning) = &shape.skinning {
                    for w in skinning.vertices.iter().flat_map(|v| &v.influences) {
                        let id = &w.bind.bone_id;
                        if let Some(world) = pose.path_bone_world(id) {
                            sketch.worlds.insert(id.clone(), world);
                        }
                    }
                }
                sketch.member = path.member.clone();
                sketch.points = path.points.clone();
                sketch.original = path.points.clone();
                sketch.setup = Some(shape);
            }
            d.sketch = Some(sketch);
            Ok(())
        });
        if let Some(d) = self.authoring.constraint_draft.as_mut()
            && let Some(error) = &d.error
        {
            if d.creating {
                d.record.target.clear();
                d.new_slot = None;
                d.preview = None;
                d.step = Step::Target;
            } else {
                let error = error.clone();
                self.cancel_constraint(cx);
                self.set_edit_error(error, cx);
            }
        }
    }

    pub(crate) fn edit_path_shape(
        &mut self,
        context: AuthoringContext,
        object: &ObjectRef,
        new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_path_edit(context, object, window, cx);
        if self
            .constraint_draft()
            .is_some_and(|d| d.record.id == object.id)
        {
            self.start_path_sketch(new, cx);
        }
    }
    pub(crate) fn path_sketch_input(
        &mut self,
        input: CanvasInput,
        frame: &CanvasFrame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            input,
            CanvasInput::Down { .. }
                | CanvasInput::Move {
                    left_down: true,
                    ..
                }
                | CanvasInput::Up { .. }
        ) {
            return;
        }
        let Some(d) = self.authoring.constraint_draft.as_mut() else {
            return;
        };
        let Some(sketch) = &mut d.sketch else {
            return;
        };
        let point = match input {
            CanvasInput::Down { point, .. }
            | CanvasInput::Move { point, .. }
            | CanvasInput::Up { point, .. } => point,
            _ => return,
        };
        let p = frame.transform.to_model(point);
        let at = [f64::from(p.x), f64::from(p.y)];
        match input {
            CanvasInput::Down { .. } => {
                sketch.viewport = Some(frame.version.binding);
                sketch.dragging = sketch
                    .points
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| sketch.visible_point(*i))
                    .map(|(i, p)| {
                        let v = viewport(frame.transform, *p);
                        (i, (v.x - point.x).hypot(v.y - point.y))
                    })
                    .filter(|(_, d)| *d <= 8.)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|p| p.0);
                if sketch.new.is_some() && sketch.dragging.is_none() {
                    sketch.points.push(at);
                    sketch.dirty = true;
                    sketch.dragging = Some(sketch.points.len() - 1);
                }
                if let Some(i) = sketch.dragging {
                    sketch.grab = (at, sketch.points[i]);
                }
            }
            _ => {
                if sketch.viewport != Some(frame.version.binding) {
                    return;
                }
                let Some(i) = sketch.dragging else {
                    return;
                };
                let (press, original) = sketch.grab;
                let next = std::array::from_fn(|axis| original[axis] + (at[axis] - press[axis]));
                sketch.dirty |= sketch.points[i] != next;
                sketch.points[i] = next;
                if matches!(input, CanvasInput::Up { .. }) {
                    sketch.dragging = None;
                }
            }
        }
        let publish = sketch.new.is_none()
            && matches!(input, CanvasInput::Up { .. })
            && sketch.original != sketch.points;
        if sketch.new.is_none() || sketch.points.len() >= 2 {
            let result = sketch.update_preview(
                d.preview
                    .as_mut()
                    .expect("sketch owns a constraint preview"),
                self.editor.document().unwrap(),
            );
            d.error = result.err().map(|e| e.to_string());
        }
        if publish && d.error.is_none() {
            d.sketch = None;
            let id = d.record.id.clone();
            // Publishing reconciles the input regions after the viewport releases its pointer handler.
            cx.defer_in(window, move |view, window, cx| {
                if view.constraint_draft().is_some_and(|draft| {
                    draft.record.id == id && draft.sketch.is_none() && draft.step == Step::Ready
                }) {
                    view.publish_ready_constraint(window, cx);
                }
            });
        } else if matches!(input, CanvasInput::Down { .. } | CanvasInput::Up { .. }) {
            self.notify_constraint_draft(cx);
        } else {
            self.refresh_constraint_canvas(cx);
        }
    }
}

pub(crate) fn position_handle(
    c: &RigConstraint,
    frame: &CanvasFrame,
    plan: Option<&SkeletalConstraintPlan>,
    o: &mut OverlaySnapshot,
) {
    if let ConstraintKind::Path {
        position_percent, ..
    } = c.kind
        && let Some(p) = plan.map_or_else(|| frame.constraint_path(c), |p| p.path())
    {
        let pos = c
            .setup
            .get(&ConstraintChannel::Position)
            .copied()
            .unwrap_or(0.);
        let v = viewport(frame.transform, p.handle(pos, position_percent));
        o.vertices.push(OverlayVertex {
            id: 0,
            position: v,
            selected: true,
            hovered: false,
            kind: Default::default(),
            editable: true,
        });
    }
}
pub(crate) struct PositionDrag {
    binding: zipzi_editor_core::ViewportBinding,
    token: zipzi_editor_core::PropertyEditToken,
    patch: zipzi_editor_core::PropertyPatch,
    path: zipzi_editor_core::constraint_paths::CanvasPath,
    percent: bool,
    press: zipzi_editor_core::ViewportPoint,
    handle: zipzi_editor_core::ViewportPoint,
    initial: f32,
}
impl PositionDrag {
    pub(crate) fn captured(&self, frame: &CanvasFrame) -> bool {
        self.binding == frame.version.binding
    }
    pub(crate) fn value_for(&self, object: &ObjectRef) -> Option<f32> {
        if &self.token.object != object {
            return None;
        }
        self.patch
            .changes
            .get(&zipzi_editor_core::property::constraint::POSITION.key)?
            .number()
            .map(|v| v as f32)
    }
}
impl EditorView {
    pub(crate) fn finish_path_position(&mut self, commit: bool, cx: &mut Context<Self>) {
        if let Some(d) = self.authoring.path_position.take() {
            if commit {
                let result = self.editor.finish_property_edit(&d.token);
                self.complete_edit(result, cx);
            } else {
                self.editor.cancel_property_edit(&d.token);
                self.redraw(cx);
            }
        }
    }
    pub(crate) fn path_position_input(
        &mut self,
        input: CanvasInput,
        frame: &CanvasFrame,
        cx: &mut Context<Self>,
    ) -> bool {
        use zipzi_editor_core::{PropertyPatch, PropertyValue, property::constraint::POSITION};
        if self.constraint_draft().is_some() {
            return false;
        }
        if self
            .authoring
            .path_position
            .as_ref()
            .is_some_and(|d| !self.editor.property_edit_owned(&d.token))
        {
            self.authoring.path_position = None;
        }
        if self.authoring.path_position.is_none() {
            let CanvasInput::Down { point, .. } = input else {
                return false;
            };
            let doc = self.editor.document().unwrap();
            let Some((record, None)) = self.inspected_constraint_overlay(doc) else {
                return false;
            };
            let ConstraintKind::Path {
                position_percent, ..
            } = record.kind
            else {
                return false;
            };
            let Some(path) = frame.constraint_path(&record) else {
                return false;
            };
            let current = record
                .setup
                .get(&ConstraintChannel::Position)
                .copied()
                .unwrap_or(0.);
            let handle = viewport(frame.transform, path.handle(current, position_percent));
            if (handle.x - point.x).hypot(handle.y - point.y) > 9. {
                return false;
            }
            let obj = ObjectRef::new(ObjectKind::RigConstraint, &record.id);
            let expected =
                std::collections::BTreeMap::from([(POSITION.key, PropertyValue::Float(current))]);
            let patch = PropertyPatch {
                scope: Default::default(),
                changes: expected.clone(),
                expected,
            };
            let result = self.editor.begin_property_edit(
                self.editor.editing_context_token().unwrap(),
                obj,
                &patch,
            );
            match result {
                Ok(token) => {
                    self.authoring.path_position = Some(PositionDrag {
                        binding: frame.version.binding,
                        token,
                        patch,
                        path: path.clone(),
                        percent: position_percent,
                        press: point,
                        handle,
                        initial: current,
                    })
                }
                Err(e) => self.set_edit_error(e.to_string(), cx),
            }
            self.notify_canvas(cx);
            return true;
        }
        let d = self.authoring.path_position.as_mut().unwrap();
        if d.binding != frame.version.binding {
            return false;
        }
        match input {
            CanvasInput::Move {
                point,
                left_down: true,
                ..
            }
            | CanvasInput::Up { point, .. } => {
                let value = if point == d.press {
                    if matches!(input, CanvasInput::Up { .. }) {
                        self.finish_path_position(false, cx);
                        return true;
                    }
                    d.initial
                } else {
                    let p = frame.transform.to_model(zipzi_editor_core::ViewportPoint {
                        x: d.handle.x + (point.x - d.press.x),
                        y: d.handle.y + (point.y - d.press.y),
                    });
                    let current = d.patch.changes[&POSITION.key]
                        .number()
                        .unwrap_or(f64::from(d.initial)) as f32;
                    d.path
                        .drag_position([p.x.into(), p.y.into()], d.percent, current)
                };
                d.patch
                    .changes
                    .insert(POSITION.key, PropertyValue::Float(value));
                let result = self.editor.update_property_edit(&d.token, &d.patch);
                self.refresh_modeling_preview(result, cx);
                if let Some(dock) = &self.dock {
                    App::notify(cx, dock.properties.entity_id());
                }
                if matches!(input, CanvasInput::Up { .. }) {
                    self.finish_path_position(true, cx);
                }
            }
            CanvasInput::Cancel => self.finish_path_position(false, cx),
            _ => {}
        }
        true
    }
}
