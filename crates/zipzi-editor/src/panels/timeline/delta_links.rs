//! The table is shared. The ordered attenuation inputs belong to each delta call.
use super::{
    calls::{Address, Field, confirm_operation},
    control_functions::grid_row,
    *,
};
use zipzi_core::{BlendConstraintMix as Mix, state::DocumentState};

fn mode(mix: Mix) -> String {
    match mix {
        Mix::Minimum => t!("timeline.delta_minimum"),
        Mix::Multiply => t!("workspace.blend_multiply"),
    }
    .into_owned()
}

impl FunctionEditor {
    pub(super) fn delta_links(&self, channels: &mut Channels, model: &DocumentState, at: &Address) {
        if !channels.inspector {
            return;
        }
        let axis = &at.view.axis.id;
        for (index, id) in model.blend_binding_order().iter().enumerate() {
            let Some(b) = model.blend_binding(id) else {
                continue;
            };
            let Some(table) = model.blend_key_table(&b.key_table_id) else {
                continue;
            };
            if table.parameter_id != *axis
                && !b.constraint_ids.iter().any(|c| {
                    model
                        .blend_constraint(c)
                        .is_some_and(|c| c.parameter_id == *axis)
                })
            {
                continue;
            }
            let target = model
                .mesh(&b.target_id)
                .map(|m| &m.name)
                .or_else(|| model.part(&b.target_id).map(|p| &p.name))
                .or_else(|| model.transform(&b.target_id).map(|t| &t.name))
                .filter(|s| !s.is_empty())
                .unwrap_or(&b.target_id);
            let label = format!("Δ {} · {target}", index + 1);
            let key = format!("delta-mix-{id}");
            let current = b.constraint_mix;
            let (doc, owner, address, links, binding) = (
                model.clone(),
                self.owner.clone(),
                at.clone(),
                b.constraint_ids.clone(),
                id.clone(),
            );
            let button = compact::button(Button::new(SharedString::from(key)))
                .label(format!(
                    "{} · {} ({})",
                    t!("timeline.delta_constraints"),
                    mode(current),
                    links.len()
                ))
                .dropdown_menu(move |menu, _, _| {
                    let item = |menu: PopupMenu,
                                key: String,
                                label: String,
                                checked: bool,
                                mix: Mix,
                                ids: Vec<String>| {
                        let key = SharedString::from(key);
                        let (owner, address, binding) =
                            (owner.clone(), address.clone(), binding.clone());
                        menu.item(
                            PopupMenuItem::element(move |_, _| {
                                div().id(key.clone()).test_support().child(label.clone())
                            })
                            .checked(checked)
                            .on_click(move |_, w, cx| {
                                let (binding, ids) = (binding.clone(), ids.clone());
                                confirm_operation(
                                    owner.clone(),
                                    address.clone(),
                                    String::new(),
                                    String::new(),
                                    Field::Immediate,
                                    move |doc, _| doc.plan_delta_links(&binding, mix, ids.clone()),
                                    w,
                                    cx,
                                );
                            }),
                        )
                    };
                    let mut menu = compact::menu(menu).scrollable(true);
                    for mix in [Mix::Minimum, Mix::Multiply] {
                        menu = item(
                            menu,
                            format!("delta-mode-{binding}-{mix:?}"),
                            mode(mix),
                            mix == current,
                            mix,
                            links.clone(),
                        );
                    }
                    for (n, id) in doc.blend_constraint_order().iter().enumerate() {
                        let Some(c) = doc.blend_constraint(id) else {
                            continue;
                        };
                        let param = doc.parameter(&c.parameter_id).map_or(id, |p| &p.name);
                        let mut next = links.clone();
                        let order = if let Some(slot) = links.iter().position(|l| l == id) {
                            next.remove(slot);
                            format!("{} · ", slot + 1)
                        } else {
                            next.push(id.clone());
                            String::new()
                        };
                        menu = item(
                            menu,
                            format!("delta-constraint-{binding}-{id}"),
                            format!("{order}{param}  #{}", n + 1),
                            links.contains(id),
                            current,
                            next,
                        );
                    }
                    menu
                });
            channels.properties(
                id,
                &label,
                div().truncate().child(label.clone()),
                grid_row(30.).child(button),
            );
        }
    }
}
