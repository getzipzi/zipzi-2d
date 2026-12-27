//! Control-point and gizmo gestures: candidate ownership, transforms and feedback.
use super::{
    OverlaySnapshot,
    gesture::Press,
    hints::*,
    transform_constraints::{TransformConstraints, TranslationAxis},
};
use crate::ComponentRef;
use crate::control_edit::{ControlChange, ControlEdit, ControlScope};
use crate::{Document, FrameVersion, HitTarget};
use anyhow::{Result, ensure};

pub(super) struct ControlGesture {
    pub press: Press,
    pub target: HitTarget,
    modifiers: TransformConstraints,
    operation: ControlOperation,
    restore_selection: Option<(
        Vec<ComponentRef>,
        std::collections::HashMap<ComponentRef, f32>,
    )>,
}
enum ControlOperation {
    Edit(Option<ActiveEdit>),
    WarpFrame(WarpFrameDrag),
}

struct WarpFrameDrag {
    edit: Option<ActiveEdit>,
}

impl ControlOperation {
    fn edit(&self) -> Option<&ActiveEdit> {
        match self {
            Self::Edit(edit) | Self::WarpFrame(WarpFrameDrag { edit }) => edit.as_ref(),
        }
    }

    fn edit_mut(&mut self) -> Option<&mut ActiveEdit> {
        match self {
            Self::Edit(edit) | Self::WarpFrame(WarpFrameDrag { edit }) => edit.as_mut(),
        }
    }
}

struct ActiveEdit {
    edits: Vec<ControlEdit>,
    last: Option<ControlChange>,
    constrained: Option<String>,
    axis: Option<TranslationAxis>,
    rotation: Option<RotationDrag>,
}
struct RotationDrag {
    previous: f64,
    radians: f64,
}
impl RotationDrag {
    fn new(center: crate::ModelPoint, point: crate::ModelPoint) -> Self {
        Self {
            previous: f64::from(point.y - center.y).atan2(f64::from(point.x - center.x)),
            radians: 0.,
        }
    }
    fn update(&mut self, center: crate::ModelPoint, point: crate::ModelPoint) -> f32 {
        let (x, y) = (f64::from(point.x - center.x), f64::from(point.y - center.y));
        if x.hypot(y) > 1e-6 {
            let angle = y.atan2(x);
            let delta = angle - self.previous;
            self.radians += delta.sin().atan2(delta.cos());
            self.previous = angle;
        }
        self.radians as f32
    }
}
impl ControlGesture {
    pub fn new(press: Press, target: HitTarget) -> Self {
        let modifiers = TransformConstraints::new(press.shift, press.alt);
        let operation = if press.adjust_frame {
            ControlOperation::WarpFrame(WarpFrameDrag { edit: None })
        } else {
            ControlOperation::Edit(None)
        };
        Self {
            press,
            target,
            modifiers,
            operation,
            restore_selection: None,
        }
    }
    pub fn with_temporary_selection(
        mut self,
        components: Vec<ComponentRef>,
        weights: std::collections::HashMap<ComponentRef, f32>,
    ) -> Self {
        self.restore_selection = Some((components, weights));
        self
    }
    fn restore_selection(
        &self,
        components: &mut Vec<ComponentRef>,
        weights: &mut std::collections::HashMap<ComponentRef, f32>,
    ) {
        if let Some((original_components, original_weights)) = &self.restore_selection {
            components.clone_from(original_components);
            weights.clone_from(original_weights);
        }
    }
    pub fn set_modifiers(&mut self, shift: bool, alt: bool) -> bool {
        let modifiers = TransformConstraints::new(shift, alt);
        if modifiers == self.modifiers {
            return false;
        }
        if modifiers.shift != self.modifiers.shift
            && let Some(edit) = self.operation.edit_mut()
        {
            edit.axis = None;
        }
        self.modifiers = modifiers;
        true
    }
    pub fn editing(&self) -> bool {
        match &self.operation {
            ControlOperation::Edit(edit) => edit.is_some(),
            ControlOperation::WarpFrame(_) => false,
        }
    }
    pub(super) fn hints(&self) -> &'static [InteractionHint] {
        HINTS
    }
    pub(super) fn original_frame(&self) -> Option<(&crate::ObjectRef, crate::WarpFrameInfo)> {
        let HitTarget::DeformerHandle(object, _) = &self.target else {
            return None;
        };
        let (_, gizmo) = self
            .press
            .warp_selection
            .as_ref()?
            .items
            .iter()
            .find(|(o, _)| o == object)?;
        Some((
            object,
            crate::WarpFrameInfo {
                frame: crate::WarpFrame::from_gizmo(gizmo, self.press.transform),
                visible: true,
                adjusting: self.press.adjust_frame,
            },
        ))
    }
    pub(super) fn frame_preview(&self) -> Option<(&crate::ObjectRef, crate::WarpFrameInfo)> {
        let (object, mut info) = self.original_frame()?;
        let change = self.operation.edit()?.last?;
        info.frame = info.frame.transformed(change);
        Some((object, info))
    }
    pub fn accepts_frame(&self, version: FrameVersion) -> bool {
        let origin = self.press.version;
        self.editing()
            && version.binding.document == origin.binding.document
            && version.scene > origin.scene
            && (version.binding.viewport != origin.binding.viewport
                || (version.viewport == origin.viewport && version.request > origin.request))
    }
    pub fn update(
        &mut self,
        document: &mut Document,
        _components: &[ComponentRef],
    ) -> Result<bool> {
        let point = self.press.current;
        ensure!(
            point.x.is_finite() && point.y.is_finite(),
            "Invalid pointer position"
        );
        let frame_only = matches!(self.operation, ControlOperation::WarpFrame(_));
        let press = &self.press;
        let constraints = self.modifiers;
        let components = &press.components;
        let target = &self.target;
        let local_frame = matches!(target, HitTarget::DeformerHandle(object, _)
            if press.warp_selection.as_ref().is_some_and(|s| s.local && s.items.iter().any(|(o,_)|o==object)));
        if self.operation.edit().is_none() && crate::picking::distance2(press.point, point) < 9. {
            return Ok(false);
        }
        if self.operation.edit().is_none() {
            let edits = if frame_only {
                Vec::new()
            } else {
                document.ensure_editable(&document.context().selections)?;
                let generic = press.warp_selection.as_ref().filter(|s| {
                    !s.objects.is_empty() && s.items.iter().any(|(o, _)| o == target.object())
                });
                let mut targets = if matches!(target, HitTarget::DeformerHandle(..)) {
                    generic
                        .map(|s| s.objects.clone())
                        .unwrap_or_else(|| vec![target.object().clone()])
                } else {
                    vec![target.object().clone()]
                };
                if local_frame {
                    targets.retain(|o| components.iter().any(|c| c.object == *o));
                }
                if matches!(target, HitTarget::Component(_)) || local_frame {
                    for c in components {
                        if press.scene.in_isolation_scope(&c.object) && !targets.contains(&c.object)
                        {
                            targets.push(c.object.clone());
                        }
                    }
                }
                let (mut edits, sampled) = ControlEdit::prepare_targets(
                    document,
                    &press.scene,
                    &targets,
                    press.original_points,
                )?;
                ensure!(
                    !press.keep_children
                        || !edits.iter().any(|edit| edit.is_deformer())
                        || edits.iter().all(|edit| edit.is_deformer()),
                    "Keep children requires a selection of deformer controls"
                );
                for target in &mut edits {
                    target.point_weights = press
                        .weights
                        .iter()
                        .filter(|(component, _)| component.object == target.object)
                        .map(|(component, weight)| (component.id, *weight))
                        .collect();
                    if press.keep_children && (target.is_deformer()) {
                        target.keep_deformer_children(document)?;
                    }
                }
                document.begin_sampled_control_edit(&edits, sampled)?;
                edits
            };
            let edit = Some(ActiveEdit {
                edits,
                last: None,
                constrained: None,
                rotation: match target {
                    HitTarget::DeformerHandle(object, crate::DeformerHandle::Rotate) => {
                        let gizmo = press
                            .scene
                            .object_gizmo(object, press.transform, press.warp_selection.as_ref())
                            .unwrap();
                        Some(RotationDrag::new(
                            press.transform.to_model(gizmo.center),
                            press.transform.to_model(press.point),
                        ))
                    }
                    _ => None,
                },
                axis: None,
            });
            self.operation = if frame_only {
                ControlOperation::WarpFrame(WarpFrameDrag { edit })
            } else {
                ControlOperation::Edit(edit)
            };
        }
        let edit = self
            .operation
            .edit_mut()
            .expect("control operation initialized");
        if edit.axis.is_none()
            && (matches!(target, HitTarget::Component(_))
                || matches!(
                    target,
                    HitTarget::DeformerHandle(_, crate::DeformerHandle::Move)
                ))
        {
            edit.axis = constraints.translation_axis(press.point, point);
        }
        let edits = &edit.edits;
        let start = press.transform.to_model(press.point);
        let constrained_point = edit
            .axis
            .map_or(point, |axis| axis.constrain(press.point, point));
        let end = press.transform.to_model(constrained_point);
        let delta = crate::ModelVector {
            x: end.x - start.x,
            y: end.y - start.y,
        };
        let change = match target {
            HitTarget::DeformerHandle(object, handle) => {
                use crate::DeformerHandle as H;
                let gizmo = press
                    .scene
                    .object_gizmo(object, press.transform, press.warp_selection.as_ref())
                    .unwrap();
                let scope = if local_frame {
                    ControlScope::Selected
                } else {
                    ControlScope::Whole
                };
                match handle {
                    H::Move if local_frame => ControlChange::Transform {
                        scope,
                        pivot: press.transform.to_model(gizmo.center),
                        scale: [1.; 2],
                        radians: 0.,
                        axes: -gizmo.frame_angle,
                        translation: delta,
                    },
                    H::Move => ControlChange::MoveAll(delta),
                    H::Rotate => ControlChange::Transform {
                        scope,
                        pivot: press.transform.to_model(gizmo.center),
                        scale: [1.; 2],
                        axes: -gizmo.frame_angle,
                        radians: edit
                            .rotation
                            .as_mut()
                            .unwrap()
                            .update(press.transform.to_model(gizmo.center), end),
                        translation: crate::ModelVector::default(),
                    },
                    H::Scale(index) => {
                        let (_, opposite) = gizmo.scale_anchor(*index);
                        let anchor = if constraints.alt {
                            gizmo.center
                        } else {
                            opposite
                        };
                        let ratio = |d: f32, span: f32| {
                            if span.abs() < 1e-5 {
                                1.
                            } else {
                                (1. + d / span).max(0.001)
                            }
                        };
                        let (sin, cos) = gizmo.frame_angle.sin_cos();
                        let (dx, dy) = (point.x - press.point.x, point.y - press.point.y);
                        let [span_x, span_y] = gizmo.scale_span(*index, constraints.alt);
                        let sx = ratio(dx * cos + dy * sin, span_x);
                        let sy = ratio(-dx * sin + dy * cos, span_y);
                        let scale = if constraints.shift && index % 2 == 0 {
                            let s = if (sx - 1.).abs() > (sy - 1.).abs() {
                                sx
                            } else {
                                sy
                            };
                            [s, s]
                        } else {
                            [sx, sy]
                        };
                        ControlChange::Transform {
                            scope,
                            translation: crate::ModelVector::default(),
                            pivot: press.transform.to_model(anchor),
                            scale,
                            radians: 0.,
                            axes: -gizmo.frame_angle,
                        }
                    }
                }
            }
            _ => ControlChange::Translate(delta),
        };
        let change = constraints.apply(change);
        if edit.last == Some(change) {
            edit.constrained = None;
            return Ok(false);
        }
        if frame_only {
            let gizmo = press
                .warp_selection
                .as_ref()
                .and_then(|g| g.items.iter().find(|(o, _)| o == self.target.object()))
                .map(|(_, g)| g)
                .unwrap();
            ensure!(
                crate::WarpFrame::from_gizmo(gizmo, press.transform)
                    .transformed(change)
                    .valid(),
                "Warp frame exceeds the finite canvas range"
            );
            edit.last = Some(change);
            return Ok(false);
        }
        if let Err(error) = document.preview_control_edit(edits, components, change) {
            if edit.last.is_none() || !error.is::<crate::mesh_edit::PreviewConstraint>() {
                return Err(error);
            }
            edit.constrained = Some(error.to_string());
            return Ok(false);
        }
        edit.constrained = None;
        edit.last = Some(change);
        Ok(true)
    }
    pub fn finish(
        &mut self,
        document: &mut Document,
        components: &mut Vec<ComponentRef>,
        weights: &mut std::collections::HashMap<ComponentRef, f32>,
    ) -> Result<()> {
        if self.editing() {
            document.finish_edit()?;
        } else if self.operation.edit().is_none()
            && let Some(component) = &self.press.deferred_toggle
        {
            components.retain(|c| c != component);
        }
        self.restore_selection(components, weights);
        self.operation = ControlOperation::Edit(None);
        Ok(())
    }
    pub fn cancel(
        &self,
        document: &mut Document,
        components: &mut Vec<ComponentRef>,
        weights: &mut std::collections::HashMap<ComponentRef, f32>,
    ) -> bool {
        self.restore_selection(components, weights);
        if !self.editing() {
            return false;
        }
        document.cancel_edit();
        true
    }
    pub fn overlay(&self, out: &mut OverlaySnapshot) {
        if let Some(reason) = self.operation.edit().and_then(|e| e.constrained.as_ref()) {
            out.feedback.interaction_label = Some(reason.clone());
            return;
        }
        out.feedback.interaction_label =
            self.operation
                .edit()
                .and_then(|edit| edit.last)
                .map(|change| match change {
                    ControlChange::Translate(d) | ControlChange::MoveAll(d) => {
                        format!("ΔX {:.2}  ΔY {:.2}", d.x, d.y)
                    }
                    ControlChange::Transform {
                        scale,
                        radians,
                        translation,
                        ..
                    } if radians == 0.
                        && scale == [1.; 2]
                        && translation != crate::ModelVector::default() =>
                    {
                        format!("ΔX {:.2}  ΔY {:.2}", translation.x, translation.y)
                    }
                    ControlChange::Transform { scale, radians, .. } if radians == 0. => {
                        format!("X {:.1}%  Y {:.1}%", scale[0] * 100., scale[1] * 100.)
                    }
                    ControlChange::Transform { radians, .. } => {
                        format!("{:.1}°", radians.to_degrees())
                    }
                });
        if let Some(label) = &mut out.feedback.interaction_label {
            if let Some(edit) = self.operation.edit() {
                for summary in edit
                    .edits
                    .iter()
                    .filter_map(|e| e.layout_preview.as_deref())
                {
                    label.push_str(" · ");
                    label.push_str(summary);
                }
            }
            if self.press.original_points {
                *label = format!("Original points · {label}");
            }
            if let Some(target) = out
                .feedback
                .target_label
                .as_ref()
                .filter(|_| out.feedback.blend_shape_target)
            {
                *label = format!("{target} · {label}");
            }
        }
    }
}
pub(super) const HINTS: &[InteractionHint] = &[
    InteractionHint::Drag(HintAction::Transform),
    InteractionHint::Command(crate::CommandId::CancelGesture),
];
