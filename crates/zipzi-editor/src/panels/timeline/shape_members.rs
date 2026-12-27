//! One marker row per ordinary layout. Children address a single application
//! and never insert samples into the group as a side effect of a value edit.
use super::calls::{Address, Field, confirm};
use super::*;
use zipzi_core::function::{Column, FunctionEdit, GridLayout};
use zipzi_editor_core::{GridRow, ParameterRowId, ParameterTimeline};

impl FunctionEditor {
    pub(super) fn shape_toggle(
        &self,
        document: DocumentId,
        row: &GridRow,
        cx: &mut Context<Self>,
    ) -> Option<Button> {
        if row.members.is_empty() {
            return None;
        }
        let id = (document, row.binding.clone());
        let open = self.expanded_shape.as_ref() == Some(&id);
        Some(
            tree::disclosure(format!("shape-expand-{}", row.binding), open)
                .tooltip(t!("timeline.shape_properties"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.expanded_shape = (!open).then(|| id.clone());
                    cx.notify();
                })),
        )
    }

    pub(super) fn shape_members(
        &self,
        channels: &mut Channels,
        document: DocumentId,
        view: &ParameterTimeline,
        n: usize,
        locked: bool,
        cx: &mut Context<Self>,
    ) {
        let row = &view.rows[n];
        if !self
            .expanded_shape
            .as_ref()
            .is_some_and(|(d, b)| *d == document && b == &row.binding)
        {
            return;
        }
        let source = view.source();
        for member in &row.members {
            channels.row(&format!("{} · {}", row.label, member.label), ROW, |_| {
                let edit = (|| {
                    if !view.has_keyform(n) {
                        return None;
                    }
                    let host = self.owner.upgrade()?;
                    let editor = &host.read(cx).editor;
                    let model = editor.document()?.skeletal_document();
                    let samples = view
                        .cell(n)?
                        .coordinates()
                        .iter()
                        .map(|c| (c.axis.clone(), c.sample.clone()))
                        .collect();
                    let scene = member.property.scene_scalar().is_some();
                    let value = if scene {
                        model
                            .shape_scalar(&row.binding, &member.property, &samples)
                            .ok()?
                    } else {
                        let table = &model.mesh_shape(&row.binding)?.definition;
                        let Column::Scalar { values, .. } = table.outputs.get(&member.output)?
                        else {
                            return None;
                        };
                        values[GridLayout::new(&table.axes)
                            .resolve_address(&samples, values.len())
                            .ok()?] as f64
                    };
                    let property = member.property.clone();
                    let binding = row.binding.clone();
                    let address = Address {
                        parameter_source: Some(source),
                        target: editor.inspection_context_token()?,
                        document,
                        view: view.context.clone().into(),
                        at: view.cursor,
                        revision: model.content_id(),
                    };
                    let owner = self.owner.clone();
                    let application = member.application.clone();
                    let title = member.label.clone();
                    use zipzi_core::document::MeshAppearanceChannel as C;
                    use zipzi_core::function::PropertyKey as K;
                    let field = match &property {
                        K::MeshAppearance {
                            channel: C::Opacity,
                            ..
                        }
                        | K::WarpAppearance {
                            channel: C::Opacity,
                            ..
                        } => Field::Number(value as f32, 0., f32::MAX),
                        K::Bone {
                            channel:
                                zipzi_core::skeleton::BoneChannel::X
                                | zipzi_core::skeleton::BoneChannel::Y,
                            ..
                        } => Field::Name(value.to_string()),
                        K::Bone {
                            channel: zipzi_core::skeleton::BoneChannel::Opacity,
                            ..
                        } => Field::Number(value as f32, 0., f32::MAX),
                        K::Bone { channel, .. } if channel.appearance().is_some() => {
                            Field::Number(value as f32, 0., 1.)
                        }
                        K::Bone { .. } | K::PartOrder { .. } if !property.is_reflection() => {
                            Field::Number(value as f32, f32::MIN, f32::MAX)
                        }
                        _ => Field::Number(value as f32, 0., 1.),
                    };
                    let shared = member.shared && !scene;
                    let output = member.output.clone();
                    let readers = if shared {
                        model.mesh_table_readers(&binding, Some(&output)).ok()?
                    } else {
                        vec![]
                    };
                    let description = if shared {
                        let affected = readers
                            .iter()
                            .map(|a| {
                                row.members
                                    .iter()
                                    .find(|m| m.application == a.id)
                                    .map(|m| format!("{} · {}", row.label, m.label))
                                    .unwrap_or_else(|| format!("{} · {:?}", a.id, a.target))
                            })
                            .collect::<Vec<_>>()
                            .join(", ");
                        format!("{} · {}", t!("timeline.shared_grid"), affected)
                    } else {
                        t!("timeline.with_shape").into_owned()
                    };
                    let id = if scene {
                        format!("{binding}-{}", member.label)
                    } else {
                        application.clone()
                    };
                    Some(
                        Button::new(SharedString::from(format!("shape-value-{id}")))
                            .ghost()
                            .xsmall()
                            .label(format!("{value:.3}"))
                            .tooltip(description.clone())
                            .disabled(locked || (member.shared && scene) || view.linked_preview)
                            .on_click(move |_, w, cx| {
                                let application = application.clone();
                                let samples = samples.clone();
                                let property = property.clone();
                                let binding = binding.clone();
                                let output = output.clone();
                                let applications: Vec<_> =
                                    readers.iter().map(|a| a.id.clone()).collect();
                                confirm(
                                    owner.clone(),
                                    address.clone(),
                                    title.clone(),
                                    description.clone(),
                                    field.clone(),
                                    move |s| {
                                        if shared {
                                            return Ok(FunctionEdit::SetSharedScalar {
                                                binding: binding.clone(),
                                                output: output.clone(),
                                                applications: applications.clone(),
                                                samples: samples.clone(),
                                                value: s.parse()?,
                                            });
                                        }
                                        if scene {
                                            return Ok(FunctionEdit::SetShapeScalar {
                                                binding: binding.clone(),
                                                key: property.clone(),
                                                samples: samples.clone(),
                                                value: s.parse()?,
                                            });
                                        }
                                        Ok(FunctionEdit::SetColumnScalar {
                                            application: application.clone(),
                                            samples: samples.clone(),
                                            value: s.parse()?,
                                        })
                                    },
                                    w,
                                    cx,
                                );
                            }),
                    )
                })();
                let owner = self.owner.clone();
                let application = member.application.clone();
                let focus = self.focus.clone();
                let panel = cx.weak_entity();
                let button =
                    Button::new(SharedString::from(format!("shape-isolate-{application}")))
                        .ghost()
                        .xsmall()
                        .label(t!("timeline.sample_separately"))
                        .disabled(locked || view.linked_preview)
                        .on_click(move |_, w, cx| {
                            let _ = owner.update(cx, |o, cx| {
                                if o.editor.active_id() != Some(document)
                                    || !o.prepare_property_inputs(document, w, cx)
                                {
                                    return;
                                }
                                let result = (|| -> anyhow::Result<()> {
                                    let doc = o
                                        .editor
                                        .document()
                                        .ok_or_else(|| anyhow::anyhow!("Missing document"))?;
                                    anyhow::ensure!(
                                        doc.parameter_timeline()
                                            .is_some_and(|v| v.source() == source),
                                        "Shape selection changed"
                                    );
                                    let plan = doc.plan_function(FunctionEdit::IsolateColumn {
                                        application: application.clone(),
                                    })?;
                                    o.editor.execute_function(document, &plan)?;
                                    if let Some(view) =
                                        o.editor.document().and_then(|d| d.parameter_timeline())
                                        && view.rows.iter().any(|r| r.binding == application)
                                    {
                                        o.editor.select_parameter_row(
                                            document,
                                            view.source(),
                                            ParameterRowId::Grid(application.clone()),
                                            false,
                                        )?;
                                    }
                                    Ok(())
                                })();
                                if result.is_ok() {
                                    w.focus(&focus, cx);
                                    let _ = panel.update(cx, |p, cx| {
                                        p.expanded_shape = None;
                                        cx.notify();
                                    });
                                }
                                o.complete_edit(result, cx);
                            });
                        });
                div()
                    .flex()
                    .w_full()
                    .h_full()
                    .text_xs()
                    .gap_2()
                    .items_center()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(clip_preview::column(cx).mr(compact::rem(36.)))
                    .child(track_icon::badge(
                        track_icon::property(&member.property)
                            .text_color(self.track_color(&row.target, cx)),
                    ))
                    .child(member.label.clone())
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(if member.shared {
                                t!("timeline.shared_grid")
                            } else {
                                t!("timeline.with_shape")
                            }),
                    )
                    .children(edit)
                    .when(
                        row.target.kind == zipzi_editor_core::ObjectKind::Mesh,
                        |d| d.child(button),
                    )
            });
        }
    }
}
