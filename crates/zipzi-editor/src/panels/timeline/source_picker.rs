//! Opened from the property itself. Resolve candidates on menu open and
//! never retain a query over a document change or an inspection change.
use super::*;
use crate::ui::form_dialog::{self, FormDialogOptions, FormDialogState, FormDialogView};
use gpui_kit::component::input::Input;
use zipzi_core::{
    document::ExpressionBlend as Blend,
    function::{CHARACTER_INSTANCE, FunctionEdit, FunctionValue, PropertyAddress, Unit},
    state::ContentId,
};
use zipzi_editor_core::{EditTarget, InspectionContextToken};

#[derive(Clone)]
struct Location {
    owner: WeakEntity<EditorView>,
    doc: DocumentId,
    revision: ContentId,
    token: InspectionContextToken,
    address: PropertyAddress,
}

impl Location {
    fn valid(&self, host: &EditorView) -> bool {
        let e = &host.editor;
        e.active_id() == Some(self.doc)
            && e.inspection_context_token() == Some(self.token)
            && matches!(
                e.edit_target(),
                EditTarget::Setup
                    | EditTarget::Character
                    | EditTarget::Definition
                    | EditTarget::Motion
            )
            && e.document()
                .is_some_and(|doc| doc.skeletal_document().content_id() == self.revision)
    }
}

pub(crate) fn menu(
    mut menu: PopupMenu,
    owner: WeakEntity<EditorView>,
    address: PropertyAddress,
    w: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(host) = owner.upgrade() else {
        return menu;
    };
    let e = &host.read(cx).editor;
    let (Some(doc), Some(id), Some(token)) =
        (e.document(), e.active_id(), e.inspection_context_token())
    else {
        return menu;
    };
    let at = Location {
        owner,
        doc: id,
        revision: doc.skeletal_document().content_id(),
        token,
        address,
    };
    if !at.valid(host.read(cx)) {
        return menu;
    }
    menu = compact::menu(menu).scrollable(true);
    page(menu, at, 0, w, cx)
}

// PopupMenu builds nested menus eagerly. Defer validation of other
// destinations and subsequent pages until their rows become visible.
pub(super) fn deferred(
    menu: PopupMenu,
    cx: &Context<PopupMenu>,
    build: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> PopupMenu {
    let view = cx.weak_entity();
    let pending = std::cell::RefCell::new(Some(build));
    menu.item(
        PopupMenuItem::element(move |w, cx| {
            if let Some(build) = pending.take() {
                let view = view.clone();
                w.defer(cx, move |w, cx| {
                    let _ = view.update(cx, |m, cx| m.rebuild(w, cx, build));
                });
            }
            div().child("…")
        })
        .disabled(true),
    )
}

fn page(
    mut menu: PopupMenu,
    at: Location,
    offset: usize,
    w: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(host) = at.owner.upgrade() else {
        return menu;
    };
    if !at.valid(host.read(cx)) {
        return menu;
    }
    let doc = host.read(cx).editor.document().unwrap();
    let model = doc.skeletal_document();
    let page = match model.function_connections(&at.address, offset, 16) {
        Ok(p) => p,
        Err(err) => return menu.item(PopupMenuItem::new(err.message).disabled(true)),
    };
    let slot = page.slot;
    let name = |v: &FunctionValue| drivers::source_name(&model, slot.owner(), v);
    let old = slot
        .current
        .as_ref()
        .map_or_else(|| t!("timeline.constraint_setup").into_owned(), name);
    let tracks = slot
        .tracks
        .iter()
        .filter_map(|id| model.motion(id).map(|m| m.name.clone()))
        .collect::<Vec<_>>()
        .join(", ");
    let summary = if tracks.is_empty() {
        old.clone()
    } else {
        format!(
            "{old} · {} {tracks}",
            t!("timeline.constraint_track_priority")
        )
    };
    let item =
        |key: String, label: String, source: Option<FunctionValue>, mapping: Option<Unit>| {
            let at = at.clone();
            let key = SharedString::from(key);
            let title = label.clone();
            let generated = if mapping.is_some() {
                Some(t!("timeline.scalar_remap"))
            } else if matches!(at.address, PropertyAddress::State { .. }) {
                match &source {
                    Some(FunctionValue::Input { .. }) => Some(t!("timeline.scalar_identity")),
                    Some(FunctionValue::Constant { .. }) => Some(t!("timeline.scalar_constant")),
                    _ => None,
                }
            } else {
                None
            };
            let mut desc = format!("{summary} → {label} · {}", scalar::unit_name(slot.unit));
            if let Some(op) = generated {
                desc.push_str(&format!("   + {op}"))
            }
            PopupMenuItem::element(move |_, _| {
                div().id(key.clone()).test_support().child(label.clone())
            })
            .on_click(move |_, w, cx| {
                Review::open(
                    at.clone(),
                    title.clone(),
                    desc.clone(),
                    source.clone(),
                    mapping,
                    w,
                    cx,
                )
            })
        };
    if offset == 0 {
        if let Some(FunctionValue::Output { call, .. }) = &slot.current
            && let Some(target) = model.function_calls(slot.owner()).find(|c| &c.id == call)
            && model.function_catalog().contains_key(&target.function_id)
        {
            let definition = target.function_id.clone();
            let place = at.clone();
            menu = menu.item(
                PopupMenuItem::new(format!("{} · {old}", t!("timeline.open_source"))).on_click(
                    move |_, w, cx| {
                        let _ = place.owner.update(cx, |host, cx| {
                            if place.valid(host)
                                && host.prepare_property_inputs(place.doc, w, cx)
                                && place.valid(host)
                            {
                                let result =
                                    host.editor.open_property_definition(place.doc, &definition);
                                host.complete_edit(result, cx);
                            }
                        });
                    },
                ),
            );
        }
        let start = match slot.current.as_ref() {
            Some(FunctionValue::Constant { value, .. }) => *value,
            Some(FunctionValue::Output { call, .. }) => model
                .function_calls(slot.owner())
                .find(|c| &c.id == call)
                .and_then(|c| match model.function_definition(&c.function_id) {
                    Some(zipzi_core::function::FunctionDef::ScalarOp(
                        zipzi_core::function::ScalarOp::Constant { value, .. },
                    )) => Some(*value),
                    _ => None,
                })
                .or(slot.setup)
                .unwrap_or(0.),
            _ => slot.setup.unwrap_or(0.),
        };
        menu = menu.item(item(
            "property-fixed".into(),
            t!("timeline.call_fixed").into_owned(),
            Some(FunctionValue::Constant {
                unit: slot.unit,
                value: start,
            }),
            None,
        ));
        if slot.current.is_some()
            && !matches!(
                slot.disconnect,
                zipzi_core::function::DisconnectPolicy::Replace
            )
        {
            menu = menu.item(item(
                "property-disconnect".into(),
                t!("timeline.source_disconnect").into_owned(),
                None,
                None,
            ));
        }
    }
    for (i, source) in page.records.iter().enumerate() {
        if slot.current.as_ref() == Some(&source.value) {
            continue;
        }
        let label = format!(
            "{} · {}",
            name(&source.value),
            scalar::unit_name(source.unit)
        );
        if source.suggested_mapping.is_some() {
            menu = menu.item(item(
                format!("property-map-{}", offset + i),
                format!("{label} [0, 1] → {} [0, 1]", scalar::unit_name(slot.unit)),
                Some(source.value.clone()),
                Some(source.unit),
            ));
        } else if let Some(err) = &source.error {
            menu = menu.item(PopupMenuItem::new(format!("{label} · {}", err.code)).disabled(true));
        } else {
            menu = menu.item(item(
                format!("property-source-{}", offset + i),
                label,
                Some(source.value.clone()),
                None,
            ));
        }
    }
    if let Some(next) = page.next_offset {
        menu = menu.submenu(
            t!("timeline.source_more").into_owned(),
            w,
            cx,
            move |m, _, cx| {
                let at = at.clone();
                deferred(m, cx, move |m, w, cx| self::page(m, at, next, w, cx))
            },
        );
    }
    menu
}

pub(crate) fn bone_sources(
    mut menu: PopupMenu,
    owner: WeakEntity<EditorView>,
    bone: &str,
    w: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(host) = owner.upgrade() else {
        return menu;
    };
    let Some(doc) = host.read(cx).editor.document() else {
        return menu;
    };
    let model = doc.skeletal_document();
    use zipzi_core::skeleton::BoneChannel;
    let mut options = vec![];
    for channel in BoneChannel::ALL {
        let apps = model
            .function_applications(CHARACTER_INSTANCE)
            .filter(|a| a.bone_channel() == Some((bone, channel)))
            .collect::<Vec<_>>();
        let name = format!("{channel:?} · {}", scalar::unit_name(channel.unit()));
        if apps.is_empty() || channel == BoneChannel::Rotation {
            options.push((
                format!("+ {name}"),
                PropertyAddress::State {
                    key: zipzi_core::function::PropertyKey::Bone {
                        bone: bone.into(),
                        channel,
                    },
                    application: None,
                    blend: None,
                },
            ));
        }
        for app in apps {
            options.push((
                format!("{name} · {}", app.id),
                PropertyAddress::State {
                    key: zipzi_core::function::PropertyKey::Bone {
                        bone: bone.into(),
                        channel,
                    },
                    application: Some(app.id.clone()),
                    blend: None,
                },
            ));
            options.push((
                format!(
                    "{channel:?} · {} · {}",
                    scalar::unit_name(Unit::Weight),
                    app.id
                ),
                PropertyAddress::ApplicationWeight {
                    application: app.id.clone(),
                },
            ));
        }
    }
    for (label, address) in options {
        let owner = owner.clone();
        menu = menu.submenu(label, w, cx, move |m, _, cx| {
            let (address, owner) = (address.clone(), owner.clone());
            deferred(m, cx, move |m, w, cx| self::menu(m, owner, address, w, cx))
        });
    }
    menu
}

pub(crate) fn constraint_sources(
    mut menu: PopupMenu,
    owner: WeakEntity<EditorView>,
    constraint: &str,
    w: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(host) = owner.upgrade() else {
        return menu;
    };
    let Some(doc) = host.read(cx).editor.document() else {
        return menu;
    };
    let model = doc.skeletal_document();
    let Some(record) = model.skeletal_constraint(constraint) else {
        return menu;
    };
    for (channel, _) in record.setup_channels() {
        let address = PropertyAddress::State {
            key: zipzi_core::function::PropertyKey::Constraint {
                constraint: constraint.into(),
                channel,
            },
            application: None,
            blend: None,
        };
        let owner = owner.clone();
        menu = menu.submenu(
            super::constraint_channel_name(channel),
            w,
            cx,
            move |m, _, cx| {
                let (address, owner) = (address.clone(), owner.clone());
                deferred(m, cx, move |m, w, cx| self::menu(m, owner, address, w, cx))
            },
        );
    }
    menu
}

pub(crate) fn parameter(
    menu: PopupMenu,
    host: &Entity<EditorView>,
    id: &str,
    w: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(doc) = host.read(cx).editor.document() else {
        return menu;
    };
    if !matches!(
        host.read(cx).editor.edit_target(),
        EditTarget::Setup | EditTarget::Character
    ) {
        return menu;
    }
    let model = doc.skeletal_document();
    let mut options = Vec::new();
    for app in model.function_applications(CHARACTER_INSTANCE) {
        if app.target.control_id().is_some_and(|p| p == id) {
            let blend = app.control_blend();
            let effective = model
                .function_program()
                .and_then(|p| p.character_mix(&app.output_id))
                .map(Blend::from)
                .unwrap_or(blend);
            let name = format!("{} · {}", control_links::mode(effective), app.id);
            options.push((
                name.clone(),
                PropertyAddress::State {
                    key: zipzi_core::function::PropertyKey::Parameter {
                        parameter: id.into(),
                    },
                    application: Some(app.id.clone()),
                    blend: Some(blend),
                },
            ));
            options.push((
                format!("{name} · {}", scalar::unit_name(Unit::Weight)),
                PropertyAddress::ApplicationWeight {
                    application: app.id.clone(),
                },
            ));
        }
    }
    for (unit, blend) in [
        (Unit::Control, Blend::Overwrite),
        (Unit::Ratio, Blend::Multiply),
    ] {
        options.push((
            format!("+ {}", scalar::unit_name(unit)),
            PropertyAddress::State {
                key: zipzi_core::function::PropertyKey::Parameter {
                    parameter: id.into(),
                },
                application: None,
                blend: Some(blend),
            },
        ));
    }
    let owner = host.downgrade();
    menu.submenu(
        t!("timeline.property_source").into_owned(),
        w,
        cx,
        move |mut m, w, cx| {
            for (label, address) in &options {
                let (address, owner) = (address.clone(), owner.clone());
                m = m.submenu(label.clone(), w, cx, move |m, _, cx| {
                    let (address, owner) = (address.clone(), owner.clone());
                    deferred(m, cx, move |m, w, cx| self::menu(m, owner, address, w, cx))
                });
            }
            m
        },
    )
}

struct Review {
    at: Location,
    state: FormDialogState,
    description: String,
    source: Option<FunctionValue>,
    mapping: Option<Unit>,
    input: Option<Entity<InputState>>,
    _events: Option<Subscription>,
}
impl Review {
    fn open(
        at: Location,
        title: String,
        description: String,
        source: Option<FunctionValue>,
        mapping: Option<Unit>,
        w: &mut Window,
        cx: &mut App,
    ) {
        let add = super::add::active(&at.owner, cx);
        if (w.has_active_dialog(cx) && add.is_none())
            || !at.owner.upgrade().is_some_and(|o| at.valid(o.read(cx)))
        {
            return;
        }
        let input = if let Some(FunctionValue::Constant { value, .. }) = source {
            let field = cx.new(|cx| InputState::new(w, cx).default_value(value.to_string()));
            field.update(cx, |i, cx| i.select_all(w, cx));
            Some(field)
        } else {
            None
        };
        let form = cx.new(|cx: &mut Context<Self>| {
            let mut state = FormDialogState::new(cx);
            state.set_validation(true, true);
            let events = input.as_ref().map(|field| {
                cx.subscribe_in(field, w, |this, _, event, w, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.state.edited();
                        cx.notify();
                    }
                    form_dialog::input_enter(event, w, cx);
                })
            });
            Self {
                at,
                state,
                source,
                mapping,
                description,
                input,
                _events: events,
            }
        });
        let view = form.read(cx);
        let initial_focus = view.input.as_ref().map_or_else(
            || view.state.cancel_focus.clone(),
            |field| field.read(cx).focus_handle(cx),
        );
        super::add::form(
            add,
            form,
            FormDialogOptions {
                title,
                submit_label: t!("timeline.apply_change").into(),
                footer_id: "property-source-footer",
                cancel_id: "property-source-cancel",
                submit_id: "property-source-apply",
                initial_focus,
            },
            w,
            cx,
        );
    }
}
impl FormDialogView for Review {
    fn dialog(&self) -> &FormDialogState {
        &self.state
    }
    fn dialog_mut(&mut self) -> &mut FormDialogState {
        &mut self.state
    }
    fn error_message(error: &anyhow::Error) -> String {
        error.to_string()
    }
    fn submit(&mut self, w: &mut Window, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let mut source = self.source.clone();
        if let (Some(input), Some(FunctionValue::Constant { value, .. })) =
            (&self.input, &mut source)
        {
            *value = input.read(cx).value().trim().parse()?;
        }
        let at = &self.at;
        at.owner.update(cx, |o, cx| -> anyhow::Result<()> {
            anyhow::ensure!(
                at.valid(o) && o.prepare_property_inputs(at.doc, w, cx) && at.valid(o),
                "{}",
                t!("timeline.call_stale")
            );
            let address = at.address.clone();
            let edit = if let Some(input) = self.mapping {
                FunctionEdit::MapProperty {
                    address,
                    source: source.ok_or_else(|| anyhow::anyhow!("Missing mapping input"))?,
                    input,
                    from: [0., 1.],
                    to: [0., 1.],
                }
            } else {
                FunctionEdit::SetProperty { address, source }
            };
            let plan = o.editor.document().unwrap().plan_function(edit)?;
            o.editor.execute_function(at.doc, &plan)?;
            o.redraw(cx);
            Ok(())
        })??;
        Ok(())
    }
}
impl Render for Review {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.state.focus)
            .flex()
            .flex_col()
            .gap_2()
            .child(self.description.clone())
            .when_some(self.input.as_ref(), |d, i| {
                d.child(Input::new(i).id("property-source-number"))
            })
            .when_some(self.state.error.clone(), |d, e| {
                d.child(div().text_color(cx.theme().red).child(e))
            })
    }
}
