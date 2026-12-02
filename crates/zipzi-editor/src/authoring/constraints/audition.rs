use super::*;
use gpui_kit::component::{Sizable, button::Button};
use zipzi_editor_core::{CanvasFrame, CanvasInput, constraint_audition::SolverAudition};
pub(crate) struct Audition {
    context: AuthoringContext,
    id: String,
    serial: uuid::Uuid,
    physics: bool,
    pose_revision: u64,
    origin: Option<(zipzi_editor_core::ViewportBinding, [f64; 2])>,
    pub(super) pose: SolverAudition,
}
impl Audition {
    pub(crate) fn overlay(
        &self,
        doc: &zipzi_editor_core::Document,
        frame: &CanvasFrame,
    ) -> zipzi_editor_core::OverlaySnapshot {
        let mut o = self.pose.overlay(doc, frame);
        o.constraint_captured = self.origin.is_some_and(|(b, _)| b == frame.version.binding);
        o.constraint_hint = Some(
            t!(if self.physics {
                "skeletal.swing"
            } else {
                "skeletal.try_source_hint"
            })
            .into_owned(),
        );
        o
    }
}
pub(crate) fn buttons(
    owner: WeakEntity<EditorView>,
    doc: &zipzi_editor_core::Document,
    ctx: AuthoringContext,
    id: &str,
    active: Option<&Audition>,
) -> AnyElement {
    let m = doc.skeletal_document();
    let c = m.skeletal_constraint(id).unwrap();
    let physics = matches!(c.kind, ConstraintKind::Physics(_));
    let mut form = div().flex().gap_1().flex_wrap();
    if physics || matches!(c.kind, ConstraintKind::Transform { .. }) {
        let start = owner.clone();
        let id = id.to_string();
        form = form.child(
            Button::new("constraint-audition")
                .small()
                .label(t!(if physics {
                    if active.is_some() {
                        "skeletal.replay_swing"
                    } else {
                        "skeletal.swing"
                    }
                } else {
                    "skeletal.try_source"
                }))
                .on_click(move |_, window, cx| {
                    _ = start.update(cx, |v, cx| {
                        if AuthoringContext::capture(&v.editor) == Some(ctx)
                            && v.prepare_property_inputs(ctx.editing.document, window, cx)
                        {
                            v.start_audition(&id, physics, cx);
                        }
                    });
                }),
        );
        if active.is_some() {
            form = form.child(
                Button::new("constraint-stop-audition")
                    .small()
                    .label(t!("skeletal.reset_preview"))
                    .on_click(move |_, _, cx| {
                        _ = owner.update(cx, |v, cx| v.stop_audition(cx));
                    }),
            );
        }
        if physics && m.bone(&c.target).is_some_and(|b| b.length == 0.) {
            form = form.child(t!("skeletal.zero_physics"));
        }
    }
    form.into_any_element()
}
impl EditorView {
    pub(crate) fn audition_active(&self) -> Option<&Audition> {
        self.constraint_audition.as_ref().filter(|a| {
            AuthoringContext::capture(&self.editor) == Some(a.context)
                && self
                    .editor
                    .document()
                    .is_some_and(|d| d.preview_revision() == a.pose_revision)
                && self.constraint_draft().is_none()
                && self
                    .editor
                    .document()
                    .and_then(|d| d.context().inspected.as_ref())
                    .is_some_and(|o| o.id == a.id)
        })
    }
    fn start_audition(&mut self, id: &str, physics: bool, cx: &mut Context<Self>) {
        let Some(context) = AuthoringContext::capture(&self.editor) else {
            return;
        };
        let serial = uuid::Uuid::new_v4();
        let pose = match SolverAudition::new(self.editor.document().unwrap(), id) {
            Ok(p) => p,
            Err(e) => {
                self.set_edit_error(e.to_string(), cx);
                return;
            }
        };
        self.constraint_audition = Some(Audition {
            context,
            id: id.into(),
            serial,
            physics,
            pose,
            pose_revision: self.editor.document().unwrap().preview_revision(),
            origin: None,
        });
        self.notify_constraint_draft(cx);
        if physics {
            cx.spawn(async move |view, cx| {
                for tick in 1..=120 {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs_f64(1. / 60.))
                        .await;
                    let running = view.update(cx, |v, cx| {
                        if !v.audition_active().is_some_and(|a| a.serial == serial) {
                            return false;
                        }
                        if let Err(e) = v
                            .constraint_audition
                            .as_mut()
                            .unwrap()
                            .pose
                            .sample([0.; 2], tick)
                        {
                            v.stop_audition(cx);
                            v.set_edit_error(e.to_string(), cx);
                            return false;
                        }
                        v.refresh_constraint_canvas(cx);
                        true
                    });
                    if !matches!(running, Ok(true)) {
                        break;
                    }
                }
            })
            .detach();
        }
    }
    pub(crate) fn stop_audition(&mut self, cx: &mut Context<Self>) {
        if self.constraint_audition.take().is_some() {
            self.notify_constraint_draft(cx);
        }
    }
    pub(crate) fn audition_input(
        &mut self,
        input: CanvasInput,
        frame: &CanvasFrame,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.audition_active().is_none() {
            return false;
        }
        let a = self.constraint_audition.as_mut().unwrap();
        if a.physics {
            return false;
        }
        let point = match input {
            CanvasInput::Down { point, .. }
            | CanvasInput::Move {
                point,
                left_down: true,
                ..
            }
            | CanvasInput::Up { point, .. } => frame.transform.to_model(point),
            _ => return true,
        };
        let p = [f64::from(point.x), f64::from(point.y)];
        if matches!(input, CanvasInput::Down { .. }) {
            a.origin = Some((frame.version.binding, p));
        }
        if let Some((binding, o)) = a.origin
            && binding == frame.version.binding
        {
            let result = a.pose.sample([p[0] - o[0], p[1] - o[1]], 0);
            if matches!(input, CanvasInput::Up { .. }) {
                a.origin = None;
            }
            if let Err(e) = result {
                self.set_edit_error(e.to_string(), cx);
            }
            self.refresh_constraint_canvas(cx);
        }
        true
    }
}
