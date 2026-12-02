use super::*;
use crate::ui::compact;
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        menu::DropdownMenu,
    },
};

const COMPONENTS: [TransformProperty; 6] = [
    TransformProperty::Rotate,
    TransformProperty::X,
    TransformProperty::Y,
    TransformProperty::ScaleX,
    TransformProperty::ScaleY,
    TransformProperty::ShearY,
];
fn name(p: TransformProperty) -> &'static str {
    match p {
        TransformProperty::Rotate => "R",
        TransformProperty::X => "X",
        TransformProperty::Y => "Y",
        TransformProperty::ScaleX => "SX",
        TransformProperty::ScaleY => "SY",
        TransformProperty::ShearY => "Shear Y",
    }
}
pub(super) fn mapping(from: TransformProperty, to: TransformProperty) -> TransformMapping {
    TransformMapping {
        from,
        to,
        origin: 0.,
        offset: 0.,
        scale: 1.,
        max: 100.,
    }
}
fn update(
    owner: &WeakEntity<EditorView>,
    cx: &mut App,
    run: impl FnOnce(&mut Vec<TransformMapping>),
) {
    _ = owner.update(cx, |view, cx| {
        view.update_constraint(cx, |d, doc| {
            let ConstraintKind::Transform { mappings, .. } = &mut d.record.kind else {
                return Ok(());
            };
            run(mappings);
            d.prepare(doc)
        })
    });
}

fn channel(
    i: usize,
    source: bool,
    p: TransformProperty,
    owner: WeakEntity<EditorView>,
) -> impl IntoElement {
    compact::button(Button::new((
        if source { "mapping-from" } else { "mapping-to" },
        i,
    )))
    .label(name(p))
    .accessibility_label(t!(if source {
        "constraint_fields.from"
    } else {
        "constraint_fields.to"
    }))
    .dropdown_menu(move |mut menu, _, _| {
        for component in COMPONENTS {
            let owner = owner.clone();
            menu = menu.item(
                PopupMenuItem::new(name(component))
                    .checked(component == p)
                    .on_click(move |_, _, cx| {
                        update(&owner, cx, |rows| {
                            if let Some(row) = rows.get_mut(i) {
                                if source {
                                    row.from = component;
                                } else {
                                    row.to = component;
                                }
                            }
                        });
                    }),
            );
        }
        menu
    })
}
pub(super) fn editor(
    mappings: &[TransformMapping],
    owner: WeakEntity<EditorView>,
    cx: &App,
) -> impl IntoElement {
    let presets = [
        ("skeletal.follow_rotation", &[TransformProperty::Rotate][..]),
        (
            "skeletal.follow_position",
            &[TransformProperty::X, TransformProperty::Y][..],
        ),
    ];
    let label = presets
        .iter()
        .find(|(_, keys)| {
            mappings.len() == keys.len()
                && mappings
                    .iter()
                    .zip(keys.iter())
                    .all(|(m, k)| m == &mapping(*k, *k))
        })
        .map_or("skeletal.custom_mapping", |(key, _)| *key);
    let preset_owner = owner.clone();
    let presets = compact::button(Button::new("constraint-mapping-preset"))
        .label(t!(label))
        .dropdown_menu(move |mut menu, _, _| {
            for (key, keys) in presets {
                let owner = preset_owner.clone();
                menu = menu.item(PopupMenuItem::new(t!(key)).checked(label == key).on_click(
                    move |_, _, cx| {
                        update(&owner, cx, |rows| {
                            *rows = keys.iter().map(|k| mapping(*k, *k)).collect()
                        })
                    },
                ));
            }
            menu
        });
    let add = owner.clone();
    let header = div()
        .flex()
        .items_center()
        .gap(compact::rem(compact::GAP))
        .child(presets)
        .child(
            compact::button(Button::new("constraint-mapping-add"))
                .ghost()
                .icon(IconName::Plus)
                .tooltip(t!("skeletal.add_mapping"))
                .accessibility_label(t!("skeletal.add_mapping"))
                .on_click(move |_, _, cx| {
                    update(&add, cx, |rows| {
                        rows.push(mapping(
                            TransformProperty::Rotate,
                            TransformProperty::Rotate,
                        ))
                    })
                }),
        );
    let mut form = div().flex().flex_col().child(compact::property_row(
        t!("skeletal.mapping_row"),
        header,
        cx,
    ));
    for (i, m) in mappings.iter().enumerate() {
        let mut row = div()
            .flex()
            .items_center()
            .gap(compact::rem(compact::GAP))
            .child(channel(i, true, m.from, owner.clone()))
            .child("→")
            .child(channel(i, false, m.to, owner.clone()));
        if mappings.len() > 1 {
            let w = owner.clone();
            row = row.child(
                compact::button(Button::new(("mapping-remove", i)))
                    .ghost()
                    .icon(IconName::X)
                    .tooltip(t!("skeletal.remove_mapping"))
                    .accessibility_label(t!("skeletal.remove_mapping"))
                    .on_click(move |_, _, cx| {
                        update(&w, cx, |rows| {
                            if i < rows.len() {
                                rows.remove(i);
                            }
                        })
                    }),
            );
        }
        form = form.child(compact::property_row(
            format!("{} {}", t!("skeletal.mapping_row"), i + 1),
            row,
            cx,
        ));
    }
    form
}
