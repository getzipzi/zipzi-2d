use super::*;
use gpui_kit::component::{Disableable, Sizable, button::Button};
use zipzi_editor_core::{CanvasFrame, constraint_audition::SolverAudition};
pub(crate) struct Audition {
    context: AuthoringContext,
    id: String,
    serial: uuid::Uuid,
    pose_revision: u64,
    pub(super) pose: SolverAudition,
}
impl Audition {
    pub(crate) fn overlay(
        &self,
        doc: &zipzi_editor_core::Document,
        frame: &CanvasFrame,
    ) -> zipzi_editor_core::OverlaySnapshot {
        self.pose.overlay(doc, frame)
    }
}
pub(crate) fn buttons(
    owner: WeakEntity<EditorView>,
    ctx: AuthoringContext,
    id: &str,
    active: bool,
    disabled: bool,
) -> AnyElement {
    let start = owner.clone();
    let id = id.to_owned();
    let label = t!(if active {
        "skeletal.replay_swing"
    } else {
        "skeletal.swing"
    });
    let start_button = Button::new("constraint-audition")
        .xsmall()
        .disabled(disabled)
        .accessibility_label(label.clone())
        .tooltip(label.clone());
    let start_button = if active {
        start_button.icon(gpui_kit::assets::IconName::RotateCcw)
    } else {
        start_button.label(label)
    };
    let mut form = div()
        .flex()
        .items_center()
        .gap_1()
        .child(start_button.on_click(move |_, win, cx| {
            _ = start.update(cx, |v, cx| {
                if AuthoringContext::capture(&v.editor) == Some(ctx)
                    && v.prepare_property_inputs(ctx.editing.document, win, cx)
                {
                    v.start_audition(&id, cx);
                }
            });
        }));
    if active {
        form = form.child(
            Button::new("constraint-stop-audition")
                .xsmall()
                .icon(gpui_kit::assets::IconName::Square)
                .tooltip(t!("skeletal.reset_preview"))
                .accessibility_label(t!("skeletal.reset_preview"))
                .on_click(move |_, _, cx| {
                    _ = owner.update(cx, |v, cx| v.stop_audition(cx));
                }),
        );
    }
    form.into_any_element()
}
impl EditorView {
    pub(crate) fn audition_active(&self) -> Option<&Audition> {
        self.authoring.constraint_audition.as_ref().filter(|a| {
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
    fn start_audition(&mut self, id: &str, cx: &mut Context<Self>) {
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
        self.authoring.constraint_audition = Some(Audition {
            context,
            id: id.into(),
            serial,
            pose,
            pose_revision: self.editor.document().unwrap().preview_revision(),
        });
        self.notify_constraint_draft(cx);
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
                        .authoring
                        .constraint_audition
                        .as_mut()
                        .unwrap()
                        .pose
                        .sample(tick)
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
    pub(crate) fn stop_audition(&mut self, cx: &mut Context<Self>) {
        if self.authoring.constraint_audition.take().is_some() {
            self.notify_constraint_draft(cx);
        }
    }
}
