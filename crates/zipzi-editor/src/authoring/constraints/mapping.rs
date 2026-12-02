use super::*;
use gpui_kit::component::{Sizable, button::Button};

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
fn mapping(from: TransformProperty, to: TransformProperty) -> TransformMapping {
    TransformMapping {
        from,
        to,
        origin: 0.,
        offset: 0.,
        scale: 1.,
        max: 100.,
    }
}

#[derive(Clone)]
struct Source {
    component: TransformProperty,
}
impl Render for Source {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().p_1().child(name(self.component))
    }
}

fn update(
    view: &mut EditorView,
    cx: &mut Context<EditorView>,
    run: impl FnOnce(&mut Vec<TransformMapping>),
) {
    view.update_constraint(cx, |d, doc| {
        let ConstraintKind::Transform { mappings, .. } = &mut d.record.kind else {
            return Ok(());
        };
        run(mappings);
        if mappings.is_empty() {
            d.preview = None;
            d.step = Step::Review;
            return Ok(());
        }
        d.prepare(doc)
    });
}

pub(super) fn editor(
    mappings: &[TransformMapping],
    owner: WeakEntity<EditorView>,
) -> impl IntoElement {
    let mut form = div().flex().flex_col().gap_1();
    for (idx, label, components) in [
        (
            0usize,
            t!("skeletal.follow_rotation"),
            vec![TransformProperty::Rotate],
        ),
        (
            1,
            t!("skeletal.follow_position"),
            vec![TransformProperty::X, TransformProperty::Y],
        ),
        (2, t!("skeletal.custom_mapping"), vec![]),
    ] {
        let owner = owner.clone();
        form = form.child(
            Button::new(("mapping-preset", idx))
                .small()
                .label(label)
                .on_click(move |_, _, cx| {
                    _ = owner.update(cx, |view, cx| {
                        update(view, cx, |rows| {
                            *rows = components.iter().map(|p| mapping(*p, *p)).collect()
                        })
                    });
                }),
        );
    }
    for (i, m) in mappings.iter().enumerate() {
        let owner = owner.clone();
        form = form.child(
            div()
                .flex()
                .items_center()
                .child(format!("{} → {}", name(m.from), name(m.to)))
                .child(
                    Button::new(("mapping-remove", i))
                        .xsmall()
                        .label("×")
                        .accessibility_label(t!("skeletal.remove_mapping"))
                        .on_click(move |_, _, cx| {
                            _ = owner.update(cx, |view, cx| {
                                update(view, cx, |rows| {
                                    if i < rows.len() {
                                        rows.remove(i);
                                    }
                                })
                            });
                        }),
                ),
        );
    }
    form = form.child(t!("skeletal.drag_mapping"));
    let mut from = div().flex_1().flex().flex_col();
    let mut to = div().flex_1().flex().flex_col();
    for (i, p) in COMPONENTS.into_iter().enumerate() {
        from = from.child(
            div()
                .id(("mapping-from", i))
                .p_1()
                .child(name(p))
                .on_drag(Source { component: p }, move |s, _, _, cx| {
                    cx.new(|_| s.clone())
                }),
        );
        let owner = owner.clone();
        to = to.child(
            div()
                .id(("mapping-to", i))
                .p_1()
                .child(name(p))
                .drag_over::<Source>(|s, _, _, cx| {
                    use gpui_kit::component::ActiveTheme;
                    s.bg(cx.theme().accent)
                })
                .on_drop(move |s: &Source, _, cx| {
                    _ = owner.update(cx, |view, cx| {
                        update(view, cx, |rows| rows.push(mapping(s.component, p)))
                    });
                }),
        );
    }
    form.child(div().flex().gap_2().child(from).child(to))
}
