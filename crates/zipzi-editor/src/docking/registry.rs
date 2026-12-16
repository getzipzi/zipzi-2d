//! Per-window panel creation, headers and dock factories.
use super::*;
use std::rc::Weak;

// Factories resolve against the requesting area, never the last-created window.
// Weak ownership keeps the global registry from retaining closed editors.
#[derive(Default)]
struct WorkspacePanels(HashMap<EntityId, Weak<PanelViews>>);
impl Global for WorkspacePanels {}

impl DockWorkspace {
    pub fn new(
        layout_id: LayoutId,
        owner: WeakEntity<EditorView>,
        viewport_slots: [zipzi_editor_core::ViewportId; 2],
        thumbnails: Entity<crate::mesh_thumbnails::MeshThumbnails>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let modeling = crate::viewports::ViewportPanel::new(
            owner.clone(),
            viewport_slots[0],
            PanelKind::ModelingViewport,
            window,
            cx,
        );
        let animation = crate::viewports::ViewportPanel::new(
            owner.clone(),
            viewport_slots[1],
            PanelKind::AnimationViewport,
            window,
            cx,
        );
        let timeline = crate::panels::timeline::FunctionEditor::new(owner.clone(), window, cx);
        let properties = crate::panels::PropertiesPanel::new(owner.clone(), window, cx);
        use zipzi_editor_core::HierarchyKind;
        let mut tree = |kind| {
            crate::panels::HierarchyTreePanel::new(
                kind,
                owner.clone(),
                thumbnails.clone(),
                window,
                cx,
            )
        };
        let part_tree = tree(HierarchyKind::Part);
        let deformer_tree = tree(HierarchyKind::Deformer);
        let bone_tree = tree(HierarchyKind::Bone);
        let parameters = crate::panels::ParametersPanel::new(owner.clone(), window, cx);
        use crate::panels::animation_panel::AnimationPanel;
        let animation_motions =
            AnimationPanel::new(owner.clone(), PanelKind::AnimationMotions, window, cx);
        let animation_expressions =
            AnimationPanel::new(owner.clone(), PanelKind::AnimationExpressions, window, cx);

        let animation_inspectors: HashMap<_, _> =
            [PanelKind::AnimationPhysics, PanelKind::AnimationPose]
                .into_iter()
                .map(|kind| (kind, AnimationPanel::new(owner.clone(), kind, window, cx)))
                .collect();
        let mut panels: PanelViews = animation_inspectors
            .iter()
            .map(|(kind, panel)| (*kind, RegisteredPanel::new(panel.clone())))
            .collect();
        for (kind, handle) in [
            (
                PanelKind::ModelingViewport,
                RegisteredPanel::new(modeling.clone()),
            ),
            (
                PanelKind::AnimationViewport,
                RegisteredPanel::new(animation.clone()),
            ),
            (
                PanelKind::FunctionEditor,
                RegisteredPanel::new(timeline.clone()),
            ),
            (
                PanelKind::AnimationMotions,
                RegisteredPanel::new(animation_motions.clone()),
            ),
            (
                PanelKind::AnimationExpressions,
                RegisteredPanel::new(animation_expressions.clone()),
            ),
            (
                PanelKind::Properties,
                RegisteredPanel::new(properties.clone()),
            ),
            (
                PanelKind::PartsTree,
                RegisteredPanel::new(part_tree.clone()),
            ),
            (
                PanelKind::Deformers,
                RegisteredPanel::new(deformer_tree.clone()),
            ),
            (PanelKind::BoneTree, RegisteredPanel::new(bone_tree.clone())),
            (
                PanelKind::Parameters,
                RegisteredPanel::new(parameters.clone()),
            ),
        ] {
            panels.insert(kind, handle);
        }

        let assets = crate::panels::assets::Assets::new(owner.clone(), window, cx);
        panels.insert(PanelKind::Assets, RegisteredPanel::new(assets.clone()));
        let mut document_panels = std::collections::HashMap::new();
        for kind in PanelKind::DOCUMENT_PANELS {
            let panel = crate::panels::DocumentPanel::new(owner.clone(), kind, window, cx);
            let handle = RegisteredPanel::new(panel.clone());
            panels.insert(kind, handle);
            document_panels.insert(kind, panel);
        }
        let mut headers = header::PanelHeaders::new();
        for panel in [&modeling, &animation] {
            header::register_with_state(
                &mut headers,
                panel,
                window,
                cx,
                crate::viewports::ViewportPanel::header_state,
            );
        }
        header::register(&mut headers, &part_tree, cx);
        header::register(&mut headers, &deformer_tree, cx);
        header::register(&mut headers, &bone_tree, cx);
        header::register(&mut headers, &parameters, cx);
        header::register_with_state(
            &mut headers,
            &properties,
            window,
            cx,
            crate::panels::PropertiesPanel::header_state,
        );
        header::register(&mut headers, &timeline, cx);
        header::register(&mut headers, &assets, cx);
        header::register(&mut headers, &animation_motions, cx);
        header::register(&mut headers, &animation_expressions, cx);
        header::register(
            &mut headers,
            &animation_inspectors[&PanelKind::AnimationPhysics],
            cx,
        );
        header::register(
            &mut headers,
            &animation_inspectors[&PanelKind::AnimationPose],
            cx,
        );
        for kind in [
            PanelKind::Resources,
            PanelKind::Skins,
            PanelKind::Constraints,
        ] {
            header::register(&mut headers, &document_panels[&kind], cx);
        }
        let headers = Rc::new(headers);
        let input_regions: HashMap<_, crate::input_routing::InputRegion> = panels
            .keys()
            .copied()
            .filter(|kind| !kind.is_viewport() && *kind != PanelKind::FunctionEditor)
            .map(|kind| {
                (
                    kind,
                    match kind {
                        PanelKind::Properties => {
                            crate::panels::PropertiesPanel::input_region(&properties, cx)
                        }
                        PanelKind::Parameters => {
                            crate::panels::ParametersPanel::input_region(&parameters, cx)
                        }
                        _ => crate::input_routing::InputRegion::panel(
                            panels[&kind].handle.focus_handle(cx),
                            kind,
                        ),
                    },
                )
            })
            .collect();
        let regions = input_regions
            .iter()
            .map(|(kind, region)| (panels[kind].handle.view().entity_id(), region.clone()))
            .collect();
        let area = cx.new(|cx| {
            let skin = DockSkin::new(cx).with_resize_handle_line(false);
            DockArea::new(
                "zipzi-workspace",
                Some(layout_version(layout_id.template())),
                window,
                cx,
            )
            .with_renderer(skin::EditorDockSkin::new(
                skin,
                parameters.entity_id(),
                headers.clone(),
                cx.weak_entity(),
                owner.clone(),
                regions,
            ))
        });
        let panels = Rc::new(panels);
        if cx.try_global::<WorkspacePanels>().is_none() {
            cx.set_global(WorkspacePanels::default());
        }
        let registry = &mut cx.global_mut::<WorkspacePanels>().0;
        registry.retain(|_, views| views.strong_count() > 0);
        registry.insert(area.entity_id(), Rc::downgrade(&panels));
        for spec in PANELS {
            let kind = spec.kind;
            register_panel(cx, spec.name, move |context, _, cx| {
                cx.global::<WorkspacePanels>().0[&context.dock_area().entity_id()]
                    .upgrade()
                    .expect("live editor panel catalog")[&kind]
                    .handle
                    .clone()
            });
        }
        let last_valid = area.read(cx).dump(cx);
        #[cfg(test)]
        let (writer, errors) =
            LayoutWriter::new_sync(cx.global::<settings::Settings>().store.clone());
        #[cfg(not(test))]
        let (writer, errors) = LayoutWriter::new(cx.global::<settings::Settings>().store.clone());

        Self {
            input_regions,
            area,
            viewports: viewports::ViewportPanels::new(modeling, animation, cx),
            timeline_id: timeline.read(cx).id,
            timeline,
            animation_motions,
            animation_expressions,
            animation_inspectors,
            properties,
            part_tree,
            deformer_tree,
            bone_tree,
            parameters,
            document_panels,
            panels,
            last_valid,
            preset: cx
                .global::<settings::Settings>()
                .layout_preset
                .unwrap_or_default(),
            pending_layout_measurement: false,
            layout_id,
            layouts: HashMap::new(),
            layout_epoch: 0,
            writer,
            errors: Some(errors),
        }
    }
}
