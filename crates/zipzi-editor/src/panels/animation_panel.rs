//! Animation resources, physics authoring and presented-frame inspectors.
pub(crate) use crate::properties::expression_info;
mod browser;
mod physics_list;
mod pose;
mod resources;
use crate::{EditorView, t};
use gpui_kit::component::{
    ActiveTheme, Disableable, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    dock::{BasePanel, Panel, PanelEvent},
    tooltip::Tooltip,
};
use gpui_kit::{prelude::*, *};

use zipzi_editor_core::{AssetKind, PanelKind};

#[derive(Default)]
struct AnimationMotionsPanel {
    list: resources::ResourceList,
}

#[derive(Default)]
struct AnimationExpressionsPanel {
    list: resources::ResourceList,
}

#[derive(Default)]
struct PosePanel {
    collapsed: std::collections::HashSet<String>,
    focus: Option<zipzi_editor_core::ObjectRef>,
    scroll: UniformListScrollHandle,
}

#[derive(Default)]
struct AnimationPanelContent {
    browse: browser::Browse,
    motions: AnimationMotionsPanel,
    expressions: AnimationExpressionsPanel,
    physics: ScrollHandle,
    pose: PosePanel,
}
impl AnimationPanelContent {
    fn resources(&self) -> &resources::ResourceList {
        if self.browse.section == Some(AssetKind::Motions) {
            &self.motions.list
        } else {
            &self.expressions.list
        }
    }
    fn resources_mut(&mut self) -> &mut resources::ResourceList {
        if self.browse.section == Some(AssetKind::Motions) {
            &mut self.motions.list
        } else {
            &mut self.expressions.list
        }
    }
    fn physics_scroll(&self) -> &ScrollHandle {
        &self.physics
    }
    fn pose(&self) -> &PosePanel {
        &self.pose
    }
    fn pose_mut(&mut self) -> &mut PosePanel {
        &mut self.pose
    }
}

pub struct AnimationPanel {
    owner: WeakEntity<EditorView>,
    kind: PanelKind,
    focus: FocusHandle,
    _observe: Subscription,
    search: Entity<gpui_kit::component::input::InputState>,
    search_placeholder: String,
    _search: Subscription,
    content: AnimationPanelContent,
    sorting: Entity<crate::panels::sorting::SortState>,
    location: Option<(zipzi_editor_core::DocumentId, zipzi_editor_core::ObjectRef)>,
}
impl AnimationPanel {
    pub(crate) fn locate_object(
        &mut self,
        document: zipzi_editor_core::DocumentId,
        object: &zipzi_editor_core::ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.kind == PanelKind::Assets {
            use zipzi_editor_core::ObjectKind as K;
            self.choose_section(
                match object.kind {
                    K::MotionKey | K::MotionEvent => Some(AssetKind::Motions),
                    K::Physics | K::PhysicsNode => Some(AssetKind::Physics),
                    _ => object.kind.asset_kind(),
                },
                window,
                cx,
            );
        }
        self.location = Some((document, object.clone()));
        cx.notify();
    }
    pub fn new(
        owner: WeakEntity<EditorView>,
        kind: PanelKind,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let focus = cx.focus_handle();
            let sorting =
                crate::panels::sorting::SortState::new(owner.clone(), focus.clone(), window, cx);
            let search_placeholder = t!("editor.asset_search").into_owned();
            let search = cx.new(|cx| {
                gpui_kit::component::input::InputState::new(window, cx)
                    .clean_on_escape()
                    .placeholder(search_placeholder.clone())
            });
            Self {
                sorting,
                content: Default::default(),
                search: search.clone(),
                search_placeholder,
                _search: cx.subscribe_in(&search, window, |this: &mut Self, _, event, w, cx| {
                    use gpui_kit::component::input::InputEvent;
                    match event {
                        InputEvent::Change => {
                            this.content.browse.reset_page();
                            cx.notify();
                        }
                        // Enter leaves the query intact and gives arrow keys to the
                        // visible list. Opening a row is a separate list action.
                        InputEvent::PressEnter { .. } => w.focus(&this.focus, cx),
                        _ => {}
                    }
                }),
                location: None,
                _observe: crate::invalidation::EditorInvalidation::observe(&owner, kind, cx),
                owner,
                kind,
                focus,
            }
        })
    }
}
impl EventEmitter<PanelEvent> for AnimationPanel {}
impl Focusable for AnimationPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl BasePanel for AnimationPanel {
    fn panel_name(&self) -> &'static str {
        self.kind.name()
    }
    fn zoomable(&self, _: &App) -> bool {
        false
    }
}
impl Panel for AnimationPanel {
    fn inner_padding(&self, _: &App) -> bool {
        false
    }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        t!(self.kind.label()).into_owned()
    }
}
impl crate::docking::header::PanelHeader for AnimationPanel {
    fn render_header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.kind == PanelKind::AnimationPose {
            return self.pose_toolbar(window, cx);
        }
        use crate::panels::toolbar::{PanelToolbar, PanelToolbarSearch};
        let placeholder = t!("editor.asset_search");
        if self.search_placeholder != placeholder {
            self.search_placeholder = placeholder.to_string();
            self.search.update(cx, |search, cx| {
                search.set_placeholder(placeholder.clone(), window, cx)
            });
        }
        div()
            .w_full()
            .min_w_0()
            // Editor property bindings take priority over the toolkit's
            // text-input actions. Handle both paths for remapped keyboards.
            .capture_action(
                cx.listener(|this, action: &crate::actions::RunCommand, w, cx| {
                    use zipzi_editor_core::CommandId;
                    if !this.search.focus_handle(cx).is_focused(w) {
                        return;
                    }
                    match action.id {
                        CommandId::CommitProperty => w.focus(&this.focus, cx),
                        CommandId::CancelProperty => this.cancel_search(w, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }),
            )
            .capture_action(
                cx.listener(|this, _: &gpui_kit::component::input::Escape, w, cx| {
                    this.cancel_search(w, cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                PanelToolbar::new("workbench-assets-tools").search(
                    PanelToolbarSearch::new(&self.search)
                        .id("assets-search")
                        .label(placeholder),
                ),
            )
            .into_any_element()
    }
}

impl Render for AnimationPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self.render_content(window, cx);
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(content)
    }
}

impl AnimationPanel {
    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.kind == PanelKind::AnimationPose {
            self.render_pose_list(window, cx)
        } else {
            self.browser(window, cx)
        }
    }
}

fn motion_info(resource: &zipzi_editor_core::MotionResource) -> Vec<String> {
    vec![
        format!(
            "{}: {:.3} s · {:.1} fps · {}",
            t!("workspace.duration"),
            resource.duration,
            resource.fps,
            if resource.looping {
                t!("workspace.looping")
            } else {
                t!("workspace.once")
            }
        ),
        t!(
            "workspace.fades",
            fade_in = format!("{:.3}", resource.fade_in),
            fade_out = format!("{:.3}", resource.fade_out)
        )
        .into_owned(),
        t!(
            "workspace.motion_counts",
            tracks = resource.tracks,
            events = resource.events
        )
        .into_owned(),
    ]
}
