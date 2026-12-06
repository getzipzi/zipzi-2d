use super::*;
use zipzi_editor_core::{
    CanvasFrame, CanvasInput, OverlaySnapshot, OverlayVertex, PathSketch, PathSketchError,
    constraint_paths::viewport,
};

pub(super) fn localized_path_error(error: anyhow::Error) -> anyhow::Error {
    match error.downcast_ref::<PathSketchError>() {
        Some(PathSketchError::Singular) => anyhow::anyhow!("{}", t!("skeletal.singular_path")),
        Some(PathSketchError::NeedsPoints) => anyhow::anyhow!("{}", t!("skeletal.draw_path_hint")),
        Some(PathSketchError::MissingSlot) => anyhow::anyhow!("{}", t!("skeletal.pick_slot")),
        Some(PathSketchError::MissingPath) => {
            anyhow::anyhow!("{}", t!("skeletal.slot_without_path"))
        }
        None => error,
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
            let slot = &d.record.target;
            let provisional_bone = d
                .new_slot
                .as_ref()
                .filter(|(id, ..)| id == slot)
                .map(|(_, bone, _)| bone.as_str());
            let sketch = PathSketch::new(doc, pose, slot, provisional_bone, &d.record.name, new)
                .map_err(localized_path_error)?;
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
        let Some(publish) = sketch.input(input, frame) else {
            return;
        };
        if sketch.can_preview() {
            let result = sketch.update_preview(
                d.preview
                    .as_mut()
                    .expect("sketch owns a constraint preview"),
                self.editor.document().unwrap(),
            );
            d.error = result
                .err()
                .map(|error| localized_path_error(error).to_string());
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
