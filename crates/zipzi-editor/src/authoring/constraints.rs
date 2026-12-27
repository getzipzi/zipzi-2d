//! Modeling constraint creation and reference picking. Picks stay local until publication.
pub(crate) mod audition;
pub(crate) mod fields;
pub(crate) mod function;
mod icons;
pub(crate) mod management;
pub(crate) mod path;
use super::*;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use zipzi_core::skeleton::*;
use zipzi_editor_core::{
    ConstraintSelectionError, EditingContext, IkControlPosition, SkeletalConstraintPlan,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Solver {
    Ik,
    Transform,
    Path,
    Physics,
    Slider,
    Function,
}

impl Solver {
    fn kind(self) -> ConstraintKind {
        match self {
            Self::Function => unreachable!("Function steps need a library definition"),
            Self::Ik => ConstraintKind::Ik {
                scale_y: Default::default(),
            },
            Self::Path => ConstraintKind::Path {
                position_percent: true,
                spacing: PathSpacing::Length,
                rotation: PathRotation::Tangent,
                offset: 0.,
            },
            Self::Slider => ConstraintKind::Slider {
                source: SliderSource::Manual,
                looping: false,
                additive: false,
            },
            Self::Physics => ConstraintKind::Physics(PhysicsConfig {
                translation: [0.; 2],
                rotate: 1.,
                shear: 0.,
                scale: 0.,
                scale_y: Default::default(),
                limit: 5000.,
                fps: 60.,
                reference_scale: 100.,
            }),
            Self::Transform => ConstraintKind::Transform {
                local_source: false,
                local_target: false,
                additive: false,
                clamp: false,
                offsets: [0.; 6],
                mappings: vec![fields::mapping(
                    TransformProperty::Rotate,
                    TransformProperty::Rotate,
                )],
            },
        }
    }
}

pub(crate) fn constraint_menu(
    menu: PopupMenu,
    owner: WeakEntity<EditorView>,
    context: AuthoringContext,
    selection: Vec<ObjectRef>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let Some(host) = owner.upgrade() else {
        return menu;
    };
    let Some(doc) = host.read(cx).editor.document() else {
        return menu;
    };
    let model = doc.skeletal_document();
    let disabled = model.solver_bone_ids().next().is_none()
        || selection
            .iter()
            .any(|o| o.kind == ObjectKind::Bone && !model.is_solver_bone(&o.id));
    let menu = [Solver::Ik, Solver::Transform, Solver::Path, Solver::Physics]
        .into_iter()
        .fold(menu, |menu, solver| {
            let selection = selection.clone();
            let owner = owner.clone();
            menu.item(
                PopupMenuItem::new(crate::properties::constraint_kind_label(&solver.kind()))
                    .disabled(disabled)
                    .when(solver == Solver::Ik, |item| {
                        item.action(Box::new(crate::actions::RunCommand::new(
                            zipzi_editor_core::CommandId::StartIk,
                        )))
                    })
                    .on_click(move |_, window, cx| {
                        _ = owner.update(cx, |view, cx| {
                            view.start_constraint(context, solver, &selection, window, cx)
                        });
                    }),
            )
        });
    let menu = function::choices(menu, owner.clone(), context, &model, &selection);
    let mut drivers = selection.iter().filter(|o| o.kind == ObjectKind::Bone);
    let driver = drivers
        .next()
        .filter(|d| drivers.next().is_none() && model.is_solver_bone(&d.id))
        .and_then(|d| model.bone(&d.id));
    let mut choices = vec![];
    for id in model.motion_order() {
        let Some(source) = model.motion_source(id) else {
            continue;
        };
        if source.skeletal_binding.is_none() && model.function_applications(id).next().is_none() {
            continue;
        }
        let motion = ObjectRef::new(ObjectKind::Motion, id);
        let name = if source.tracks.standard().next().is_some()
            || model
                .function_applications(id)
                .any(|a| a.target.control_id().is_some())
        {
            format!("{} · {}", source.name, t!("skeletal.slider_rig_only"))
        } else {
            source.name.clone()
        };
        choices.push((name.clone(), vec![motion.clone()]));
        if let Some(driver) = driver {
            choices.push((
                format!("{}  ·  {} ↻", name, driver.name),
                vec![motion, ObjectRef::new(ObjectKind::Bone, &driver.id)],
            ));
        }
    }
    if choices.is_empty() {
        return menu;
    }
    let items = PopupMenu::build(window, cx, |menu, _, _| {
        choices.into_iter().fold(menu, |menu, (title, source)| {
            let owner = owner.clone();
            menu.item(
                PopupMenuItem::new(SharedString::from(title)).on_click(move |_, w, cx| {
                    _ = owner.update(cx, |view, cx| {
                        view.start_constraint(context, Solver::Slider, &source, w, cx)
                    });
                }),
            )
        })
    });
    menu.item(PopupMenuItem::submenu(
        t!("skeletal.constraint_slider"),
        items,
    ))
}

pub(crate) fn add_constraint_submenu(
    menu: PopupMenu,
    owner: WeakEntity<EditorView>,
    context: AuthoringContext,
    selection: Vec<ObjectRef>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let items = PopupMenu::build(window, cx, |menu, w, cx| {
        constraint_menu(menu, owner, context, selection, w, cx)
    });
    menu.item(PopupMenuItem::submenu(t!("skeletal.add_constraint"), items))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Bones,
    Target,
    Ready,
}

pub(crate) struct ConstraintDraft {
    context: AuthoringContext,
    pose_revision: u64,
    record: RigConstraint,
    creating: bool,
    step: Step,
    control: Option<IkControlPosition>,
    new_slot: Option<(String, String, String)>,
    sketch: Option<zipzi_editor_core::PathSketch>,
    hover: Option<ObjectRef>,
    preview: Option<SkeletalConstraintPlan>,
    error: Option<String>,
}

impl ConstraintDraft {
    fn existing(context: AuthoringContext, record: RigConstraint, pose_revision: u64) -> Self {
        Self {
            context,
            record,
            pose_revision,
            creating: false,
            step: Step::Ready,
            new_slot: None,
            sketch: None,
            hover: None,
            control: None,
            preview: None,
            error: None,
        }
    }
    pub(crate) fn overlay(
        &self,
        doc: &zipzi_editor_core::Document,
        frame: &zipzi_editor_core::CanvasFrame,
    ) -> zipzi_editor_core::OverlaySnapshot {
        let mut overlay = doc.constraint_overlay(
            frame,
            self.preview.as_ref(),
            &self.record,
            self.hover.as_ref(),
        );
        if matches!(self.record.kind, ConstraintKind::Path { .. }) {
            let t = frame.transform;
            for p in frame.constraint_paths().filter(|p| {
                self.step == Step::Target
                    || (self.preview.is_none() && p.slot == self.record.target)
            }) {
                p.draw(t, &mut overlay);
            }
        }
        if self.step == Step::Ready && self.sketch.is_none() {
            return overlay;
        }
        if let Some(sketch) = &self.sketch {
            sketch.overlay(frame, &mut overlay);
        }
        if let Some(object) = &self.hover {
            if let Some(path) = frame.constraint_paths().find(|p| p.member == object.id) {
                let mut highlight = zipzi_editor_core::OverlaySnapshot::default();
                path.draw(frame.transform, &mut highlight);
                overlay.hover_lines.append(&mut highlight.accent_lines);
            }
            overlay.feedback.hovered_object_label =
                Some(doc.object_index().name(object).to_owned());
        }
        overlay
    }
    pub(crate) fn hint(&self) -> Option<String> {
        let instruction = match (&self.sketch, self.step) {
            (Some(s), _) if s.drawing() => "skeletal.draw_path_hint",
            (Some(_), _) => "skeletal.edit_path_hint",
            (_, Step::Bones) => "skeletal.pick_bones",
            (_, Step::Target) => match self.record.kind {
                ConstraintKind::Path { .. } => "skeletal.pick_slot",
                ConstraintKind::Transform { .. } => "skeletal.pick_source",
                _ => "skeletal.pick_ik",
            },
            (_, Step::Ready) => return None,
        };
        let hint = t!(instruction);
        Some(match &self.error {
            Some(error) if error != hint.as_ref() => format!("{error} · {hint}"),
            _ => hint.into_owned(),
        })
    }
    pub(crate) fn sketching(&self) -> bool {
        self.sketch.is_some()
    }
    pub(crate) fn needs_path_slot(&self, doc: &zipzi_editor_core::Document) -> bool {
        self.step == Step::Target
            && matches!(self.record.kind, ConstraintKind::Path { .. })
            && doc.skeletal_document().slot_order().is_empty()
    }
    pub(crate) fn drawing_path(&self) -> bool {
        self.sketch.as_ref().is_some_and(|s| s.drawing())
    }
    pub(crate) fn canvas_picks(
        &self,
        editor: &zipzi_editor_core::Editor,
        frame: &zipzi_editor_core::CanvasFrame,
        point: zipzi_editor_core::ViewportPoint,
        extend: bool,
    ) -> Vec<ObjectRef> {
        if !extend
            && self.step == Step::Target
            && matches!(self.record.kind, ConstraintKind::Path { .. })
        {
            let p = frame.transform.to_model(point);
            let doc = editor.document().unwrap();
            let states = doc.object_state_index();
            let mut hits: Vec<_> = frame
                .constraint_paths()
                .filter_map(|path| {
                    let object = ObjectRef::new(ObjectKind::ControlShape, &path.member);
                    let distance =
                        path.nearest([p.x.into(), p.y.into()]).0 * f64::from(frame.transform.scale);
                    (states.state(&object).visible()
                        && !states.is_locked(&object)
                        && distance <= 8.)
                        .then_some((distance, object))
                })
                .collect();
            hits.sort_by(|a, b| a.0.total_cmp(&b.0));
            return hits.into_iter().map(|(_, o)| o).collect();
        }
        editor.constraint_pick_objects(point, frame.version)
    }
    #[cfg(test)]
    pub(crate) fn preview(&self) -> &SkeletalConstraintPlan {
        self.preview.as_ref().unwrap()
    }
    pub(crate) fn id(&self) -> &str {
        &self.record.id
    }

    pub(crate) fn highlighted_objects(&self) -> Vec<ObjectRef> {
        let mut objects: Vec<_> = self
            .record
            .bones
            .iter()
            .map(|id| ObjectRef::new(ObjectKind::Bone, id))
            .collect();
        if !self.record.target.is_empty() && self.control.is_none() {
            let kind = if matches!(self.record.kind, ConstraintKind::Slider { .. }) {
                ObjectKind::Motion
            } else if matches!(self.record.kind, ConstraintKind::Path { .. }) {
                ObjectKind::Slot
            } else {
                ObjectKind::Bone
            };
            objects.push(ObjectRef::new(kind, &self.record.target));
        }
        objects
    }

    fn validate_bones(&mut self, doc: &zipzi_editor_core::Document) -> anyhow::Result<()> {
        doc.validate_constraint_chain(&mut self.record)
            .map_err(constraint_selection_error)
    }

    fn prepare(&mut self, doc: &zipzi_editor_core::Document) -> anyhow::Result<()> {
        self.preview = None;
        self.validate_bones(doc)?;
        if matches!(self.record.kind, ConstraintKind::Physics(_)) {
            self.record.target = self.record.bones[0].clone();
        } else if self.record.target.is_empty() {
            self.step = Step::Target;
            return Ok(());
        }
        if !matches!(self.record.kind, ConstraintKind::Physics(_)) {
            self.step = Step::Target;
        }
        if matches!(self.record.kind, ConstraintKind::Ik { .. }) && self.control.is_none() {
            doc.validate_ik_target(&self.record)
                .map_err(constraint_selection_error)?;
        }
        let mut changes = Vec::new();
        if let Some((id, bone, placeholder)) = &self.new_slot
            && id == &self.record.target
        {
            changes.push(zipzi_sdk::RigEdit::single_slot(
                id.clone(),
                bone.clone(),
                format!("{} slot", self.record.name),
                placeholder.clone(),
            ));
        }
        let plan = doc.plan_skeletal_constraint(
            self.record.clone(),
            self.control,
            self.creating,
            changes,
        )?;
        self.preview = Some(plan);
        self.step = Step::Ready;
        Ok(())
    }
}

fn constraint_selection_error(error: ConstraintSelectionError) -> anyhow::Error {
    use ConstraintSelectionError::*;
    let key = match error {
        NoBones => "skeletal.pick_bones",
        LockedBone => "skeletal.locked_pick",
        RestrictedBone => "skeletal.restricted_bone_pick",
        PhysicsBoneCount => "skeletal.one_bone",
        IkChain => "skeletal.ik_chain",
        IkTargetCycle => "skeletal.target_cycle",
    };
    anyhow::anyhow!("{}", t!(key))
}

impl EditorView {
    pub(crate) fn constraint_draft(&self) -> Option<&ConstraintDraft> {
        self.authoring.constraint_draft.as_ref().filter(|d| {
            AuthoringContext::capture(&self.editor) == Some(d.context)
                && self
                    .editor
                    .document()
                    .is_some_and(|doc| doc.preview_revision() == d.pose_revision)
                && self.editor.editing_context() == Some(EditingContext::Modeling)
        })
    }

    pub(crate) fn constraint_artwork(&self) -> Option<std::sync::Arc<zipzi_core::DrawableFrame>> {
        if let Some(a) = self.audition_active() {
            return Some(a.pose.artwork.clone());
        }
        if let Some(d) = self.constraint_draft() {
            return d.preview.as_ref().map(|p| p.artwork.clone());
        }
        self.authoring
            .constraint_order
            .as_ref()
            .filter(|p| AuthoringContext::capture(&self.editor) == Some(p.context))
            .map(|p| p.plan.artwork.clone())
    }
    pub(super) fn refresh_constraint_canvas(&mut self, cx: &mut Context<Self>) {
        if self.presentation.requests.is_some() {
            self.request_preview_for_input(gpui_kit::frame_trace::current_input());
        }
        self.notify_canvas(cx);
    }
    fn notify_constraint_draft(&mut self, cx: &mut Context<Self>) {
        if let Some(dock) = &self.dock {
            App::notify(cx, dock.properties.entity_id());
            App::notify(cx, dock.bone_tree.entity_id());
        }
        self.refresh_constraint_canvas(cx);
    }

    pub(crate) fn hover_constraint(&mut self, object: Option<ObjectRef>, cx: &mut Context<Self>) {
        let object = object.filter(|o| {
            self.constraint_draft().is_some_and(|d| {
                d.step != Step::Ready
                    && (o.kind == ObjectKind::Bone
                        || (d.step == Step::Target
                            && matches!(d.record.kind, ConstraintKind::Path { .. })
                            && o.kind == ObjectKind::ControlShape))
            }) && self.editor.document().is_some_and(|d| {
                !d.object_state_index().is_locked(o)
                    && (o.kind != ObjectKind::Bone || d.skeletal_document().is_solver_bone(&o.id))
            })
        });
        if let Some(d) = &mut self.authoring.constraint_draft
            && d.hover != object
        {
            d.hover = object;
            self.notify_canvas(cx);
        }
    }
    fn open_constraint(
        &mut self,
        mut draft: ConstraintDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doc = self.editor.document().unwrap();
        let slider = matches!(draft.record.kind, ConstraintKind::Slider { .. });
        if (slider || !draft.record.bones.is_empty())
            && let Err(error) = draft.prepare(doc)
        {
            if slider || !draft.creating {
                self.set_edit_error(error.to_string(), cx);
                return;
            }
            draft.error = Some(error.to_string());
            draft.record.bones.clear();
            draft.step = Step::Bones;
        }
        self.authoring.constraint_draft = Some(draft);
        if self
            .constraint_draft()
            .is_some_and(|d| d.creating && d.preview.is_some())
        {
            self.publish_ready_constraint(window, cx);
            return;
        }
        self.notify_constraint_draft(cx);
    }

    pub(crate) fn start_constraint(
        &mut self,
        context: AuthoringContext,
        solver: Solver,
        selection: &[ObjectRef],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.authoring_menu_feedback(context, None, window, cx)
            || self.editor.is_busy()
            || self.editor.editing_context() != Some(EditingContext::Modeling)
            || !self.prepare_property_inputs(context.editing.document, window, cx)
            || AuthoringContext::capture(&self.editor) != Some(context)
        {
            return;
        }
        let doc = self.editor.document().unwrap();
        let mut bones: Vec<_> = selection
            .iter()
            .filter(|o| o.kind == ObjectKind::Bone)
            .map(|o| o.id.clone())
            .collect();
        let mut kind = solver.kind();
        let label = crate::properties::constraint_kind_label(&kind);
        let model = doc.skeletal_document();
        if bones.iter().any(|id| !model.is_solver_bone(id)) {
            self.set_edit_error(t!("skeletal.restricted_bone_pick").into_owned(), cx);
            return;
        }
        if solver == Solver::Path && bones.len() > 1 {
            // Only normalize a single unbranched chain. Independent selections keep click order.
            let selected: std::collections::HashSet<_> = bones.iter().map(String::as_str).collect();
            let mut children = std::collections::HashMap::new();
            let mut roots = Vec::new();
            for id in &bones {
                if let Some(parent) = model
                    .bone(id)
                    .and_then(|b| b.parent_bone())
                    .filter(|id| selected.contains(id))
                {
                    children.insert(parent, id.as_str());
                } else {
                    roots.push(id.as_str());
                }
            }
            if let [root] = roots.as_slice() {
                let chain: Vec<_> =
                    std::iter::successors(Some(*root), |id| children.get(id).copied())
                        .map(str::to_owned)
                        .collect();
                if chain.len() == bones.len() {
                    bones = chain;
                }
            }
        }
        let mut target = String::new();
        if solver == Solver::Slider {
            let Some(motion) = selection
                .iter()
                .find(|o| o.kind == ObjectKind::Motion)
                .and_then(|o| model.motion(&o.id))
            else {
                return;
            };
            target = motion.id.clone();
            if let Some(bone) = bones.pop() {
                kind = ConstraintKind::Slider {
                    source: SliderSource::Bone {
                        bone,
                        property: TransformProperty::Rotate,
                        local: true,
                        from: 0.,
                        to: 0.,
                        scale: f64::from(motion.duration) / 360.,
                        max: Some(360.),
                    },
                    looping: false,
                    additive: false,
                };
            }
            bones.clear();
        }
        let base = bones.last().and_then(|id| model.bone(id)).map_or_else(
            || label.to_string(),
            |bone| format!("{} {}", bone.name, label),
        );
        let name = zipzi_editor_core::unique_name(&base, |candidate| {
            model.skeletal_constraint_order().iter().any(|id| {
                model
                    .skeletal_constraint(id)
                    .is_some_and(|constraint| constraint.name == candidate)
            })
        });
        let record = RigConstraint {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            bones,
            kind,
            target,
            setup: Default::default(),
            globals: vec![],
            skin_required: false,
            legacy_spine_42: false,
        };
        if doc.has_pending_edit() {
            return;
        }
        self.open_constraint(
            ConstraintDraft {
                context,
                record,
                pose_revision: doc.preview_revision(),
                creating: true,
                step: Step::Bones,
                new_slot: None,
                sketch: None,
                hover: None,
                control: None,
                preview: None,
                error: None,
            },
            window,
            cx,
        );
    }

    fn start_path_edit(
        &mut self,
        context: AuthoringContext,
        object: &ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.authoring_menu_feedback(context, None, window, cx)
            || self.editor.editing_context() != Some(EditingContext::Modeling)
            || self.editor.is_busy()
            || !self.prepare_property_inputs(context.editing.document, window, cx)
            || AuthoringContext::capture(&self.editor) != Some(context)
        {
            return;
        }
        let Some(record) = self
            .editor
            .document()
            .unwrap()
            .skeletal_document()
            .skeletal_constraint(&object.id)
            .cloned()
        else {
            return;
        };
        self.open_constraint(
            ConstraintDraft::existing(
                context,
                record,
                self.editor.document().unwrap().preview_revision(),
            ),
            window,
            cx,
        );
    }

    fn update_constraint(
        &mut self,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut ConstraintDraft, &zipzi_editor_core::Document) -> anyhow::Result<()>,
    ) {
        if self.constraint_draft().is_none() {
            return;
        }
        let draft = self.authoring.constraint_draft.as_mut().unwrap();
        draft.error = apply(draft, self.editor.document().unwrap())
            .err()
            .map(|e| e.to_string());
        self.notify_constraint_draft(cx);
    }

    pub(crate) fn pick_constraint_object(
        &mut self,
        object: Option<&ObjectRef>,
        point: Option<[f64; 2]>,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self
            .constraint_draft()
            .filter(|d| d.step != Step::Ready && !d.sketching())
        else {
            return;
        };
        let id = draft.record.id.clone();
        let draw = matches!(draft.record.kind, ConstraintKind::Path { .. })
            && extend
            && object.is_some_and(|o| o.kind == ObjectKind::Slot);
        self.update_constraint(cx, |d, doc| {
            let picking_bone = d.step == Step::Bones
                || (extend && object.is_some_and(|o| o.kind == ObjectKind::Bone));
            if let Some(object) =
                object.filter(|o| !picking_bone || !d.record.bones.contains(&o.id))
            {
                if object.kind == ObjectKind::Bone {
                    let model = doc.skeletal_document();
                    if let Some(warp) = model.restricting_warp(&object.id) {
                        anyhow::bail!(
                            "{}",
                            t!("skeletal.restricted_bone_reason", name = warp.name.as_str())
                        );
                    }
                }
                anyhow::ensure!(
                    !doc.object_state_index().is_locked(object),
                    "{}",
                    t!("skeletal.locked_pick")
                );
            }
            if picking_bone {
                let object = object
                    .filter(|o| o.kind == ObjectKind::Bone)
                    .ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.pick_bones")))?;
                let previous = d.record.bones.clone();
                if let Some(i) = d.record.bones.iter().position(|id| id == &object.id) {
                    d.record.bones.remove(i);
                } else {
                    d.record.bones.push(object.id.clone());
                }
                if d.record.bones.is_empty() {
                    d.step = Step::Bones;
                    return Ok(());
                }
                if let Err(error) = d.prepare(doc) {
                    d.record.bones = previous;
                    return Err(error);
                }
                return Ok(());
            }
            let ik = matches!(d.record.kind, ConstraintKind::Ik { .. });
            let control = if ik
                && object.is_some_and(|o| {
                    o.kind == ObjectKind::Bone && d.record.bones.last() == Some(&o.id)
                }) {
                Some(IkControlPosition::ChainTip)
            } else if ik && object.is_none() {
                point.map(IkControlPosition::Model)
            } else {
                None
            };
            let id = if control.is_some() {
                uuid::Uuid::new_v4().to_string()
            } else if matches!(d.record.kind, ConstraintKind::Path { .. }) {
                let model = doc.skeletal_document();
                let o = object.ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.pick_slot")))?;
                match o.kind {
                    ObjectKind::Slot => Some(o.id.clone()),
                    ObjectKind::ControlShape
                        if model.control_shape(&o.id).is_some_and(|shape| {
                            matches!(shape.kind, ControlKind::Path { .. })
                        }) =>
                    {
                        model.slot_member(&o.id).map(|(slot, _)| slot.id.clone())
                    }
                    _ => None,
                }
                .ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.pick_slot")))?
            } else {
                object
                    .filter(|o| o.kind == ObjectKind::Bone)
                    .ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.pick_target")))?
                    .id
                    .clone()
            };
            let old_id = std::mem::replace(&mut d.record.target, id);
            let old_control = std::mem::replace(&mut d.control, control);
            if let Err(err) = d.prepare(doc) {
                d.record.target = old_id;
                d.control = old_control;
                return Err(err);
            }
            Ok(())
        });
        if self
            .constraint_draft()
            .is_some_and(|d| d.step == Step::Ready && !d.sketching() && d.error.is_none())
        {
            if draw {
                self.start_path_sketch(true, cx);
            } else {
                // The tree or viewport still owns its pointer handler during this callback.
                cx.defer_in(window, move |v, w, cx| {
                    if v.constraint_draft().is_some_and(|d| d.id() == id) {
                        v.publish_ready_constraint(w, cx);
                    }
                });
            }
        }
    }

    pub(crate) fn finish_constraint_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.constraint_draft().is_some_and(|d| d.sketching()) {
            return;
        }
        self.update_constraint(cx, |d, doc| {
            d.sketch
                .as_mut()
                .unwrap()
                .update_preview(
                    d.preview
                        .as_mut()
                        .expect("sketch owns a constraint preview"),
                    doc,
                )
                .map_err(path::localized_path_error)?;
            d.sketch = None;
            Ok(())
        });
        self.publish_ready_constraint(window, cx);
    }

    fn publish_ready_constraint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self
            .constraint_draft()
            .filter(|d| d.step == Step::Ready && !d.sketching() && d.error.is_none())
        else {
            return;
        };
        let Some(preview) = d.preview.clone() else {
            return;
        };
        let context = d.context;
        let result = self.execute_authoring(context, window, cx, |editor, doc| {
            editor.publish_skeletal_constraint(doc, &preview)
        });
        match result {
            Ok(result) => {
                self.authoring.constraint_draft = None;
                if let Some(object) = result.suggested_selection.first() {
                    let result = self.show_object_properties(
                        context.editing.document,
                        object.clone(),
                        window,
                        cx,
                    );
                    self.complete_edit(result, cx);
                }
            }
            Err(e) => {
                self.authoring.constraint_draft = None;
                self.set_edit_error(e.to_string(), cx);
            }
        }
        self.notify_constraint_draft(cx);
    }

    pub(crate) fn cancel_constraint(&mut self, cx: &mut Context<Self>) {
        self.authoring.constraint_draft = None;
        self.notify_constraint_draft(cx);
    }
}
