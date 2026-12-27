use super::*;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use zipzi_core::state::PasteDestination;
use zipzi_editor_core::{CommandId, ObjectPastePlan};

impl EditorView {
    fn clipboard_error(&self, error: &anyhow::Error) -> String {
        let Some(status) = error.downcast_ref::<zipzi_core::Status>() else {
            return authoring_error(error);
        };
        let name = self
            .editor
            .document()
            .and_then(|doc| {
                let index = doc.object_index();
                index
                    .objects
                    .iter()
                    .find(|o| o.reference.id == status.message)
                    .map(|o| {
                        let mut names = vec![index.name(&o.reference)];
                        if status.code == "OBJECT_LOCKED" {
                            let state = doc.skeletal_document();
                            let tree = state
                                .hierarchy_layout(zipzi_core::document::HierarchyProjection::Part);
                            let mut parent = tree.parent(&o.reference.id);
                            while let Some(id) = parent.filter(|id| !id.is_empty()) {
                                let Some(owner) =
                                    index.objects.iter().find(|r| r.reference.id == id)
                                else {
                                    break;
                                };
                                names.push(index.name(&owner.reference));
                                parent = tree.parent(id);
                            }
                            names.reverse();
                        }
                        names.join(" › ")
                    })
            })
            .unwrap_or_else(|| status.message.clone());
        match status.code.as_str() {
            "CHOOSE_COPY_DESTINATION" => t!("object_clipboard.choose_destination").into_owned(),
            "DRAWING_TARGET_NOT_EMPTY" => t!("object_clipboard.drawing_target").into_owned(),
            "EMPTY_DRAWING_GROUP" => t!("object_clipboard.empty_drawing").into_owned(),
            "PASTE_REQUIRES_BAKE" | "SINGULAR_PARENT" => {
                t!("object_clipboard.no_bake").into_owned()
            }
            "INVALID_CONTROLLED_BONES" => t!("object_clipboard.invalid_bones").into_owned(),
            "CONSTRAINT_COPY_CYCLE" => t!("object_clipboard.cycle", name = name).into_owned(),
            "BLEND_TABLE_CHANGED" => t!("object_clipboard.table_changed").into_owned(),
            "MOTION_TRACK_CONFLICT" => {
                t!("object_clipboard.track_conflict", name = name).into_owned()
            }
            "MOTION_TRACK_DURATION" => {
                t!("object_clipboard.track_duration", name = name).into_owned()
            }
            "MOTION_CURVE_MODE" => t!("object_clipboard.track_mode", name = name).into_owned(),
            "OBJECT_LOCKED" => t!("object_clipboard.locked", name = name).into_owned(),
            "INCOMPATIBLE_PASTE_TARGET" => {
                t!("object_clipboard.incompatible", name = name).into_owned()
            }
            "OFFSCREEN_BINDING_MISMATCH" => {
                t!("object_clipboard.offscreen_binding", name = name).into_owned()
            }
            "CHOOSE_OFFSCREEN_PART" => t!("object_clipboard.choose_offscreen").into_owned(),
            "OFFSCREEN_DESTINATION_OCCUPIED" => {
                t!("object_clipboard.occupied_offscreen", name = name).into_owned()
            }
            "DUPLICATE_REFERENCE_TARGET" | "DUPLICATE_CDI_MEMBER" => {
                t!("object_clipboard.duplicate_reference").into_owned()
            }
            "UNSUPPORTED_OBJECT_COPY" => {
                t!("object_clipboard.unsupported", name = name).into_owned()
            }
            "MISSING_TRANSFORM"
            | "MISSING_BONE"
            | "MISSING_MASK"
            | "MISSING_TEXTURE"
            | "MISSING_MESH"
            | "MISSING_PART"
            | "MISSING_CDI_GROUP"
            | "MISSING_DRAWING_GROUP"
            | "MISSING_MOTION_GROUP"
            | "MISSING_MOTION"
            | "MISSING_EXPRESSION"
            | "MISSING_PARAMETER"
            | "MISSING_MODEL_GROUP"
            | "MISSING_CDI_SET"
            | "MISSING_REFERENCE_OBJECT"
            | "MISSING_POSE_OBJECT"
            | "MISSING_PHYSICS_GROUP"
            | "MISSING_RIG_SKIN" => t!("object_clipboard.missing", name = name).into_owned(),
            _ => authoring_error(error),
        }
    }

    fn finish_object_copy(&mut self, result: anyhow::Result<usize>, cx: &mut Context<Self>) {
        match result {
            Ok(count) => {
                self.set_status_message(
                    t!("object_clipboard.copied", count = count).into_owned(),
                    cx,
                );
                self.menus.invalidate();
                cx.notify();
            }
            Err(e) => self.set_edit_error(self.clipboard_error(&e), cx),
        }
    }

    pub(crate) fn run_object_clipboard(
        &mut self,
        document: DocumentId,
        id: CommandId,
        objects: &[ObjectRef],
        destination: PasteDestination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let suffix = t!("object_clipboard.suffix");
        let result = match id {
            CommandId::CopyObjects => {
                let result = self.editor.copy_objects(document, objects);
                self.finish_object_copy(result, cx);
                return;
            }
            CommandId::DuplicateObjects => self
                .editor
                .plan_object_duplicate(document, objects, &suffix),
            CommandId::PasteObjects => {
                self.editor
                    .plan_object_paste(document, destination, &suffix)
            }
            _ => return,
        };
        self.review_object_paste(document, result, window, cx);
    }

    fn review_object_paste(
        &mut self,
        document: DocumentId,
        result: anyhow::Result<ObjectPastePlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let plan = match result {
            Ok(plan) => plan,
            Err(error) => {
                self.set_edit_error(self.clipboard_error(&error), cx);
                return;
            }
        };
        let effects = plan.effects();
        let mut warnings = vec![];
        if !effects.additional_batches.is_empty() {
            let targets = effects.additional_batches.len() + 1;
            let count = effects.created;
            warnings.push(
                if plan.selection().len() == count
                    && plan.selection().iter().all(|o| o.kind == ObjectKind::Mesh)
                {
                    t!(
                        "object_clipboard.each_mesh",
                        targets = targets,
                        count = count
                    )
                    .into_owned()
                } else {
                    t!(
                        "object_clipboard.each_preview",
                        targets = targets,
                        count = count
                    )
                    .into_owned()
                },
            );
        }
        if !effects.controlled_bones.is_empty() {
            warnings.push(
                t!(
                    "object_clipboard.rig_review",
                    bones = effects.controlled_bones.join(", "),
                    target = effects.constraint_target.clone(),
                    position = effects.solve_position
                )
                .into_owned(),
            );
            if !effects.constraint_paths.is_empty() {
                warnings.push(
                    t!(
                        "object_clipboard.paths",
                        names = effects.constraint_paths.join(", ")
                    )
                    .into_owned(),
                );
            }
        }
        if !effects.changed_bindings.is_empty() {
            let doc = self.editor.document().unwrap();
            let model = doc.skeletal_document();
            let index = doc.object_index();
            let names = effects
                .changed_bindings
                .iter()
                .map(|id| {
                    let binding = ObjectRef::new(ObjectKind::BlendBinding, id);
                    let target = model
                        .blend_binding(id)
                        .and_then(|b| index.objects.iter().find(|o| o.reference.id == b.target_id))
                        .map(|o| index.name(&o.reference))
                        .unwrap_or(id);
                    format!("{} ({})", target, index.name(&binding))
                })
                .collect::<Vec<_>>();
            warnings.push(t!("object_clipboard.bindings", names = names.join(", ")).into_owned());
        }
        if !effects.shared_physics_parameters.is_empty() {
            warnings.push(
                t!(
                    "object_clipboard.physics_outputs",
                    names = effects.shared_physics_parameters.join(", ")
                )
                .into_owned(),
            );
        }
        if !effects.shared_glue_endpoints.is_empty() {
            warnings.push(
                t!(
                    "object_clipboard.shared",
                    names = effects.shared_glue_endpoints.join(", ")
                )
                .into_owned(),
            );
        }
        if !effects.detached_meshes.is_empty() {
            warnings.push(
                t!(
                    "object_clipboard.detached",
                    names = effects.detached_meshes.join(", ")
                )
                .into_owned(),
            );
        }
        if !effects.affected_skins.is_empty() {
            warnings.push(
                t!(
                    "object_clipboard.skins",
                    names = effects.affected_skins.join(", ")
                )
                .into_owned(),
            );
        }
        if !effects.external_drawing_members.is_empty() {
            let index = self.editor.document().unwrap().object_index();
            let names = effects
                .external_drawing_members
                .iter()
                .map(|id| {
                    index
                        .objects
                        .iter()
                        .find(|o| &o.reference.id == id)
                        .map_or(id.as_str(), |o| index.name(&o.reference))
                })
                .collect::<Vec<_>>();
            warnings.push(t!("object_clipboard.external", names = names.join(", ")).into_owned());
        }
        if warnings.is_empty() {
            self.commit_clipboard(document, &plan, window, cx);
            return;
        }
        let question = window.prompt(
            PromptLevel::Warning,
            &t!("object_clipboard.review"),
            Some(&warnings.join("\n")),
            &[
                PromptButton::Cancel(t!("project.cancel").into()),
                PromptButton::Ok(t!("object_clipboard.continue").into()),
            ],
            cx,
        );
        let modal = self.begin_native_modal(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let choice = question.await.ok();
            let _ = this.update_in(cx, |this, window, cx| {
                modal.finish(this);
                if choice == Some(1) {
                    this.commit_clipboard(document, &plan, window, cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn commit_clipboard(
        &mut self,
        document: DocumentId,
        plan: &ObjectPastePlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.editor.execute_object_paste(document, plan) {
            Ok(_) => {
                self.set_status_message(
                    t!(
                        "object_clipboard.created",
                        count = plan.effects().created,
                        selected = plan.selection().len()
                    )
                    .into_owned(),
                    cx,
                );
                self.redraw(cx);
                self.reveal_canvas_selection(window, cx);
            }
            Err(error) => self.set_edit_error(self.clipboard_error(&error), cx),
        }
    }
}

/// A reverse range still leaves the clicked row as the primary item.
pub(crate) fn extend_selection(
    mut objects: Vec<ObjectRef>,
    row: &ObjectRef,
    modifiers: gpui_kit::Modifiers,
    visible: &[ObjectRef],
    anchor: Option<&ObjectRef>,
) -> Vec<ObjectRef> {
    use std::collections::HashSet;
    if modifiers.shift {
        let find = |object: &ObjectRef| visible.iter().position(|o| o == object);
        let from = anchor
            .filter(|o| objects.contains(o))
            .and_then(find)
            .or_else(|| objects.first().and_then(find));
        let to = find(row);
        if !crate::settings::primary_modifier(modifiers) {
            objects.clear();
        }
        if let Some((from, to)) = from.zip(to) {
            let mut seen: HashSet<_> = objects.iter().cloned().collect();
            for offset in 0..from.abs_diff(to) {
                let index = if from < to {
                    from + offset
                } else {
                    from - offset
                };
                let item = &visible[index];
                if seen.insert(item.clone()) {
                    objects.push(item.clone());
                }
            }
        }
        objects.retain(|o| o != row);
        objects.push(row.clone());
    } else if objects.contains(row) {
        objects.retain(|o| o != row);
    } else {
        objects.push(row.clone());
    }
    objects
}

pub(crate) fn append_menu(
    mut menu: PopupMenu,
    entity: &Entity<EditorView>,
    document: DocumentId,
    row: &ObjectRef,
    cx: &App,
) -> PopupMenu {
    let editor = &entity.read(cx).editor;
    let Some(context) = AuthoringContext::capture(editor) else {
        return menu;
    };
    let selection = editor.workspace_selection();
    let objects = if selection.contains(row) {
        selection.to_vec()
    } else {
        vec![row.clone()]
    };
    let target = row
        .kind
        .asset_kind()
        .map(|section| zipzi_editor_core::CommandTarget::AnimationLibrary { document, section })
        .unwrap_or(zipzi_editor_core::CommandTarget::Document(document));
    let can_paste = editor.object_clipboard_can_paste(target);
    let kind = editor.object_clipboard_kind();
    let registrations = objects
        .iter()
        .all(|o| o.kind == ObjectKind::MotionRegistration);
    if registrations {
        let owner = entity.downgrade();
        let rows = objects.clone();
        menu = menu.item(
            PopupMenuItem::new(t!("object_clipboard.copy_content"))
                .disabled(!editor.object_clipboard_ready())
                .on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        if AuthoringContext::capture(&view.editor) != Some(context) {
                            view.set_edit_error(t!("authoring.move_stale").into_owned(), cx);
                            return;
                        }
                        let result = view.editor.copy_motion_content(document, &rows);
                        view.finish_object_copy(result, cx);
                    });
                }),
        );
    }
    let part_offscreen = (row.kind == ObjectKind::Part)
        .then(|| editor.document().unwrap().skeletal_document())
        .and_then(|state| {
            state
                .offscreen_for_part(&row.id)
                .map(|o| ObjectRef::new(ObjectKind::Offscreen, &o.id))
        });
    if let Some(offscreen) = part_offscreen.as_ref() {
        let owner = entity.downgrade();
        let offscreen = offscreen.clone();
        menu = menu.item(
            PopupMenuItem::new(t!("object_clipboard.copy_offscreen"))
                .disabled(!editor.object_clipboard_ready())
                .on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        if AuthoringContext::capture(&view.editor) != Some(context) {
                            view.set_edit_error(t!("authoring.move_stale").into_owned(), cx);
                            return;
                        }
                        let result = view
                            .editor
                            .copy_objects(document, std::slice::from_ref(&offscreen));
                        view.finish_object_copy(result, cx);
                    });
                }),
        );
    }
    if row.kind == ObjectKind::Part
        && editor
            .document()
            .unwrap()
            .skeletal_document()
            .resolved_drawing_groups()
            .iter()
            .any(|g| g.owner == row.id && !g.items.is_empty())
    {
        let owner = entity.downgrade();
        let id = row.id.clone();
        menu = menu.item(
            PopupMenuItem::new(t!("object_clipboard.copy_drawing"))
                .disabled(!editor.object_clipboard_ready())
                .on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        if AuthoringContext::capture(&view.editor) != Some(context) {
                            view.set_edit_error(t!("authoring.move_stale").into_owned(), cx);
                            return;
                        }
                        let result = view.editor.copy_drawing_contents(document, &id);
                        view.finish_object_copy(result, cx);
                    });
                }),
        );
    }
    if matches!(
        row.kind,
        ObjectKind::BlendBinding | ObjectKind::BlendKeyTable
    ) {
        let doc = editor.document().unwrap();
        let state = doc.skeletal_document();
        let table = state
            .blend_binding(&row.id)
            .map_or(&row.id, |b| &b.key_table_id);
        let index = doc.object_index();
        let choices = if row.kind == ObjectKind::BlendKeyTable {
            state
                .blend_binding_order()
                .iter()
                .filter_map(|id| {
                    let binding = state.blend_binding(id)?;
                    if &binding.key_table_id != table {
                        return None;
                    }
                    let name = index
                        .objects
                        .iter()
                        .find(|o| o.reference.id == binding.target_id)
                        .map_or(id.as_str(), |o| index.name(&o.reference));
                    Some((
                        t!("object_clipboard.independent_for", name = name).into_owned(),
                        vec![id.clone()],
                    ))
                })
                .collect::<Vec<_>>()
        } else {
            vec![(
                t!("object_clipboard.independent").into_owned(),
                objects.iter().map(|o| o.id.clone()).collect(),
            )]
        };
        for (label, bindings) in choices {
            let owner = entity.downgrade();
            let table = table.clone();
            menu = menu.item(
                PopupMenuItem::new(label)
                    .disabled(!editor.object_clipboard_ready())
                    .on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |view, cx| {
                            if AuthoringContext::capture(&view.editor) != Some(context) {
                                view.set_edit_error(t!("authoring.move_stale").into_owned(), cx);
                                return;
                            }
                            let result = view.editor.plan_independent_blend_table(
                                document,
                                &table,
                                bindings.clone(),
                                &t!("object_clipboard.suffix"),
                            );
                            view.review_object_paste(document, result, window, cx);
                        });
                    }),
            );
        }
    }
    let mut items = vec![
        (
            CommandId::CopyObjects,
            if registrations {
                t!("object_clipboard.copy_reference", count = objects.len()).into_owned()
            } else {
                t!("object_clipboard.copy_count", count = objects.len()).into_owned()
            },
            PasteDestination::Original,
        ),
        (
            CommandId::DuplicateObjects,
            t!("object_clipboard.duplicate").into_owned(),
            PasteDestination::Original,
        ),
        (
            CommandId::PasteObjects,
            if can_paste && kind == Some(ObjectKind::MotionRegistration) {
                t!("object_clipboard.paste_reference").into_owned()
            } else if can_paste && kind == Some(ObjectKind::Motion) {
                t!("object_clipboard.paste_content").into_owned()
            } else {
                t!("object_clipboard.paste").into_owned()
            },
            PasteDestination::Original,
        ),
    ];
    if matches!(
        row.kind,
        ObjectKind::RigConstraint
            | ObjectKind::BlendConstraint
            | ObjectKind::MotionTrack
            | ObjectKind::BlendBinding
            | ObjectKind::BlendKeyTable
    ) {
        items.clear();
        let label = match row.kind {
            ObjectKind::MotionTrack => Some(t!("object_clipboard.copy_track")),
            ObjectKind::RigConstraint | ObjectKind::BlendConstraint => {
                Some(t!("object_clipboard.copy_constraint"))
            }
            _ => None,
        };
        if let Some(label) = label {
            items.push((
                CommandId::CopyObjects,
                label.into_owned(),
                PasteDestination::Original,
            ));
        }
    }
    if matches!(
        kind,
        Some(
            ObjectKind::DrawOrderGroup
                | ObjectKind::RigConstraint
                | ObjectKind::BlendConstraint
                | ObjectKind::BlendKeyTable
                | ObjectKind::MotionTrack
        )
    ) {
        items.retain(|(id, _, _)| *id != CommandId::PasteObjects);
    }
    if row.kind == ObjectKind::MotionRegistration
        && kind == Some(ObjectKind::MotionTrack)
        && let Some((_, registration)) = editor
            .document()
            .unwrap()
            .skeletal_document()
            .motion_registration(&row.id)
    {
        items.push((
            CommandId::PasteObjects,
            t!("object_clipboard.paste_track").into_owned(),
            PasteDestination::MotionTracks(registration.clip_id.clone()),
        ));
    }
    if row.kind == ObjectKind::Bone
        && kind == Some(ObjectKind::RigConstraint)
        && let Some(doc) = editor.document()
        && objects
            .iter()
            .all(|o| o.kind == ObjectKind::Bone && doc.skeletal_document().is_solver_bone(&o.id))
    {
        items.push((
            CommandId::PasteObjects,
            t!("object_clipboard.drive").into_owned(),
            PasteDestination::ControlledBones(objects.iter().map(|o| o.id.clone()).collect()),
        ));
    }
    if row.kind == ObjectKind::BlendBinding
        && matches!(
            kind,
            Some(ObjectKind::BlendConstraint | ObjectKind::BlendKeyTable)
        )
        && objects.iter().all(|o| o.kind == ObjectKind::BlendBinding)
    {
        items.push((
            CommandId::PasteObjects,
            t!("object_clipboard.apply_binding").into_owned(),
            PasteDestination::BlendBindings(objects.iter().map(|o| o.id.clone()).collect()),
        ));
    }
    let destination_for = |row: &ObjectRef| match row.kind {
        ObjectKind::Deformer if editor.object_clipboard_deformable() => {
            Some(PasteDestination::Deformer(row.id.clone()))
        }
        ObjectKind::MotionGroup
            if matches!(
                kind,
                Some(ObjectKind::MotionRegistration | ObjectKind::Motion)
            ) =>
        {
            Some(PasteDestination::MotionGroup(row.id.clone()))
        }
        ObjectKind::Expression if kind == Some(ObjectKind::ExpressionEntry) => {
            Some(PasteDestination::Expression(row.id.clone()))
        }
        ObjectKind::ModelParameterGroup if kind == Some(ObjectKind::ModelParameterMember) => {
            Some(PasteDestination::ModelParameterGroup(row.id.clone()))
        }
        ObjectKind::CdiCombinedSet if kind == Some(ObjectKind::CdiCombinedMember) => {
            Some(PasteDestination::CdiCombinedSet(row.id.clone()))
        }
        ObjectKind::PoseGroup if kind == Some(ObjectKind::PoseEntry) => {
            Some(PasteDestination::PoseGroup(row.id.clone()))
        }
        ObjectKind::PoseEntry if kind == Some(ObjectKind::PoseLink) => {
            Some(PasteDestination::PoseEntry(row.id.clone()))
        }
        ObjectKind::PhysicsGroup if kind == Some(ObjectKind::PhysicsInput) => {
            Some(PasteDestination::PhysicsGroup(row.id.clone()))
        }
        ObjectKind::Bone if matches!(kind, Some(ObjectKind::Bone | ObjectKind::Slot)) => {
            Some(PasteDestination::Bone(row.id.clone()))
        }
        ObjectKind::Part
            if matches!(
                kind,
                None | Some(
                    ObjectKind::Part
                        | ObjectKind::Mesh
                        | ObjectKind::Deformer
                        | ObjectKind::DrawOrderGroup
                        | ObjectKind::Offscreen
                )
            ) =>
        {
            Some(PasteDestination::Part(row.id.clone()))
        }
        ObjectKind::ParameterGroup
            if matches!(
                kind,
                None | Some(ObjectKind::Parameter | ObjectKind::ParameterGroup)
            ) =>
        {
            Some(PasteDestination::ParameterGroup(row.id.clone()))
        }
        _ => None,
    };
    if can_paste
        && objects.len() > 1
        && objects.iter().all(|o| o.kind == row.kind)
        && !matches!(
            kind,
            Some(
                ObjectKind::Offscreen
                    | ObjectKind::DrawOrderGroup
                    | ObjectKind::RigConstraint
                    | ObjectKind::MotionTrack
                    | ObjectKind::BlendConstraint
                    | ObjectKind::BlendKeyTable
            )
        )
        && let Some(destinations) = objects
            .iter()
            .map(destination_for)
            .collect::<Option<Vec<_>>>()
    {
        items.push((
            CommandId::PasteObjects,
            t!("object_clipboard.each").into_owned(),
            PasteDestination::Each(destinations),
        ));
    }
    if let Some(target) = destination_for(row) {
        let index = editor.document().unwrap().object_index();
        items.push((
            CommandId::PasteObjects,
            if matches!(row.kind, ObjectKind::Bone | ObjectKind::Deformer) {
                t!("object_clipboard.paste_child", name = index.name(row)).into_owned()
            } else if kind == Some(ObjectKind::DrawOrderGroup) && row.kind == ObjectKind::Part {
                t!("object_clipboard.paste_drawing", name = index.name(row)).into_owned()
            } else if kind == Some(ObjectKind::Offscreen) && row.kind == ObjectKind::Part {
                t!("object_clipboard.paste_offscreen", name = index.name(row)).into_owned()
            } else {
                t!("object_clipboard.paste_to", name = index.name(row)).into_owned()
            },
            target,
        ));
    }
    if row.kind == ObjectKind::PhysicsGroup && can_paste && kind == Some(ObjectKind::PhysicsOutput)
    {
        let doc = editor.document().unwrap();
        let index = doc.object_index();
        if let Some(group) = doc.skeletal_document().physics_group(&row.id) {
            for (position, node) in group.vertices.iter().enumerate().skip(1) {
                items.push((
                    CommandId::PasteObjects,
                    t!(
                        "object_clipboard.paste_node",
                        name = index.name(row),
                        node = position
                    )
                    .into_owned(),
                    PasteDestination::PhysicsNode {
                        group: row.id.clone(),
                        node: node.id.clone(),
                    },
                ));
            }
        }
    }
    let subtree = match row.kind {
        ObjectKind::Bone if objects.iter().all(|o| o.kind == ObjectKind::Bone) => {
            Some(t!("authoring.duplicate_bone_chain"))
        }
        ObjectKind::Bone | ObjectKind::Deformer
            if objects.iter().all(|o| {
                matches!(
                    o.kind,
                    ObjectKind::Bone | ObjectKind::Deformer | ObjectKind::Mesh
                )
            }) =>
        {
            Some(t!("object_clipboard.duplicate_deformation"))
        }
        _ => None,
    };
    if let Some(label) = subtree {
        let owner = entity.downgrade();
        let roots = objects.clone();
        menu = menu.item(
            PopupMenuItem::new(label)
                .disabled(!editor.object_clipboard_ready())
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        if AuthoringContext::capture(&view.editor) != Some(context) {
                            view.set_edit_error(t!("authoring.move_stale").into_owned(), cx);
                            return;
                        }
                        let result = view.editor.plan_object_subtree_duplicate(
                            document,
                            &roots,
                            &t!("object_clipboard.suffix"),
                        );
                        view.review_object_paste(document, result, window, cx);
                    });
                }),
        );
    }
    for (id, label, destination) in items {
        let owner = entity.downgrade();
        let objects = objects.clone();
        menu = menu.item(
            PopupMenuItem::new(label)
                .disabled(
                    !editor.object_clipboard_ready()
                        || (id == CommandId::PasteObjects
                            && (!can_paste
                                || (kind == Some(ObjectKind::Offscreen)
                                    && (!matches!(destination, PasteDestination::Part(_))
                                        || part_offscreen.is_some())))),
                )
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        if AuthoringContext::capture(&view.editor) != Some(context) {
                            view.set_edit_error(t!("authoring.move_stale").into_owned(), cx);
                            return;
                        }
                        view.run_object_clipboard(
                            document,
                            id,
                            &objects,
                            destination.clone(),
                            window,
                            cx,
                        );
                    });
                }),
        );
    }
    menu
}
