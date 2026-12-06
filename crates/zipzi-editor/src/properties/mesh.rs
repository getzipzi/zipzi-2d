//! Mesh form presentation. Storage and editing policy belong to zipzi-editor-core.
use super::*;
use zipzi_editor_core::property::mesh::*;

pub(super) const ADAPTER: InspectorAdapter = InspectorAdapter {
    fields: |_| fields(None),
    resolve_fields: Some(|target, editor| {
        let slot = editor.document().and_then(|doc| {
            let owner = doc.draw_order_owner(&target.object);
            (owner.kind == ObjectKind::Slot).then(|| {
                let locked = doc.object_state(&owner).locked();
                (owner, locked)
            })
        });
        fields(slot)
    }),
    resolve_values: Some(|target, editor| {
        let document = editor
            .document()
            .ok_or_else(|| anyhow::anyhow!("Document closed"))?;
        let mut values = editor
            .canvas_pose_properties(&target.object)
            .unwrap_or_else(|| document.property_values(&target.object))?;
        let owner = document.draw_order_owner(&target.object);
        if owner.kind == ObjectKind::Slot {
            let key = zipzi_editor_core::property::SLOT_DRAW_ORDER.key;
            values.insert(
                key.for_entity(&owner.id),
                document.property_values(&owner)?[&key].clone(),
            );
        }
        Ok(values)
    }),
    ..super::scene::PROVIDER
};

pub(super) fn fields(slot: Option<(ObjectRef, bool)>) -> FormDefinition {
    use FieldEditor::*;
    let field = |binding, label, editor| FieldSpec::new(binding, label, editor);
    let draw_order = match slot {
        Some((owner, locked)) => {
            let mut binding = zipzi_editor_core::property::SLOT_DRAW_ORDER;
            binding.key = binding.key.for_entity(&owner.id);
            if locked {
                binding = binding.readonly();
            }
            field(binding, "skeletal.slot_draw_order", Number)
        }
        None => field(DRAW_ORDER, "properties.draw_order", OptionalNumber),
    };
    let common = scene_object::Bindings {
        name: NAME,
        runtime_id: RUNTIME_ID,
        part: PART,
        deformer: ATTACHED_TO,
        opacity: OPACITY,
        multiply: MULTIPLY,
        screen: SCREEN,
        enabled: ENABLED,
    };
    FormDefinition {
        fields: common
            .identity()
            .into_iter()
            .chain([
                field(MASKS, "properties.masks", References).choices(true, meshes),
                field(INVERTED_MASK, "properties.inverted_mask", Toggle),
                draw_order,
            ])
            .chain(common.appearance())
            .chain([
                field(COLOR_BLEND, "properties.color_blend", Select).choices(false, color_modes),
                field(ALPHA_BLEND, "properties.alpha_blend", Select).choices(false, alpha_modes),
                field(CULLING, "properties.culling", Toggle),
                common.enabled(),
            ])
            .collect(),
        ..Default::default()
    }
}

fn tree_choices(
    document: &Document,
    deformer: bool,
    kind: ObjectKind,
    none: Option<&str>,
) -> Vec<Choice> {
    fn collect(
        nodes: &[zipzi_editor_core::TreeNode],
        path: &str,
        kind: ObjectKind,
        model: &zipzi_core::state::DocumentState,
        choices: &mut Vec<Choice>,
    ) {
        for node in nodes {
            let label = if path.is_empty() {
                node.name.clone()
            } else {
                format!("{path} / {}", node.name)
            };
            if let Some(reference) = node.reference().filter(|r| r.kind == kind) {
                let runtime = model
                    .mesh(&reference.id)
                    .map_or("", |mesh| mesh.runtime_id.as_str());
                let title = if kind != ObjectKind::Mesh {
                    node.name.clone()
                } else if runtime.is_empty() || runtime == node.id || runtime == node.name {
                    label.clone()
                } else {
                    format!("{label} · {runtime}")
                };
                choices.push(Choice {
                    label: title.into(),
                    value: node.id.clone(),
                });
            }
            collect(
                &node.children,
                if node.reference().is_some() {
                    &label
                } else {
                    path
                },
                kind,
                model,
                choices,
            );
        }
    }
    let mut choices = none
        .map(|key| Choice {
            label: t!(key).into(),
            value: String::new(),
        })
        .into_iter()
        .collect();
    let view = document.view();
    collect(
        &view.structure_tree(if deformer {
            zipzi_editor_core::HierarchyKind::Deformer
        } else {
            zipzi_editor_core::HierarchyKind::Part
        }),
        "",
        kind,
        view.model(),
        &mut choices,
    );
    choices
}
pub(super) fn parts(document: &Document) -> Vec<Choice> {
    tree_choices(
        document,
        false,
        ObjectKind::Part,
        Some("properties.no_part"),
    )
}
pub(super) fn deformers(document: &Document) -> Vec<Choice> {
    tree_choices(
        document,
        true,
        ObjectKind::Deformer,
        Some("properties.no_deformer"),
    )
}
pub(super) fn meshes(document: &Document) -> Vec<Choice> {
    tree_choices(document, false, ObjectKind::Mesh, None)
}
fn modes(names: &[&str]) -> Vec<Choice> {
    names
        .iter()
        .map(|name| {
            let key = format!("properties.blend_{name}");
            Choice {
                label: t!(&key).into(),
                value: (*name).into(),
            }
        })
        .collect()
}
pub(super) fn color_modes(_: &Document) -> Vec<Choice> {
    modes(COLOR_MODES)
}
pub(super) fn alpha_modes(_: &Document) -> Vec<Choice> {
    modes(ALPHA_MODES)
}
