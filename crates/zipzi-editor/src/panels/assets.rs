//! A searchable catalog. Clicking a resource opens its editor.
use super::toolbar::{PanelToolbar, PanelToolbarSearch};
use crate::{EditorView, t, ui::compact};
use gpui_kit::{
    assets::IconName,
    base::StyledExt as _,
    component::{
        ActiveTheme, Icon, Sizable, WindowExt,
        dock::{BasePanel, Panel, PanelEvent},
        input::{InputEvent, InputState},
        tooltip::Tooltip,
    },
    prelude::*,
    *,
};
use std::rc::Rc;
use zipzi_core::state::ContentId;
use zipzi_editor_core::{
    CommandId, Document, DocumentId, MotionResource, MotionSelection, ObjectKind as K, ObjectRef,
    PanelKind,
};

#[derive(Clone)]
enum Target {
    Motion(MotionSelection),
    Expression(String),
    Definition(String),
    Panel(PanelKind, ObjectRef),
}

struct Asset {
    name: String,
    group: String,
    icon: IconName,
    target: Target,
    uses: String,
}

/// Preserve registration order within each section and leave flat projects unchanged.
pub(crate) fn motion_sections(doc: &Document) -> [(String, IconName, Vec<MotionResource>); 2] {
    let (entries, references): (Vec<_>, Vec<_>) = doc
        .motion_resources()
        .into_iter()
        .filter(MotionResource::playable)
        .partition(|r| !r.referenced);
    let title = if references.is_empty() {
        t!("timeline.motions")
    } else {
        t!("timeline.motion_entries")
    };
    [
        (title.into_owned(), IconName::Film, entries),
        (
            t!("timeline.motion_references").into_owned(),
            IconName::Link,
            references,
        ),
    ]
}

impl Asset {
    fn list(doc: &Document) -> Vec<Self> {
        let model = doc.skeletal_document();
        let mut assets = vec![];
        let uses = |definition: &str| {
            model
                .function_program()
                .into_iter()
                .flat_map(|program| program.locations(definition))
                .filter(|loc| !loc.path.is_empty())
                .map(|loc| {
                    let name = model
                        .motion_source(&loc.instance)
                        .map(|m| m.name.clone())
                        .unwrap_or_else(|| t!("timeline.character").into_owned());
                    format!("{name} › {}", loc.path.join(" › "))
                })
                .collect::<Vec<_>>()
                .join(" · ")
        };
        for (group, icon, motions) in motion_sections(doc) {
            for motion in motions {
                let Some(source) = model.motion_source(&motion.selection.clip_id) else {
                    continue;
                };
                assets.push(Self {
                    name: motion.name,
                    group: group.clone(),
                    icon,
                    uses: uses(&source.function_id),
                    target: Target::Motion(motion.selection),
                });
            }
        }
        for expression in doc.expression_resources() {
            assets.push(Self {
                name: expression.name,
                group: t!("editor.expressions").into_owned(),
                icon: IconName::Shapes,
                uses: String::new(),
                target: Target::Expression(expression.id),
            });
        }
        for (id, item) in model.function_catalog() {
            assets.push(Self {
                name: item.name.clone(),
                group: t!("timeline.definitions").into_owned(),
                icon: IconName::GitBranch,
                target: Target::Definition(id.clone()),
                uses: uses(id),
            });
        }
        if let Some(physics) = doc.physics_definition() {
            for rig in &physics.data.settings {
                assets.push(Self {
                    name: super::properties::physics::group_name(&physics, &rig.id).to_owned(),
                    group: t!("editor.physics").into_owned(),
                    icon: IconName::SlidersHorizontal,
                    target: Target::Panel(
                        PanelKind::AnimationPhysics,
                        ObjectRef::new(K::PhysicsGroup, &rig.id),
                    ),
                    uses: String::new(),
                });
            }
        }
        if let Some(pose) = doc.pose_definition() {
            for (i, group) in pose.groups.iter().enumerate() {
                let name = if group.name.is_empty() {
                    t!("workspace.pose_group", index = i + 1).into_owned()
                } else {
                    group.name.clone()
                };
                assets.push(Self {
                    name,
                    group: t!("editor.pose").into_owned(),
                    icon: IconName::Layers,
                    target: Target::Panel(
                        PanelKind::AnimationPose,
                        ObjectRef::new(K::PoseGroup, &group.id),
                    ),
                    uses: String::new(),
                });
            }
        }
        assets
    }
}

pub(crate) struct Assets {
    owner: WeakEntity<EditorView>,
    focus: FocusHandle,
    filter: Entity<InputState>,
    catalog: Option<(DocumentId, ContentId)>,
    entries: Rc<Vec<Asset>>,
    selected: Option<usize>,
    _watch: Subscription,
    _search: Subscription,
}

impl Assets {
    pub(crate) fn new(
        owner: WeakEntity<EditorView>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let filter =
                cx.new(|cx| InputState::new(window, cx).placeholder(t!("editor.asset_search")));
            Self {
                focus: cx.focus_handle(),
                _watch: crate::invalidation::EditorInvalidation::observe(
                    &owner,
                    PanelKind::Assets,
                    cx,
                ),
                _search: cx.subscribe(&filter, |_, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify()
                    }
                }),
                filter,
                owner,
                selected: None,
                catalog: None,
                entries: Default::default(),
            }
        })
    }

    fn open(&mut self, index: usize, play: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some((id, revision)) = self.catalog else {
            return;
        };
        let Some(item) = self.entries.get(index) else {
            return;
        };
        if w.has_active_dialog(cx) {
            return;
        }
        _ = self.owner.update(cx, |o, cx| {
            if o.modal
                || o.editor.active_id() != Some(id)
                || o.editor
                    .document()
                    .is_none_or(|d| d.skeletal_document().content_id() != revision)
                || !o.prepare_property_inputs(id, w, cx)
            {
                return;
            }
            w.focus(&self.focus, cx);
            self.selected = Some(index);
            let mut panel = PanelKind::FunctionEditor;
            let result = match &item.target {
                Target::Motion(m) => {
                    o.presentation.animation_anchor = None;
                    o.editor.select_motion(id, m.clone())
                }
                Target::Definition(key) => o.editor.open_function_definition(id, key),
                Target::Expression(key) => o.editor.open_expression(id, key),
                Target::Panel(kind, object) => {
                    panel = *kind;
                    o.editor
                        .enter_setup(id)
                        .and_then(|_| o.editor.inspect_authoring_object(id, object.clone()))
                }
            };
            if result.is_ok() {
                o.show_panel(panel, w, cx);
            }
            let start = play && result.is_ok();
            o.complete_edit(result, cx);
            if start {
                o.run_command(CommandId::PlayPause, w, cx);
            }
        });
        cx.notify();
    }
}

impl EventEmitter<PanelEvent> for Assets {}
impl Focusable for Assets {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl BasePanel for Assets {
    fn panel_name(&self) -> &'static str {
        PanelKind::Assets.name()
    }
}
impl Panel for Assets {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        t!("editor.assets").into_owned()
    }
}
impl crate::docking::header::PanelHeader for Assets {
    fn render_header(&mut self, _: &mut Window, _: &mut Context<Self>) -> AnyElement {
        PanelToolbar::new("workbench-assets-tools")
            .search(
                PanelToolbarSearch::new(&self.filter)
                    .id("assets-search")
                    .label(t!("editor.asset_search")),
            )
            .into_any_element()
    }
}

impl Render for Assets {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(host) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let editor = &host.read(cx).editor;
        let Some((id, doc)) = editor.active_id().zip(editor.document()) else {
            return Empty.into_any_element();
        };
        let catalog = (id, doc.skeletal_document().content_id());
        if self.catalog != Some(catalog) {
            self.catalog = Some(catalog);
            self.entries = Rc::new(Asset::list(doc));
            self.selected = None;
        }
        let filter = self.filter.read(cx).value().trim().to_lowercase();
        let mut group = None;
        let mut rows = vec![];
        for (i, item) in self.entries.iter().enumerate() {
            if !filter.is_empty()
                && ![&item.name, &item.group, &item.uses]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&filter))
            {
                continue;
            }
            if group != Some(&item.group) {
                group = Some(&item.group);
                rows.push((true, i));
            }
            rows.push((false, i));
        }
        let mut body = div()
            .id("workspace-assets")
            .test_support()
            .track_focus(&self.focus)
            .bg(cx.theme().background)
            .size_full()
            .flex()
            .flex_col()
            .text_size(compact::rem(compact::BODY))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                if event.keystroke.key == "enter"
                    && let Some(index) = this.selected
                {
                    this.open(index, false, w, cx);
                    cx.stop_propagation();
                }
            }));
        if rows.is_empty() {
            return body
                .p_2()
                .child(t!("editor.asset_empty"))
                .into_any_element();
        }
        let entries = self.entries.clone();
        let selected = self.selected;
        let list = uniform_list(
            "asset-catalog",
            rows.len(),
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|ix| {
                        let (header, index) = rows[ix];
                        let asset = &entries[index];
                        let row = div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_1()
                            .w_full()
                            .h(compact::rem(25.));
                        if header {
                            return row
                                .font_semibold()
                                .text_color(cx.theme().muted_foreground)
                                .child(asset.group.clone())
                                .into_any_element();
                        }
                        let text = asset.name.clone();
                        let motion = matches!(asset.target, Target::Motion(_));
                        let label = if motion {
                            format!("{} · {}", text, t!("workspace.double_click_to_play"))
                        } else {
                            text.clone()
                        };
                        row.id(("workbench-asset", index))
                            .test_support()
                            .role(Role::Button)
                            .aria_label(text.clone())
                            .when(selected == Some(index), |r| {
                                r.bg(cx.theme().primary.opacity(0.16))
                            })
                            .hover(|r| r.bg(cx.theme().primary.opacity(0.1)))
                            .cursor_pointer()
                            .child(Icon::new(asset.icon).small())
                            .child(div().min_w_0().flex_1().truncate().child(text))
                            .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
                            .on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
                                let play = motion && event.click_count() == 2;
                                if this.catalog == Some(catalog)
                                    && (event.click_count() <= 1 || play)
                                {
                                    this.open(index, play, w, cx)
                                }
                            }))
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .size_full();
        body = body.child(div().min_h_0().flex_1().child(list));
        if let Some(item) = self.selected.and_then(|i| self.entries.get(i)) {
            body = body.child(
                div()
                    .p_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(item.name.clone())
                    .when(!item.uses.is_empty(), |d| {
                        d.child(div().text_color(cx.theme().muted_foreground).child(format!(
                            "{}  {}",
                            t!("editor.asset_uses"),
                            item.uses
                        )))
                    }),
            );
        }
        body.into_any_element()
    }
}
