use super::*;
use std::cell::Cell;
use zipzi_editor_core::{
    Editor, PanelKind, TimelineBinding, TimelineId, ViewportBinding, ViewportId, ViewportKind,
};

fn facts() -> KeyFacts {
    KeyFacts {
        focus: FocusFacts {
            editor_focused: true,
            ..Default::default()
        },
        prefer_character_input: false,
        held: false,
        escape: false,
        unmodified: true,
        capture: None,
        hovered: None,
        focused: None,
    }
}
fn set_keyboard(facts: &mut KeyFacts, keyboard: KeyboardOwner) {
    facts.focus = FocusFacts {
        blocked: keyboard == KeyboardOwner::Control,
        text_focused: keyboard == KeyboardOwner::Text,
        editor_focused: keyboard == KeyboardOwner::Editor,
    };
}
fn bindings(ids: &[CommandId]) -> Vec<EffectiveBinding> {
    ids.iter()
        .map(|id| EffectiveBinding {
            command: *id,
            key: "match".into(),
        })
        .collect()
}
fn targets() -> [InputTarget; 3] {
    let document = Editor::new().unwrap().active_id().unwrap();
    [
        InputTarget::new(LocalTarget::Viewport(ViewportBinding {
            viewport: ViewportId::new(),
            document,
            kind: ViewportKind::Modeling,
            generation: 1,
        })),
        InputTarget::new(LocalTarget::Timeline(TimelineBinding {
            panel: TimelineId::new(),
            document,
            generation: 1,
        })),
        InputTarget::new(LocalTarget::Panel(PanelKind::Properties)),
    ]
}

#[test]
fn capture_precedes_hover_then_focus_and_never_reuses_an_absent_target() {
    let [focused, hovered, captured] = targets();
    let mut facts = facts();
    facts.focused = Some(focused);
    facts.hovered = Some(hovered);
    facts.capture = Some(CaptureFacts {
        target: captured.local,
        cancel_key: CaptureCancelKey::CommandBinding,
    });
    let bindings = bindings(&[CommandId::Undo]);
    for expected in [
        Some(captured.local),
        Some(hovered.local),
        Some(focused.local),
        None,
    ] {
        assert_eq!(
            decide(&facts, &bindings, |_| true),
            KeyDecision::Invoke {
                id: CommandId::Undo,
                target: expected
            }
        );
        if facts.capture.is_some() {
            facts.capture = None;
        } else if facts.hovered.is_some() {
            facts.hovered = None;
        } else {
            facts.focused = None;
        }
    }
}

#[test]
fn focused_palette_binding_precedes_disjoint_hovered_viewport_binding() {
    let mut facts = facts();
    facts.hovered = Some(targets()[0]);
    facts.focused = Some(InputTarget::new(LocalTarget::Panel(PanelKind::PartsTree)));
    let bindings = bindings(&[CommandId::ZoomIn, CommandId::PaletteMoveUp]);
    assert_eq!(decide(&facts, &bindings, |_| true), KeyDecision::Ignore);
    facts.focused = None;
    assert_eq!(
        decide(&facts, &bindings, |_| true),
        KeyDecision::Invoke {
            id: CommandId::ZoomIn,
            target: facts.hovered.map(|target| target.local)
        }
    );
}

#[test]
fn scopes_are_filtered_before_matching_and_text_only_keeps_window_commands() {
    let bindings = bindings(&[
        CommandId::CommitProperty,
        CommandId::ZoomIn,
        CommandId::TimelineNextFrame,
        CommandId::Undo,
        CommandId::Save,
    ]);
    let [viewport, timeline, panel] = targets();
    for (target, expected) in [
        (Some(viewport), CommandId::ZoomIn),
        (Some(timeline), CommandId::TimelineNextFrame),
        (Some(panel), CommandId::Undo),
        (None, CommandId::Undo),
    ] {
        let mut facts = facts();
        facts.hovered = target;
        let matched = Cell::new(0);
        assert_eq!(
            decide(&facts, &bindings, |binding| {
                matched.set(matched.get() + 1);
                assert_eq!(binding.command, expected);
                true
            }),
            KeyDecision::Invoke {
                id: expected,
                target: target.map(|target| target.local)
            }
        );
        assert_eq!(matched.get(), 1);
        set_keyboard(&mut facts, KeyboardOwner::Text);
        assert_eq!(
            decide(&facts, &bindings, |binding| {
                assert_eq!(binding.command, CommandId::Save);
                true
            }),
            KeyDecision::Invoke {
                id: CommandId::Save,
                target: facts.target().map(|target| target.local)
            }
        );
    }
}

#[test]
fn ime_and_control_ownership_block_matching_binding_and_capture_cancellation() {
    for (keyboard, ime) in [
        (KeyboardOwner::Control, false),
        (KeyboardOwner::Editor, true),
        (KeyboardOwner::Text, true),
    ] {
        let mut facts = facts();
        set_keyboard(&mut facts, keyboard);
        facts.prefer_character_input = ime;
        facts.escape = true;
        facts.capture = Some(CaptureFacts {
            target: targets()[1].local,
            cancel_key: CaptureCancelKey::Escape,
        });
        assert_eq!(
            decide(&facts, &bindings(&[CommandId::Save]), |_| panic!(
                "blocked matching"
            )),
            KeyDecision::Ignore
        );
    }
}

#[test]
fn captured_escape_keeps_priority_over_text_modifiers_and_repeat_but_configured_cancel_does_not() {
    let mut facts = facts();
    facts.escape = true;
    facts.held = true;
    facts.unmodified = false;
    set_keyboard(&mut facts, KeyboardOwner::Text);
    facts.capture = Some(CaptureFacts {
        target: targets()[1].local,
        cancel_key: CaptureCancelKey::Escape,
    });
    assert_eq!(
        decide(&facts, &[], |_| panic!("reserved escape matched")),
        KeyDecision::CancelCapture
    );
    facts.capture.as_mut().unwrap().cancel_key = CaptureCancelKey::CommandBinding;
    assert_eq!(decide(&facts, &[], |_| true), KeyDecision::Ignore);
    set_keyboard(&mut facts, KeyboardOwner::Editor);
    facts.held = false;
    facts.escape = false;
    facts.capture.as_mut().unwrap().target = targets()[0].local;
    assert_eq!(
        decide(&facts, &bindings(&[CommandId::CancelGesture]), |_| true),
        KeyDecision::Invoke {
            id: CommandId::CancelGesture,
            target: facts.target().map(|target| target.local)
        }
    );
}

#[test]
fn declared_idle_escape_only_overrides_bindings_for_unmodified_editor_input() {
    let mut facts = facts();
    facts.escape = true;
    let mut target = targets()[0];
    target.idle_escape = Some(CommandId::Deselect);
    facts.hovered = Some(target);
    let bindings = bindings(&[CommandId::Save]);
    assert_eq!(
        decide(&facts, &bindings, |_| panic!("idle escape must win")),
        KeyDecision::Invoke {
            id: CommandId::Deselect,
            target: facts.target().map(|target| target.local)
        }
    );
    facts.unmodified = false;
    assert_eq!(
        decide(&facts, &bindings, |_| true),
        KeyDecision::Invoke {
            id: CommandId::Save,
            target: facts.target().map(|target| target.local)
        }
    );
    facts.unmodified = true;
    set_keyboard(&mut facts, KeyboardOwner::Text);
    assert_eq!(
        decide(&facts, &bindings, |_| true),
        KeyDecision::Invoke {
            id: CommandId::Save,
            target: facts.target().map(|target| target.local)
        }
    );
    set_keyboard(&mut facts, KeyboardOwner::Editor);
    facts.capture = Some(CaptureFacts {
        target: target.local,
        cancel_key: CaptureCancelKey::CommandBinding,
    });
    assert_eq!(decide(&facts, &[], |_| true), KeyDecision::Ignore);
}

#[test]
fn held_nonrepeat_binding_is_consumed_without_falling_through_or_executing() {
    let mut facts = facts();
    facts.hovered = Some(targets()[0]);
    facts.held = true;
    let bindings = bindings(&[CommandId::SelectTool, CommandId::ZoomIn]);
    assert_eq!(decide(&facts, &bindings, |_| true), KeyDecision::Consume);
    assert_eq!(
        decide(&facts, &bindings[1..], |_| true),
        KeyDecision::Invoke {
            id: CommandId::ZoomIn,
            target: facts.target().map(|target| target.local)
        }
    );
    facts.held = false;
    assert_eq!(
        decide(&facts, &bindings, |_| true),
        KeyDecision::Invoke {
            id: CommandId::SelectTool,
            target: facts.target().map(|target| target.local)
        }
    );
}

#[test]
fn object_deletion_uses_focus_before_hover_and_leaves_text_and_timeline_alone() {
    let mut facts = facts();
    let viewport = targets()[0];
    let tree = InputTarget::new(LocalTarget::Panel(PanelKind::PartsTree));
    let bindings = bindings(&[CommandId::DeleteObject, CommandId::TimelineDelete]);
    facts.focused = Some(tree);
    facts.hovered = Some(viewport);
    assert_eq!(
        decide(&facts, &bindings, |_| true),
        KeyDecision::Invoke {
            id: CommandId::DeleteObject,
            target: Some(tree.local),
        }
    );
    facts.focused = Some(viewport);
    facts.hovered = Some(tree);
    assert_eq!(
        decide(&facts, &bindings, |_| true),
        KeyDecision::Invoke {
            id: CommandId::DeleteObject,
            target: Some(viewport.local),
        }
    );
    set_keyboard(&mut facts, KeyboardOwner::Text);
    assert_eq!(decide(&facts, &bindings, |_| true), KeyDecision::Ignore);
    set_keyboard(&mut facts, KeyboardOwner::Editor);
    facts.focused = Some(targets()[1]);
    facts.hovered = None;
    assert_eq!(
        decide(&facts, &bindings, |_| true),
        KeyDecision::Invoke {
            id: CommandId::TimelineDelete,
            target: facts.focused.map(|t| t.local),
        }
    );
    facts.focused = Some(viewport);
    facts.held = true;
    assert_eq!(decide(&facts, &bindings, |_| true), KeyDecision::Consume);
}

#[test]
fn clipboard_and_select_all_prefer_keyboard_focus_and_leave_text_alone() {
    let [canvas, timeline, _] = targets();
    for (object, key) in [
        (CommandId::SelectAll, CommandId::TimelineSelectAll),
        (CommandId::CopyObjects, CommandId::TimelineCopy),
        (CommandId::PasteObjects, CommandId::TimelinePaste),
    ] {
        for (focused, hovered, id) in [(canvas, timeline, object), (timeline, canvas, key)] {
            let mut facts = facts();
            facts.focused = Some(focused);
            facts.hovered = Some(hovered);
            for options in [bindings(&[object, key]), bindings(&[key, object])] {
                assert_eq!(
                    decide(&facts, &options, |_| true),
                    KeyDecision::Invoke {
                        id,
                        target: Some(focused.local)
                    }
                );
                set_keyboard(&mut facts, KeyboardOwner::Text);
                assert_eq!(decide(&facts, &options, |_| true), KeyDecision::Ignore);
                set_keyboard(&mut facts, KeyboardOwner::Editor);
            }
        }
    }
}

#[test]
fn bone_transform_keys_follow_keyboard_focus_and_protect_text_and_capture() {
    let [canvas, other, _] = targets();
    let mut f = facts();
    f.hovered = Some(other);
    f.focused = Some(canvas);
    let mode = bindings(&[CommandId::BoneTranslate]);
    let group = bindings(&[CommandId::BoneKeyTransform]);
    for (id, map) in [
        (CommandId::BoneTranslate, &mode),
        (CommandId::BoneKeyTransform, &group),
    ] {
        assert_eq!(
            decide(&f, map, |_| true),
            KeyDecision::Invoke {
                id,
                target: Some(canvas.local)
            }
        );
        f.prefer_character_input = true;
        assert_eq!(decide(&f, map, |_| true), KeyDecision::Ignore);
        f.prefer_character_input = false;
        set_keyboard(&mut f, KeyboardOwner::Text);
        assert_eq!(decide(&f, map, |_| true), KeyDecision::Ignore);
        set_keyboard(&mut f, KeyboardOwner::Editor);
        f.capture = Some(CaptureFacts {
            target: canvas.local,
            cancel_key: CaptureCancelKey::Escape,
        });
        assert_eq!(decide(&f, map, |_| true), KeyDecision::Ignore);
        f.capture = None;
    }
    f.hovered = Some(canvas);
    let tree = LocalTarget::Panel(PanelKind::BoneTree);
    f.focused = Some(InputTarget::new(tree));
    assert_eq!(
        decide(&f, &mode, |_| true),
        KeyDecision::Invoke {
            id: CommandId::BoneTranslate,
            target: Some(tree)
        }
    );
    assert_eq!(decide(&f, &group, |_| true), KeyDecision::Ignore);
}

#[test]
fn bone_transform_exits_follow_the_canvas_after_a_tree_shortcut() {
    let mut canvas = targets()[0];
    canvas.bone_transform = true;
    let mut f = facts();
    f.focused = Some(canvas);
    f.hovered = Some(InputTarget::new(LocalTarget::Panel(PanelKind::BoneTree)));
    for id in [CommandId::SelectTool, CommandId::CancelGesture] {
        f.escape = id == CommandId::CancelGesture;
        let keys = bindings(&[id]);
        assert_eq!(
            decide(&f, &keys, |_| true),
            KeyDecision::Invoke {
                id,
                target: Some(canvas.local)
            }
        );
        f.held = true;
        assert_eq!(decide(&f, &keys, |_| true), KeyDecision::Consume);
        f.held = false;
    }
}

#[test]
fn bone_parent_and_ik_only_follow_editor_focus_on_canvas_or_bone_tree() {
    let [canvas, timeline, properties] = targets();
    let tree = InputTarget::new(LocalTarget::Panel(PanelKind::BoneTree));
    for id in [CommandId::SetBoneParent, CommandId::StartIk] {
        let bindings = bindings(&[id]);
        let route = |snapshot: &KeyFacts| decide(snapshot, &bindings, |_| true);
        let mut f = facts();
        f.hovered = Some(canvas);
        for other in [
            timeline,
            properties,
            InputTarget::new(LocalTarget::Panel(PanelKind::PartsTree)),
        ] {
            f.focused = Some(other);
            assert_eq!(route(&f), KeyDecision::Ignore);
        }
        for target in [tree, canvas] {
            f.focused = Some(target);
            f.hovered = Some(properties);
            assert_eq!(
                route(&f),
                KeyDecision::Invoke {
                    id,
                    target: Some(target.local)
                }
            );
            f.held = true;
            assert_eq!(route(&f), KeyDecision::Consume);
            f.held = false;
            f.prefer_character_input = true;
            assert_eq!(route(&f), KeyDecision::Ignore);
            f.prefer_character_input = false;
            f.capture = Some(CaptureFacts {
                target: canvas.local,
                cancel_key: CaptureCancelKey::Escape,
            });
            assert_eq!(route(&f), KeyDecision::Ignore);
            f.capture = None;
            for owner in [KeyboardOwner::Text, KeyboardOwner::Control] {
                set_keyboard(&mut f, owner);
                assert_eq!(route(&f), KeyDecision::Ignore);
            }
            set_keyboard(&mut f, KeyboardOwner::Editor);
        }
    }
}

#[test]
fn key_selection_needs_focus_and_wins_over_a_disjoint_hover_binding() {
    use CommandId::*;
    let [canvas, timeline, properties] = targets();
    let both = bindings(&[ViewportKeySelection, TimelineKeySelection]);
    let mut f = facts();
    for (focus, hover, id, other) in [
        (canvas, timeline, ViewportKeySelection, TimelineNextFrame),
        (timeline, canvas, TimelineKeySelection, SelectTool),
    ] {
        f.hovered = Some(hover);
        f.focused = Some(focus);
        for map in [&both, &bindings(&[other, id])] {
            assert_eq!(
                decide(&f, map, |_| true),
                KeyDecision::Invoke {
                    id,
                    target: Some(focus.local)
                }
            );
            f.held = true;
            assert_eq!(decide(&f, map, |_| true), KeyDecision::Consume);
            f.held = false;
        }
        f.prefer_character_input = true;
        assert_eq!(decide(&f, &both, |_| true), KeyDecision::Ignore);
        f.prefer_character_input = false;
        for owner in [KeyboardOwner::Text, KeyboardOwner::Control] {
            set_keyboard(&mut f, owner);
            assert_eq!(decide(&f, &both, |_| true), KeyDecision::Ignore);
        }
        set_keyboard(&mut f, KeyboardOwner::Editor);
        f.capture = Some(CaptureFacts {
            target: focus.local,
            cancel_key: CaptureCancelKey::Escape,
        });
        assert_eq!(decide(&f, &both, |_| true), KeyDecision::Ignore);
        f.capture = None;
        for target in [None, Some(properties)] {
            f.focused = target;
            assert_eq!(decide(&f, &both, |_| true), KeyDecision::Ignore);
        }
    }
}
