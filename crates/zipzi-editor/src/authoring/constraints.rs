//! Modeling constraint creation and reference picking. Picks stay local until publication.
pub(crate) mod audition;
pub(crate) mod fields;
mod form;
pub(crate) mod management;
mod mapping;
pub(crate) mod path;
use super::*;
pub(crate) use form::draft_form;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use zipzi_core::skeleton::*;
use zipzi_editor_core::{EditingContext, IkControlPosition, PanelKind, SkeletalConstraintPlan};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Solver {
    Ik,
    Transform,
    Path,
    Physics,
}

impl Solver {
    fn kind(self) -> ConstraintKind {
        match self {
            Self::Ik => ConstraintKind::Ik {
                scale_y: Default::default(),
            },
            Self::Path => ConstraintKind::Path {
                position_percent: true,
                spacing: PathSpacing::Length,
                rotation: PathRotation::Tangent,
                offset: 0.,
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
                mappings: vec![TransformMapping {
                    from: TransformProperty::Rotate,
                    to: TransformProperty::Rotate,
                    origin: 0.,
                    offset: 0.,
                    scale: 1.,
                    max: 100.,
                }],
            },
        }
    }
}

pub(crate) fn constraint_menu(
    menu: PopupMenu,
    owner: WeakEntity<EditorView>,
    context: AuthoringContext,
    selection: Vec<ObjectRef>,
) -> PopupMenu {
    [Solver::Ik, Solver::Transform, Solver::Path, Solver::Physics]
        .into_iter()
        .fold(menu, |menu, solver| {
            let selection = selection.clone();
            let owner = owner.clone();
            menu.item(
                PopupMenuItem::new(crate::properties::constraint_kind_label(&solver.kind()))
                    .on_click(move |_, window, cx| {
                        _ = owner.update(cx, |view, cx| {
                            view.start_constraint(context, solver, &selection, window, cx)
                        });
                    }),
            )
        })
}

pub(crate) fn add_constraint_submenu(
    menu: PopupMenu,
    owner: WeakEntity<EditorView>,
    context: AuthoringContext,
    selection: Vec<ObjectRef>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let items = PopupMenu::build(window, cx, |menu, _, _| {
        constraint_menu(menu, owner, context, selection)
    });
    menu.item(PopupMenuItem::submenu(t!("skeletal.add_constraint"), items))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Bones,
    Target,
    Review,
}

pub(crate) struct ConstraintDraft {
    context: AuthoringContext,
    pose_revision: u64,
    record: RigConstraint,
    creating: bool,
    step: Step,
    control: Option<IkControlPosition>,
    new_slot: Option<(String, String, String)>,
    path_edits: Vec<zipzi_sdk::RigEdit>,
    sketch: Option<path::Sketch>,
    hover: Option<ObjectRef>,
    prior_bones: Option<Vec<String>>,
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
            step: Step::Review,
            prior_bones: None,
            new_slot: None,
            path_edits: vec![],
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
        overlay.constraint_hint = Some(
            t!(if self.sketch.is_some() {
                "skeletal.draw_path_hint"
            } else {
                match self.step {
                    Step::Bones => "skeletal.pick_bones",
                    Step::Target => match self.record.kind {
                        ConstraintKind::Path { .. } => "skeletal.pick_slot",
                        ConstraintKind::Transform { .. } => "skeletal.pick_source",
                        _ => "skeletal.pick_ik",
                    },
                    Step::Review => "skeletal.apply_constraint",
                }
            })
            .into_owned(),
        );
        if let Some(sketch) = &self.sketch {
            sketch.overlay(frame, &mut overlay);
        }
        if let Some(object) = &self.hover {
            if let Some(path) = frame.constraint_paths().find(|p| p.member == object.id) {
                let mut highlight = zipzi_editor_core::OverlaySnapshot::default();
                path.draw(frame.transform, &mut highlight);
                overlay.hover_lines.extend(highlight.accent_lines);
            }
            overlay.hovered_object_label = Some(doc.object_index().name(object).to_owned());
        }
        overlay
    }
    pub(crate) fn sketching(&self) -> bool {
        self.sketch.is_some()
    }
    pub(crate) fn canvas_picks(
        &self,
        editor: &zipzi_editor_core::Editor,
        frame: &zipzi_editor_core::CanvasFrame,
        point: zipzi_editor_core::ViewportPoint,
    ) -> Vec<ObjectRef> {
        if self.step == Step::Target && matches!(self.record.kind, ConstraintKind::Path { .. }) {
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
            let kind = if matches!(self.record.kind, ConstraintKind::Path { .. }) {
                ObjectKind::Slot
            } else {
                ObjectKind::Bone
            };
            objects.push(ObjectRef::new(kind, &self.record.target));
        }
        objects
    }

    fn validate_bones(&mut self, doc: &zipzi_editor_core::Document) -> anyhow::Result<()> {
        let model = doc.skeletal_document();
        let bones = &mut self.record.bones;
        anyhow::ensure!(!bones.is_empty(), "{}", t!("skeletal.pick_bones"));
        let states = doc.object_state_index();
        anyhow::ensure!(
            bones
                .iter()
                .all(|id| !states.is_locked(&ObjectRef::new(ObjectKind::Bone, id))),
            "{}",
            t!("skeletal.locked_pick")
        );
        if matches!(self.record.kind, ConstraintKind::Physics(_)) {
            anyhow::ensure!(bones.len() == 1, "{}", t!("skeletal.one_bone"));
        }
        if matches!(self.record.kind, ConstraintKind::Ik { .. }) && bones.len() > 1 {
            let parent = |id: &str| model.bone(id).and_then(|bone| bone.parent_id.as_deref());
            anyhow::ensure!(bones.len() == 2, "{}", t!("skeletal.ik_chain"));
            if parent(&bones[0]) == Some(&bones[1]) {
                bones.reverse();
            }
            anyhow::ensure!(
                parent(&bones[1]) == Some(&bones[0]),
                "{}",
                t!("skeletal.ik_chain")
            );
        }
        Ok(())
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
            let model = doc.skeletal_document();
            let mut id = Some(self.record.target.as_str());
            while let Some(candidate) = id {
                anyhow::ensure!(
                    !self.record.bones.iter().any(|bone| bone == candidate),
                    "{}",
                    t!("skeletal.target_cycle")
                );
                id = model.bone(candidate).and_then(|b| b.parent_id.as_deref());
            }
        }
        let mut changes = Vec::new();
        if let Some((id, bone, placeholder)) = &self.new_slot
            && id == &self.record.target
        {
            changes.push(zipzi_sdk::RigEdit::CreateSlot {
                id: id.clone(),
                bone: bone.clone(),
                name: format!("{} slot", self.record.name),
                placeholder: placeholder.clone(),
            });
        }
        changes.extend(self.path_edits.iter().cloned());
        let plan = doc.plan_skeletal_constraint(
            self.record.clone(),
            self.control,
            self.creating,
            changes,
        )?;
        self.preview = Some(plan);
        self.step = Step::Review;
        Ok(())
    }
}

impl EditorView {
    pub(crate) fn constraint_draft(&self) -> Option<&ConstraintDraft> {
        self.constraint_draft.as_ref().filter(|d| {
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
        self.constraint_order
            .as_ref()
            .filter(|p| AuthoringContext::capture(&self.editor) == Some(p.context))
            .map(|p| p.plan.artwork.clone())
    }
    pub(super) fn refresh_constraint_canvas(&mut self, cx: &mut Context<Self>) {
        if self.requests.is_some() {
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
                d.step != Step::Review
                    && (o.kind == ObjectKind::Bone
                        || (d.step == Step::Target
                            && matches!(d.record.kind, ConstraintKind::Path { .. })
                            && o.kind == ObjectKind::ControlShape))
            }) && self
                .editor
                .document()
                .is_some_and(|d| !d.object_state_index().is_locked(o))
        });
        if let Some(d) = &mut self.constraint_draft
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
        if !draft.record.bones.is_empty() {
            draft.error = draft.prepare(doc).err().map(|e| e.to_string());
        }
        self.constraint_draft = Some(draft);
        if let Some(dock) = &self.dock {
            dock.show(PanelKind::Properties, None, window, cx);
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
        let kind = solver.kind();
        let label = crate::properties::constraint_kind_label(&kind);
        let model = doc.skeletal_document();
        if solver == Solver::Path && bones.len() > 1 {
            // Only normalize a single unbranched chain. Independent selections keep click order.
            let selected: std::collections::HashSet<_> = bones.iter().map(String::as_str).collect();
            let mut children = std::collections::HashMap::new();
            let mut roots = Vec::new();
            for id in &bones {
                if let Some(parent) = model
                    .bone(id)
                    .and_then(|b| b.parent_id.as_deref())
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
        let base = bones.last().and_then(|id| model.bone(id)).map_or_else(
            || label.to_string(),
            |bone| format!("{} {}", bone.name, label),
        );
        let name = (1..)
            .map(|n| {
                if n == 1 {
                    base.clone()
                } else {
                    format!("{base} {n}")
                }
            })
            .find(|s| {
                !model
                    .skeletal_constraint_order()
                    .iter()
                    .any(|id| model.skeletal_constraint(id).is_some_and(|c| &c.name == s))
            })
            .unwrap();
        let record = RigConstraint {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            bones,
            kind,
            target: String::new(),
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
                prior_bones: None,
                new_slot: None,
                path_edits: vec![],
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
        let draft = self.constraint_draft.as_mut().unwrap();
        draft.error = apply(draft, self.editor.document().unwrap())
            .err()
            .map(|e| e.to_string());
        self.notify_constraint_draft(cx);
    }

    pub(crate) fn pick_constraint_object(
        &mut self,
        object: Option<&ObjectRef>,
        point: Option<[f64; 2]>,
        cx: &mut Context<Self>,
    ) {
        self.update_constraint(cx, |d, doc| {
            if d.step == Step::Review {
                return Ok(());
            }
            if let Some(object) =
                object.filter(|o| d.step != Step::Bones || !d.record.bones.contains(&o.id))
            {
                anyhow::ensure!(
                    !doc.object_state_index().is_locked(object),
                    "{}",
                    t!("skeletal.locked_pick")
                );
            }
            if d.step == Step::Bones {
                let object = object
                    .filter(|o| o.kind == ObjectKind::Bone)
                    .ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.pick_bones")))?;
                if let Some(i) = d.record.bones.iter().position(|id| id == &object.id) {
                    d.record.bones.remove(i);
                } else {
                    d.record.bones.push(object.id.clone());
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
            let old_edits = (old_id != d.record.target).then(|| std::mem::take(&mut d.path_edits));
            let old_control = std::mem::replace(&mut d.control, control);
            if let Err(err) = d.prepare(doc) {
                if let Some(edits) = old_edits {
                    d.path_edits = edits;
                }
                d.record.target = old_id;
                d.control = old_control;
                return Err(err);
            }
            Ok(())
        });
    }

    pub(crate) fn constraint_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.constraint_draft() else {
            return;
        };
        if let Some(sketch) = &d.sketch {
            let direct = sketch.direct;
            self.update_constraint(cx, |d, doc| {
                d.path_edits = d.sketch.as_ref().unwrap().edits()?;
                d.prepare(doc)?;
                d.sketch = None;
                Ok(())
            });
            if direct && self.constraint_draft().is_some_and(|d| d.sketch.is_none()) {
                self.constraint_next(window, cx);
            }
            return;
        }
        if d.step == Step::Review {
            let Some(preview) = d.preview.clone() else {
                return;
            };
            let context = d.context;
            let result = self.execute_authoring(context, window, cx, |editor, doc| {
                editor.publish_skeletal_constraint(doc, &preview)
            });
            match result {
                Ok(result) => {
                    self.constraint_draft = None;
                    if let Some(object) = result.suggested_selection.first() {
                        let result = self.inspect_authoring_object(
                            context.editing.document,
                            object.clone(),
                            false,
                            window,
                            cx,
                        );
                        self.complete_edit(result, cx);
                    }
                }
                Err(e) => self.set_edit_error(e.to_string(), cx),
            }
            self.notify_constraint_draft(cx);
        } else if d.step == Step::Bones {
            self.update_constraint(cx, |d, doc| {
                d.prepare(doc)?;
                d.prior_bones = None;
                Ok(())
            });
        }
    }

    pub(crate) fn cancel_constraint(&mut self, cx: &mut Context<Self>) {
        if self.constraint_draft().is_none() {
            return;
        }
        let Some(d) = self.constraint_draft.as_mut() else {
            return;
        };
        if d.sketch.as_ref().is_some_and(|s| s.direct) {
            self.constraint_draft = None;
        } else if let Some(sketch) = d.sketch.take() {
            d.path_edits = sketch.previous;
            d.error = d
                .prepare(self.editor.document().unwrap())
                .err()
                .map(|e| e.to_string());
        } else if let Some(old) = d.prior_bones.take() {
            d.record.bones = old;
            d.error = d
                .prepare(self.editor.document().unwrap())
                .err()
                .map(|e| e.to_string());
        } else {
            self.constraint_draft = None;
        }
        self.notify_constraint_draft(cx);
    }
}
