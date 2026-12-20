use super::*;
use gpui_kit::component::{Icon, tooltip::Tooltip};

const HEIGHT: f32 = 22.;

// Each piece stretches to the row's actual height. Closing a branch removes
// its leaves without measuring or redrawing a separate canvas of connectors.
fn fork(first: bool, last: bool, active: bool, cx: &App) -> Div {
    let color = if active {
        cx.theme().primary
    } else {
        cx.theme().border
    };
    div()
        .flex()
        .flex_col()
        .w(compact::rem(14.))
        .flex_shrink_0()
        .child(
            div()
                .h(compact::rem(HEIGHT / 2.))
                .border_color(color)
                .border_b_1()
                .when(!first, |d| d.border_l_1()),
        )
        .when(!last, |d| {
            d.child(div().flex_1().border_l_1().border_color(cx.theme().border))
        })
}

fn stub(cx: &App) -> Div {
    div()
        .w(compact::rem(12.))
        .flex_shrink_0()
        .h(compact::rem(HEIGHT / 2.))
        .border_b_1()
        .border_color(cx.theme().border)
}

fn label(text: String) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(text)
}

pub(super) struct Graph<'a> {
    pub branches: &'a [Branch],
    pub source: Option<Node>,
    pub motion: Option<(&'a TimelineProjection, f32)>,
    pub inspected: Option<&'a ObjectRef>,
    pub actions: Actions,
}

impl Graph<'_> {
    fn selected(&self, node: &Node) -> bool {
        self.inspected.is_some() && node.object.as_ref() == self.inspected
    }

    fn defaults(&self, view: &TimelineViewState) -> HashSet<String> {
        if self.motion.is_some() {
            let preferred = self
                .branches
                .iter()
                .find(|b| view.focused_call.as_ref() == Some(&b.node.key))
                .or_else(|| {
                    self.branches
                        .iter()
                        .find(|b| b.outputs.iter().any(|n| self.selected(n)))
                })
                .or_else(|| self.branches.first());
            return preferred.map(Branch::key).into_iter().collect();
        }
        self.branches
            .iter()
            .filter(|b| {
                !matches!(b.kind, Kind::Shapes) || b.outputs.iter().any(|n| self.selected(n))
            })
            .map(Branch::key)
            .collect()
    }

    fn port(&self, node: &Node, detail: &str, cx: &App) -> Div {
        let active = self.selected(node);
        let hint = format!("{}  {detail}", node.label);
        let text = div()
            .id(SharedString::from(format!("flow-node-{}", node.key)))
            .test_support()
            .flex()
            .items_center()
            .h_full()
            .flex_1()
            .min_w_0()
            .px_2()
            .gap_2()
            .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
            .when_some(node.object.clone(), |d, o| {
                d.cursor_pointer()
                    .hover(|d| d.bg(cx.theme().primary.opacity(0.09)))
                    .on_click(self.actions.inspect(o))
            })
            .child(label(node.label.clone()))
            .when(!detail.is_empty(), |d| {
                d.child(
                    div()
                        .max_w(compact::rem(164.))
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .overflow_hidden()
                        .text_color(if active {
                            cx.theme().primary
                        } else {
                            cx.theme().muted_foreground
                        })
                        .child(detail.to_owned()),
                )
            });
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .h(compact::rem(HEIGHT))
            .items_center()
            .rounded_sm()
            .when(active, |d| d.bg(cx.theme().primary.opacity(0.12)))
            .child(text)
            .when_some(node.open.clone(), |d, open| {
                d.child(self.actions.open(&node.key, open))
            })
    }
    fn active(&self, branch: &Branch) -> bool {
        self.selected(&branch.node)
            || branch
                .inputs
                .iter()
                .chain(&branch.outputs)
                .any(|n| self.selected(n))
    }

    fn call_card(
        &self,
        branch: &Branch,
        caption: String,
        call_width: f32,
        disclosure: Option<Rc<HashSet<String>>>,
        cx: &Context<FunctionEditor>,
    ) -> Div {
        let node = &branch.node;
        let active = self.active(branch);

        let show = disclosure
            .as_ref()
            .is_some_and(|open| open.contains(&branch.key()));
        let hint = format!("{}  {caption}", node.label);
        let id = if matches!(branch.kind, Kind::Local) {
            "flow-local".into()
        } else {
            format!("flow-node-{}", node.key)
        };
        let mut title = div()
            .id(SharedString::from(id))
            .test_support()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_1()
            .px_1()
            .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx));
        if let Some(initial) = disclosure {
            let key = branch.key();
            title = title
                .cursor_pointer()
                .hover(|d| d.bg(cx.theme().primary.opacity(0.08)))
                .child(
                    Icon::new(if show {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .xsmall(),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_view(
                        |v| {
                            let expanded = v
                                .connection_branches
                                .get_or_insert_with(|| (*initial).clone());
                            if !expanded.remove(&key) {
                                expanded.insert(key.clone());
                            }
                        },
                        cx,
                    )
                }));
        } else if let Some(object) = &node.object {
            title = title
                .cursor_pointer()
                .on_click(self.actions.inspect(object.clone()));
        }
        let title = title
            .child(label(node.label.clone()).font_weight(FontWeight::MEDIUM))
            .when(!caption.is_empty(), |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .text_color(cx.theme().muted_foreground)
                        .child(caption),
                )
            });
        div()
            .flex()
            .items_center()
            .h(compact::rem(HEIGHT))
            .flex_shrink_0()
            .w(compact::rem(call_width))
            .rounded_md()
            .border_1()
            .border_color(if active {
                cx.theme().primary
            } else {
                cx.theme().border
            })
            .bg(cx.theme().primary.opacity(if active {
                0.13
            } else if show {
                0.075
            } else {
                0.025
            }))
            .child(title)
            .when_some(node.open.clone(), |d, open| {
                d.child(self.actions.open(&node.key, open))
            })
    }
}

impl FunctionEditor {
    pub(super) fn connection_graph(
        &self,
        graph: Graph<'_>,
        model: &DocumentState,
        cx: &Context<Self>,
    ) -> AnyElement {
        if graph.branches.is_empty() {
            return div()
                .child(t!("timeline.no_dependencies").into_owned())
                .into_any_element();
        }
        let expanded = self
            .view
            .connection_branches
            .clone()
            .unwrap_or_else(|| graph.defaults(&self.view));
        let sampled = graph.motion.filter(|_| {
            graph
                .branches
                .iter()
                .any(|b| matches!(b.kind, Kind::Call(_)) && expanded.contains(&b.key()))
        });
        let samples = sampled.map(|(p, at)| {
            model.sample_motion_calls(&p.clip_id, at).map(|rows| {
                rows.into_iter()
                    .map(|(a, v)| (a.id.as_str(), (a, v)))
                    .collect::<HashMap<_, _>>()
            })
        });
        let inputs = graph.motion.map(|(p, at)| {
            let mut inputs = p.context.fixed.clone();
            inputs.insert(p.context.axis.id.clone(), at);
            (p, inputs)
        });
        let mut layout = div()
            .id("flow-branches")
            .flex()
            .text_xs()
            .w_full()
            .flex_shrink_0()
            .overflow_x_scroll();
        if let Some(source) = &graph.source {
            let chip = div()
                .id(SharedString::from(format!("flow-node-{}", source.key)))
                .test_support()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                // Moving across a digit boundary must not shift all the calls.
                .when(graph.motion.is_some(), |d| d.min_w(compact::rem(86.)))
                .h(compact::rem(HEIGHT))
                .px_2()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().primary)
                .bg(cx.theme().primary.opacity(0.10))
                .when_some(source.object.clone(), |d, o| {
                    d.cursor_pointer().on_click(graph.actions.inspect(o))
                })
                .child(source.label.clone());
            layout = layout.child(chip).child(stub(cx));
        }
        let has_inputs = graph.branches.iter().any(|b| !b.inputs.is_empty());
        let input_width = if self.header_compact { 152. } else { 218. };
        let call_width = match (graph.motion.is_some(), self.header_compact) {
            (true, true) => 238.,
            (true, false) => 326.,
            (false, true) => 158.,
            (false, false) => 225.,
        };
        let fixed_width = call_width + if has_inputs { input_width } else { 0. };
        let mut list = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(compact::rem(fixed_width + 225.))
            .max_w(compact::rem(fixed_width + 398.));
        let expanded = Rc::new(expanded);
        for (i, branch) in graph.branches.iter().enumerate() {
            let key = branch.key();
            let node = &branch.node;
            let toggle = !branch.outputs.is_empty()
                && (graph.motion.is_some()
                    || branch.outputs.len() > 1
                    || matches!(branch.kind, Kind::Shapes));
            let show = !toggle || expanded.contains(&key);
            let mut group = div().id(("flow-group", i)).w_full().flex().flex_shrink_0();
            if graph.source.is_some() {
                group = group.child(fork(
                    i == 0,
                    i + 1 == graph.branches.len(),
                    graph.active(branch),
                    cx,
                ));
            }
            if has_inputs {
                let mut ports = div()
                    .flex()
                    .flex_col()
                    .w(compact::rem(input_width))
                    .flex_shrink_0();
                for (j, input) in branch.inputs.iter().enumerate() {
                    ports = ports.child(
                        div()
                            .id(("flow-in", j))
                            .flex()
                            .items_center()
                            .child(graph.port(input, &input.detail, cx))
                            .child("→"),
                    );
                }
                group = group.child(ports);
            }
            let caption = match (&branch.kind, &inputs) {
                (Kind::Call(Some(clock)), Some((p, args))) => clock
                    .timing(model, p, &node.key, args, self.header_compact)
                    .unwrap_or_else(|| "—".into()),
                _ => node.detail.clone(),
            };
            group = group.child(graph.call_card(
                branch,
                caption,
                call_width,
                toggle.then(|| expanded.clone()),
                cx,
            ));
            let mut targets = div()
                .flex()
                .flex_col()
                .min_w_0()
                .flex_1()
                .pb(compact::rem(3.));
            if !branch.outputs.is_empty() || graph.motion.is_some() {
                group = group.child(stub(cx));
                if !show || branch.outputs.is_empty() {
                    targets = targets.child(
                        div()
                            .flex()
                            .items_center()
                            .h(compact::rem(HEIGHT))
                            .px_2()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "{} · {}",
                                t!("timeline.flow_targets"),
                                branch.outputs.len()
                            )),
                    );
                } else {
                    for (j, target) in branch.outputs.iter().enumerate() {
                        let value = match (&branch.kind, &samples) {
                            (Kind::Call(_), Some(Ok(rows))) => rows
                                .get(target.key.as_str())
                                .and_then(|(app, sample)| motion::readout(model, app, sample))
                                .unwrap_or_else(|| "—".into()),
                            (Kind::Call(_), Some(Err(_))) => {
                                t!("timeline.flow_failed").into_owned()
                            }
                            _ => target.detail.clone(),
                        };
                        targets = targets.child(
                            div()
                                .id(("flow-out", j))
                                .flex()
                                .flex_shrink_0()
                                .child(fork(
                                    j == 0,
                                    j + 1 == branch.outputs.len(),
                                    graph.selected(target),
                                    cx,
                                ))
                                .child(graph.port(target, &value, cx)),
                        );
                    }
                }
            }
            list = list.child(group.child(targets));
        }
        layout.child(list).into_any_element()
    }
}
