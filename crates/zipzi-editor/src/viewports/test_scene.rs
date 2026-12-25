//! Test-only simultaneous panels, using the production surfaces and render workers.
//! Product workspaces continue to contain their single declared primary viewport.
use super::*;
use zipzi_editor_core::ViewportId;

pub(crate) struct ViewportScene {
    pub panels: Vec<AnyView>,
    pub surfaces: Vec<Entity<ViewportSurface>>,
    pub instances: Vec<ViewportId>,
}
impl EditorView {
    pub(crate) fn install_viewport_scene(
        &mut self,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<ViewportId> {
        self.presentation.focused_viewport = None;
        self.input_router.menu_target.set(None);
        if let Some(previous) = self.presentation.viewport_scene.take() {
            for id in previous.instances {
                self.editor.unregister_viewport(id);
                self.presentation.viewport_frames.remove(&id);
                if let Some(requests) = &self.presentation.requests {
                    requests.cancel(id);
                }
            }
        }
        let mut scene = ViewportScene {
            panels: Vec::new(),
            surfaces: Vec::new(),
            instances: Vec::new(),
        };
        for _ in 0..count {
            let id = ViewportId::new();
            let panel = ViewportPanel::new(
                cx.weak_entity(),
                id,
                zipzi_editor_core::PanelKind::primary_viewport(self.editor.workspace()),
                window,
                cx,
            );
            let surface = panel.read(cx).surface.clone();
            let panel = AnyView::from(panel);
            self.editor.register_viewport(id);
            scene.panels.push(panel);
            scene.surfaces.push(surface);
            scene.instances.push(id);
        }
        let ids = scene.instances.clone();
        self.presentation.viewport_scene = Some(scene);
        self.sync_viewport_visibility(window, cx);
        self.redraw(cx);
        ids
    }
}
