use super::super::harness::{Harness, update};
use gpui_kit::test::TestWindowExt;
use std::path::Path;
use zipzi_editor_core::{
    Document, Editor, ObjectKind, ObjectRef, PanelKind, SceneObjectType, property,
};

pub(super) fn run(directory: &Path) -> anyhow::Result<()> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/neutral-tint.json");
    let (mut document, _) = Document::import_spine(&source)?;
    let model = document.skeletal_document();
    let rig = model.rig().unwrap();
    let root = ObjectRef::new(ObjectKind::Bone, &rig.bones[0].id);
    let tip = ObjectRef::new(ObjectKind::Bone, &rig.bones[1].id);
    let plan = document.plan_scene_object_creation(
        SceneObjectType::Bone,
        "tip2".into(),
        std::slice::from_ref(&root),
    )?;
    let sibling = document
        .execute_scene_object_creation(&plan)?
        .suggested_selection
        .remove(0);
    for (object, rgb) in [(&root, [1., 0.6, 0.2]), (&tip, [0.25, 0.8, 0.7])] {
        document.set_object_property(object, property::bone::COLOR.path, serde_json::json!(rgb))?;
    }
    document.select_objects(vec![])?;
    let mut h = Harness::with_size(1280., 1000.)?;
    update(&mut h, |view, window, cx| {
        view.replace_editor(Editor::from_document(document), cx);
        view.refresh_document(window, cx);
    })?;
    for (kind, prefix) in [
        (PanelKind::PartsTree, "parts"),
        (PanelKind::BoneTree, "bone"),
        (PanelKind::Deformers, "deformer"),
    ] {
        update(&mut h, |view, window, cx| {
            view.dock.as_ref().unwrap().show(kind, None, window, cx);
        })?;
        let panel = format!("{prefix}-tree-panel");
        let image = h.capture()?;
        h.element_image(&image, &panel)?
            .save(directory.join(format!("{prefix}-guides.png")))?;
        let (root_center, tip_center, sibling_center, scale) =
            h.cx.update_window(h.window, |_, window, _| {
                let mut center = |object: &ObjectRef| {
                    window
                        .within(panel.clone())
                        .find(format!("tree-expand-Skeletal(Bone):{}", object.id))
                        .bounds()
                        .center()
                };
                (
                    center(&root),
                    center(&tip),
                    center(&sibling),
                    window.scale_factor(),
                )
            })?;
        if kind == PanelKind::PartsTree {
            anyhow::ensure!(
                root_center.x == tip_center.x && tip_center.x == sibling_center.x,
                "Bones owned by the same Part must share an indentation level"
            );
            continue;
        }
        let x = (root_center.x.as_f32() * scale).round() as u32;
        let first = (tip_center.y.as_f32() * scale).round() as u32;
        let last = (sibling_center.y.as_f32() * scale).round() as u32;
        let amber = |y| {
            (x - 1..=x + 1).any(|x| {
                let [r, g, b, _] = image.get_pixel(x, y).0;
                r > g.saturating_add(35) && g > b.saturating_add(35)
            })
        };
        anyhow::ensure!(
            first < last && (first..last).all(amber),
            "{prefix}: parent guide must continue across sibling and descendant row boundaries"
        );
        anyhow::ensure!(
            !amber(last + (3. * scale) as u32),
            "{prefix}: parent guide must stop at its last child's elbow"
        );
    }
    Ok(())
}
