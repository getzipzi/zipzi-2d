use super::{document_fixture, setup_with_document};
use crate::authoring::{ActionAvailability, AuthoringContext, AuthoringPresentation};
use gpui_kit::{AppContext as _, TestAppContext, test::TestWindowExt};
use zipzi_editor_core::{AuthoringAction as A, CommandId, Document, ObjectKind as K, ObjectRef};
fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[gpui_kit::test]
fn locating_a_later_registration_expands_the_whole_group_before_rendering(cx: &mut TestAppContext) {
    let (d, assets) = document_fixture::animation_document().unwrap();
    let entry = ObjectRef::new(
        K::MotionRegistration,
        d.animation_catalog().motions[1]
            .selection
            .entry
            .as_ref()
            .unwrap(),
    );
    let h = setup_with_document(cx, d, assets);
    cx.update_window(h.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.click(("animation-motion-group", 0usize), cx);
        assert!(window.try_find(("animation-motion", 0usize)).is_none());
        let panel = h
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .animation_motions
            .clone();
        let document = h.view.read(cx).editor.active_id().unwrap();
        panel.update(cx, |panel, cx| panel.locate_object(document, &entry, cx));
        window.render_frame(cx);
        assert!(window.find(("animation-motion", 0usize)).visible());
        assert!(window.find(("animation-motion", 1usize)).visible());
        assert_eq!(
            window
                .find(("animation-motion-group-header", 0usize))
                .expanded(),
            Some(true)
        );
    })
    .unwrap();
}
#[gpui_kit::test]
fn locked_folder_toolbar_command_and_row_share_domain_reason_but_inspection_stays_available(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let assets = tempfile::tempdir().unwrap();
    let mut s = crate::test_fixture::fixture_session(&id(), zipzi_core::Canvas::default()).unwrap();
    let group = ObjectRef::new(K::ParameterGroup, id());
    crate::test_fixture::publish_fixture(&mut s, "Group", |edit| {
        edit.edit_organization(zipzi_sdk::OrganizationEdit::CreateGroup {
            group: zipzi_core::document::CdiParameterGroup {
                id: group.id.clone(),
                runtime_id: "Group".into(),
                name: "Group".into(),
                parent_id: None,
                extensions: Default::default(),
            },
            before: None,
        })?;
        let mut state = edit.read_document()?.editor_state().clone();
        state.objects.entry(group.id.clone()).or_default().locked = true;
        edit.replace_editor_state(state)
    })
    .unwrap();
    let saved =
        crate::test_fixture::save_fixture(&mut s, &assets.path().join("locked.zipzi")).unwrap();
    let mut d = Document::open(&saved.path).unwrap();
    d.navigate(group.clone()).unwrap();
    let h = setup_with_document(cx, d, assets);
    let history = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths());
    for index in [0, 1] {
        cx.update_window(h.window, |_, window, cx| {
            super::create_panel_object(window, "parameters-create", index, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            h.view.read(cx).editor.document().unwrap().history_lengths(),
            history
        );
        h.view.update(cx, |v, cx| {
            let doc = v.editor.document().unwrap();
            let row = ActionAvailability::for_object(doc, &group, A::CreateChild).unwrap();
            let menu = ActionAvailability::from_core(
                &v.editor
                    .authoring_command_capability(CommandId::CreateParameter)
                    .unwrap(),
            )
            .unwrap();
            assert!(!row.enabled);
            assert_eq!(row.reason, menu.reason);
            assert!(
                ActionAvailability::for_object(doc, &group, A::Inspect)
                    .unwrap()
                    .enabled
            );
            let history = doc.history_lengths();
            v.run_command(CommandId::EditParameterGroup, window, cx);
            assert_eq!(
                v.editor.active_inspection().unwrap().object(),
                Some(group.clone())
            );
            assert_eq!(v.editor.document().unwrap().history_lengths(), history);
            assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        });
    })
    .unwrap();
}
#[gpui_kit::test]
fn created_business_object_uses_workspace_inspector_without_activating_animation(
    cx: &mut TestAppContext,
) {
    let (d, assets) = document_fixture::combined_animation_document().unwrap();
    let h = setup_with_document(cx, d, assets);
    let mut created = None;
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |v, cx| {
            v.run_command(CommandId::AnimationWorkspace, window, cx);
            let document = v.editor.active_id().unwrap();
            let before = {
                let a = v.editor.animation().unwrap();
                (a.motion.clone(), a.expression.clone(), a.playing, a.time)
            };
            let selection = v.editor.document().unwrap().context().selections.clone();
            let context = AuthoringContext::capture(&v.editor).unwrap();
            let entity = id();
            let result = v
                .execute_authoring(context, window, cx, |e, d| {
                    let plan = e.document().unwrap().plan_reference_authoring(
                        zipzi_sdk::ReferenceEdit::CreateModelParameterGroup {
                            id: entity,
                            name: "Behavior".into(),
                            before: None,
                        },
                    )?;
                    e.execute_reference_authoring(d, &plan)
                })
                .unwrap();
            created = v
                .present_authoring_result(
                    document,
                    &result,
                    AuthoringPresentation::Created {
                        kind: K::ModelParameterGroup,
                        projection: None,
                    },
                    window,
                    cx,
                )
                .unwrap();
            let after = v.editor.animation().unwrap();
            assert_eq!(
                (
                    after.motion.clone(),
                    after.expression.clone(),
                    after.playing,
                    after.time
                ),
                before
            );
            assert_eq!(v.editor.document().unwrap().context().selections, selection);
            assert_eq!(v.editor.active_inspection().unwrap().object(), created);
            v.redraw(cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("property-title-name").label(), Some("Behavior"));

        assert_eq!(
            h.view.read(cx).editor.active_inspection().unwrap().object(),
            created
        );
        assert!(h.view.read(cx).feedback.error.is_none());
    })
    .unwrap();
}
#[gpui_kit::test]
fn deferred_created_focus_and_location_do_not_overwrite_later_inspection(cx: &mut TestAppContext) {
    let h = setup_with_document(
        cx,
        Document::new_blank().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let mut later = None;
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            for name in ["First", "Later"] {
                let plan = v
                    .editor
                    .document()
                    .unwrap()
                    .plan_parameter_object_creation(K::Parameter, name.into(), &[])
                    .unwrap();
                let result = v.editor.execute_organization_authoring(doc, &plan).unwrap();
                let object = result.suggested_selection[0].clone();
                if name == "First" {
                    v.present_authoring_result(
                        doc,
                        &result,
                        AuthoringPresentation::Created {
                            kind: K::Parameter,
                            projection: None,
                        },
                        window,
                        cx,
                    )
                    .unwrap();
                } else {
                    v.edit_object_properties(doc, object.clone(), window, cx)
                        .unwrap();
                    later = Some(object);
                }
            }
            v.redraw(cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            h.view.read(cx).editor.active_inspection().unwrap().object(),
            later
        );
        window.input("Still later", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        let d = v.editor.document().unwrap();
        assert_eq!(d.parameters()[0].name, "First");
        assert_eq!(
            d.object_index().name(later.as_ref().unwrap()),
            "Still later"
        );
        assert_eq!(d.history_lengths(), (3, 0));
    });
}

#[gpui_kit::test]
fn timeline_follows_visible_deformer_tree_without_switching_hierarchy_tabs(
    cx: &mut TestAppContext,
) {
    use gpui_kit::Focusable as _;
    use zipzi_editor_core::{PanelKind, TimelineRowId};
    let (d, assets) = document_fixture::sample_document_with_two_layers().unwrap();
    let mesh = ObjectRef::new(K::Mesh, &d.skeletal_document().mesh_order()[0]);
    let row = format!("deformer-item-Mesh:{}", mesh.id);
    let label = format!("timeline-label-{:?}", TimelineRowId::Object(mesh.clone()));
    let h = setup_with_document(cx, d, assets);
    cx.update_window(h.window, |_, w, cx| {
        crate::workspace::choose_layout(w, "layout-default", cx);
        h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.editor.create_timeline_motion(doc).unwrap();
            v.editor
                .select_workspace_objects(doc, vec![mesh.clone()])
                .unwrap();
            v.show_panel(PanelKind::Deformers, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("deformer-tree-search", cx);
        w.input("no match", cx);
    })
    .unwrap();
    cx.run_until_parked();
    for active in [PanelKind::Deformers, PanelKind::DrawOrder] {
        cx.update_window(h.window, |_, w, cx| {
            h.view.update(cx, |v, cx| v.show_panel(active, w, cx));
            w.render_frame(cx);
            let dock = h.view.read(cx).dock.as_ref().unwrap();
            assert!(dock.displayed(active, cx));
            assert!(!dock.displayed(PanelKind::PartsTree, cx));
            assert!(!dock.displayed(PanelKind::BoneTree, cx));
            assert!(w.try_find(row.clone()).is_none());
            w.click(label.clone(), cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(h.window, |_, w, cx| {
            w.render_frame(cx);
            let view = h.view.read(cx);
            let dock = view.dock.as_ref().unwrap();
            assert_eq!(
                view.editor.workspace_selection(),
                std::slice::from_ref(&mesh)
            );
            assert!(dock.timeline.read(cx).focus_handle(cx).is_focused(w));
            assert!(dock.displayed(active, cx));
            assert!(!dock.displayed(PanelKind::PartsTree, cx));
            assert!(!dock.displayed(PanelKind::BoneTree, cx));
            if active == PanelKind::Deformers {
                assert_eq!(w.find("deformer-tree-search").value(), Some("no match"));
                assert!(w.find(row.clone()).visible());
            }
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn only_an_explicit_reference_reopens_parameters_after_a_timeline_click(cx: &mut TestAppContext) {
    use zipzi_editor_core::{PanelKind, TimelineChannelId, TimelineRowId};
    let (d, assets) = document_fixture::sample_document_with_parameters(1).unwrap();
    let channel = TimelineChannelId::Parameter(d.parameters()[0].id.clone());
    let parameter = channel.object().unwrap();
    let h = setup_with_document(cx, d, assets);
    cx.update_window(h.window, |_, w, cx| {
        crate::workspace::choose_layout(w, "layout-default", cx);
        h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.editor.create_timeline_motion(doc).unwrap();
            let command = v.editor.toggle_motion_key(&channel, None).unwrap();
            v.editor.execute_timeline(doc, command).unwrap();
            let dock = v.dock.as_ref().unwrap();
            dock.toggle(PanelKind::Parameters, w, cx);
            assert!(!dock.contains(PanelKind::Parameters, cx));
            v.redraw(cx);
        });
        w.render_frame(cx);
        let row = TimelineRowId::Channel(channel.clone());
        w.click(format!("timeline-label-{row:?}"), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            assert_eq!(
                v.editor
                    .animation()
                    .unwrap()
                    .selection
                    .inspected_field
                    .as_ref(),
                Some(&channel)
            );
            assert!(!v.dock.as_ref().unwrap().contains(PanelKind::Parameters, cx));
            let context = AuthoringContext::capture(&v.editor).unwrap();
            v.locate_property_reference(context, parameter.clone(), w, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, w, cx| {
        w.render_frame(cx);
        let v = h.view.read(cx);
        assert!(
            v.dock
                .as_ref()
                .unwrap()
                .displayed(PanelKind::Parameters, cx)
        );
        assert!(w.find(format!("parameter-name-{}", parameter.id)).visible());
        assert_eq!(
            v.editor
                .animation()
                .unwrap()
                .selection
                .inspected_field
                .as_ref(),
            Some(&channel)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn draw_order_inspection_keeps_properties_closed_until_an_explicit_edit(cx: &mut TestAppContext) {
    use zipzi_editor_core::PanelKind;
    let (d, assets) = document_fixture::sample_document_with_two_layers().unwrap();
    let mesh = ObjectRef::new(K::Mesh, &d.skeletal_document().mesh_order()[0]);
    let h = setup_with_document(cx, d, assets);
    cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::DrawOrder, w, cx);
            let dock = v.dock.as_ref().unwrap();
            dock.toggle(PanelKind::Properties, w, cx);
            assert!(!dock.contains(PanelKind::Properties, cx));
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click(format!("draw-order-{}-name", mesh.id), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, w, cx| {
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            let dock = v.dock.as_ref().unwrap();
            assert_eq!(
                v.editor.active_inspection().unwrap().object(),
                Some(mesh.clone())
            );
            assert!(dock.displayed(PanelKind::DrawOrder, cx));
            assert!(!dock.contains(PanelKind::Properties, cx));
            v.edit_object_properties(v.editor.active_id().unwrap(), mesh, w, cx)
                .unwrap();
            assert!(
                v.dock
                    .as_ref()
                    .unwrap()
                    .displayed(PanelKind::Properties, cx)
            );
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn created_resource_locates_when_shared_collection_tab_reopens(cx: &mut TestAppContext) {
    let mut d = Document::new_blank().unwrap();
    for n in 0..48 {
        let p = d
            .plan_resource_authoring(zipzi_contract::document::ResourceEdit::Create {
                id: id(),
                name: format!("Texture {n}"),
                before: None,
            })
            .unwrap();
        d.execute_resource_authoring(&p).unwrap();
    }
    let h = setup_with_document(cx, d, tempfile::tempdir().unwrap());
    let mut created = None;
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            let p = v
                .editor
                .document()
                .unwrap()
                .plan_resource_authoring(zipzi_contract::document::ResourceEdit::Create {
                    id: id(),
                    name: "New texture".into(),
                    before: None,
                })
                .unwrap();
            let result = v.editor.execute_resource_authoring(doc, &p).unwrap();
            created = v
                .present_authoring_result(
                    doc,
                    &result,
                    AuthoringPresentation::Created {
                        kind: K::Texture,
                        projection: None,
                    },
                    window,
                    cx,
                )
                .unwrap();
            v.redraw(cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.find("property-input-name").visible());
        window.click("property-input-name", cx);
        super::properties::select_all(window, cx);
        window.input("Loaded later", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::Resources, None, window, cx)
        });
        window.render_frame(cx);
        window.render_frame(cx);
        let row = format!(
            "{}-Texture-{}-49-Unused",
            zipzi_editor_core::PanelKind::Resources.name(),
            created.as_ref().unwrap().id
        );
        assert!(
            window.find(row.clone()).visible(),
            "row={:?}, body={:?}",
            window.find(row).bounds(),
            window.find("Resources-body").bounds()
        );
    })
    .unwrap();
    h.view.read_with(cx, |v, _| {
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .object_index()
                .name(created.as_ref().unwrap()),
            "Loaded later"
        );
        assert_eq!(v.editor.document().unwrap().history_lengths(), (50, 0));
    });
}

#[gpui_kit::test]
fn new_motion_opens_its_function_tab(cx: &mut TestAppContext) {
    let (d, assets) = document_fixture::animation_document().unwrap();
    let h = super::setup_function_document(cx, d, assets);
    cx.update_window(h.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        super::create_panel_object(window, "animation-motion-create", 0, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        let v = h.view.read(cx);
        let inspected = v.editor.active_inspection().unwrap().object().unwrap();
        assert_eq!(inspected.kind, K::Motion);
        assert_eq!(
            v.editor
                .animation()
                .unwrap()
                .motion
                .as_ref()
                .unwrap()
                .clip_id,
            inspected.id
        );
        assert_eq!(v.editor.document().unwrap().history_lengths(), (1, 0));
        assert!(window.find("property-input-name").visible());
        window.click("property-input-name", cx);
        super::properties::select_all(window, cx);
        window.input("New clip", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        let r = v.editor.active_inspection().unwrap().object().unwrap();
        assert_eq!(
            v.editor.document().unwrap().object_index().name(&r),
            "New clip"
        );
        assert_eq!(v.editor.document().unwrap().history_lengths(), (2, 0));
    });
}
