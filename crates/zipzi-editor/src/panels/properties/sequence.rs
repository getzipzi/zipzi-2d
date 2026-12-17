//! A dialog owns the uncommitted ordering and decoded imports. Only Apply
//! enters the document command path. Old positions distinguish repeated images.
use super::*;
use gpui_kit::component::input::{Input, InputState};
use zipzi_contract::authoring::{MeshSequenceEdit, MeshSequenceFrame, MeshSequenceRedirect};
use zipzi_core::{
    skeleton::SequenceMode,
    state::{AssetContent, DocumentState},
};
use zipzi_editor_core::{
    EditingContext, EditingContextToken, MESH_THUMBNAIL_SIZE, TimelineCommand, TimelineKeyRef,
};
use zipzi_project::PreparedImageContent;

pub(super) fn row(target: &InspectorTarget, model: &DocumentState) -> Option<Row> {
    if let Some(properties::timeline::TimelineTarget::Keys(keys)) = target.timeline() {
        let [key] = keys.as_slice() else { return None };
        let channels = &model.motion(&key.clip_id)?.skeletal.as_ref()?.channels;
        let (mesh, _) = channels
            .sequences
            .iter()
            .find(|(_, t)| t.id == key.track_id)?;
        return Some(Row::Sequence(mesh.clone(), Some(key.clone())));
    }
    let id = &target.object.id;
    model.mesh(id)?;
    match target.context {
        EditingContext::Modeling => {
            model.slot_member(id)?;
        }
        EditingContext::Animation => {
            model.sequence_source(id).ok()?;
        }
    }
    Some(Row::Sequence(id.clone(), None))
}

impl PropertiesPanel {
    pub(super) fn sequence_button(
        &self,
        mesh: &str,
        key: Option<TimelineKeyRef>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(owner) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let editor = &owner.read(cx).editor;
        let writing = self
            .target
            .as_ref()
            .is_some_and(|t| t.context == EditingContext::Animation);
        let mut label = if writing {
            t!("sequence.key")
        } else {
            t!("sequence.title")
        }
        .into_owned();
        if let Some(index) = editor.presented_sequence_frame(mesh) {
            label.push_str(&format!(" · {} {index}", t!("sequence.current")));
        }
        let mesh = mesh.to_owned();
        compact::button(Button::new("mesh-sequence"))
            .label(label)
            .w_full()
            .disabled(writing && !editor.motion_head_editable())
            .on_click(move |_, window, cx| {
                if let Some(panel) =
                    SequenceDialog::open(&owner, &mesh, key.clone(), writing, window, cx)
                {
                    window.open_dialog(cx, move |dialog, _, cx| {
                        dialog
                            .title(if writing {
                                t!("sequence.key")
                            } else {
                                t!("sequence.title")
                            })
                            .overlay_closable(false)
                            .w(compact::scaled(610., cx))
                            .child(panel.clone())
                    });
                }
            })
            .into_any_element()
    }
}

#[derive(Clone)]
struct Image {
    asset: String,
    name: String,
    width: u32,
    height: u32,
    pending: Option<PreparedImageContent>,
}
struct Frame {
    image: Image,
    previous: Option<usize>,
    thumbnail: Option<Arc<RenderImage>>,
}
struct SequenceDialog {
    owner: WeakEntity<EditorView>,
    context: EditingContextToken,
    revision: u64,
    mesh: String,
    frames: Vec<Frame>,
    available: Vec<Image>,
    pick: Option<usize>,
    setup: Option<usize>,
    selected: usize,
    removed: Vec<usize>,
    redirect: Option<usize>,
    readers: Vec<(String, f32, Option<usize>)>,
    motion: Option<(String, f32, f32)>,
    key: Option<TimelineKeyRef>,
    mode: SequenceMode,
    offset: Entity<InputState>,
    interval: Entity<InputState>,
    fps: bool,
    loading: bool,
    error: Option<String>,
}

impl SequenceDialog {
    fn open(
        owner: &Entity<EditorView>,
        mesh: &str,
        key: Option<TimelineKeyRef>,
        writing: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let editor = &owner.read(cx).editor;
        let context = editor.editing_context_token()?;
        let doc = editor.document()?;
        let revision = doc.model_generation();
        let view = doc.view();
        let model = view.model();
        let table = model.mesh_sequence(mesh);
        let source = model.sequence_source(mesh).map_or(mesh, |s| s.0);
        let image = |id: &str| {
            let a = model.asset(id)?;
            let AssetContent::Image { width, height, .. } = &a.content else {
                return None;
            };
            Some(Image {
                asset: id.into(),
                name: a.name.clone(),
                width: *width,
                height: *height,
                pending: None,
            })
        };
        let available = model
            .asset_order()
            .iter()
            .filter_map(|id| image(id))
            .collect();
        let frames = table
            .into_iter()
            .flat_map(|s| &s.frames)
            .enumerate()
            .map(|(i, f)| {
                Some(Frame {
                    image: image(&f.asset)?,
                    previous: Some(i),
                    thumbnail: None,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let setup = table.map(|s| s.setup);
        let mut readers = Vec::new();
        for id in model.motion_order() {
            let clip = model.motion(id)?;
            if let Some(track) = clip
                .skeletal
                .as_ref()
                .and_then(|s| s.channels.sequences.get(source))
            {
                for k in &track.keys {
                    readers.push((
                        clip.name.clone(),
                        k.time,
                        (k.mode == SequenceMode::Hold).then_some(k.index),
                    ));
                }
            }
        }
        let mut mode = SequenceMode::Hold;
        let mut offset = editor
            .presented_sequence_frame(mesh)
            .or(setup)
            .unwrap_or_default();
        let mut interval = 1. / 12.;
        let motion = if writing {
            let a = editor.animation()?;
            let clip = model.motion(&a.motion.as_ref()?.clip_id)?;
            if let Some(k) = clip
                .skeletal
                .as_ref()
                .and_then(|s| s.channels.sequences.get(source))
                .and_then(|t| {
                    t.keys.iter().find(|k| {
                        key.as_ref()
                            .map_or(k.time == a.edit_time, |r| r.key_id == k.id)
                    })
                })
            {
                mode = k.mode;
                offset = k.index;
                if k.delay > 0. {
                    interval = k.delay;
                }
            }
            Some((clip.id.clone(), a.edit_time, clip.duration))
        } else {
            None
        };
        let selected = offset.min(frames.len().saturating_sub(1));
        let mut input = |value: String, cx: &mut App| {
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        let offset = input(offset.to_string(), cx);
        let interval = input(interval.to_string(), cx);
        Some(cx.new(|_| Self {
            owner: owner.downgrade(),
            context,
            revision,
            mesh: mesh.into(),
            frames,
            available,
            pick: None,
            setup,
            selected,
            removed: vec![],
            redirect: None,
            readers,
            motion,
            key,
            mode,
            offset,
            interval,
            fps: false,
            loading: false,
            error: None,
        }))
    }
    fn add(&mut self, image: Image) {
        self.selected = self.frames.len();
        if self.frames.is_empty() {
            self.setup = Some(0);
        }
        self.frames.push(Frame {
            image,
            previous: None,
            thumbnail: None,
        });
        self.pick = None;
    }
    fn swap(&mut self, other: usize) {
        let i = self.selected;
        self.frames.swap(i, other);
        for slot in [&mut self.setup, &mut self.redirect] {
            *slot = slot.map(|n| {
                if n == i {
                    other
                } else if n == other {
                    i
                } else {
                    n
                }
            });
        }
        self.selected = other;
    }
    fn remove(&mut self) {
        let i = self.selected;
        if let Some(old) = self.frames.remove(i).previous {
            self.removed.push(old);
        }
        for slot in [&mut self.setup, &mut self.redirect] {
            *slot = slot
                .filter(|&n| n != i)
                .map(|n| if n > i { n - 1 } else { n });
        }
        self.selected = i.min(self.frames.len().saturating_sub(1));
    }
    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let budget = owner
            .read(cx)
            .editor
            .runtime_host()
            .read()
            .resources()
            .budget()
            .clone();
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t!("sequence.import").into()),
        });
        self.loading = true;
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let mut paths = paths.await??.unwrap_or_default();
                cx.background_executor()
                    .spawn(async move {
                        paths.sort_by_cached_key(|p| {
                            natural_key(&p.file_name().unwrap_or_default().to_string_lossy())
                        });
                        paths
                            .into_iter()
                            .map(|path| {
                                let content = zipzi_project::prepare_image_content_with_budget(
                                    &path, &budget,
                                )?;
                                let tex = content.texture();
                                Ok(Image {
                                    asset: uuid::Uuid::new_v4().to_string(),
                                    name: path
                                        .file_stem()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .into_owned(),
                                    width: tex.width,
                                    height: tex.height,
                                    pending: Some(content),
                                })
                            })
                            .collect::<anyhow::Result<Vec<_>>>()
                    })
                    .await
            }
            .await;
            let _ = this.update(cx, |panel, cx| {
                panel.loading = false;
                match result {
                    Ok(images) => {
                        for image in images {
                            panel.add(image);
                        }
                    }
                    Err(e) => panel.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply(&self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        self.owner.update(cx, |view, cx| -> anyhow::Result<()> {
            let editor = &mut view.editor;
            anyhow::ensure!(
                editor.editing_context_token() == Some(self.context)
                    && editor
                        .document()
                        .is_some_and(|d| d.model_generation() == self.revision),
                "Stale sequence edit"
            );
            if let Some((clip, time, _)) = &self.motion {
                anyhow::ensure!(
                    editor.animation().is_some_and(|a| a.edit_time == *time
                        && a.motion.as_ref().is_some_and(|m| m.clip_id == *clip)),
                    "Motion or playhead changed"
                );
                let index = self.offset.read(cx).value().trim().parse()?;
                let delay = if self.mode == SequenceMode::Hold {
                    0.
                } else {
                    let n = self.interval.read(cx).value().trim().parse::<f32>()?;
                    if self.fps { 1. / n } else { n }
                };
                editor.execute_timeline(
                    self.context.document,
                    TimelineCommand::WriteSequence {
                        mesh: self.mesh.clone(),
                        selected_key: self.key.clone(),
                        mode: self.mode,
                        index,
                        delay,
                    },
                )?;
            } else {
                anyhow::ensure!(
                    self.frames.is_empty() || self.setup.is_some(),
                    "{}",
                    t!("sequence.missing")
                );
                let frames = self
                    .frames
                    .iter()
                    .map(|f| match f.previous {
                        Some(index) => MeshSequenceFrame::Existing {
                            index,
                            replacement: None,
                        },
                        None => MeshSequenceFrame::Image {
                            asset: f.image.asset.clone(),
                            uvs: None,
                            positions: None,
                        },
                    })
                    .collect();
                let redirects = self
                    .removed
                    .iter()
                    .filter_map(|&previous| {
                        Some(MeshSequenceRedirect {
                            previous,
                            destination: self.redirect?,
                        })
                    })
                    .collect();
                let edit = MeshSequenceEdit {
                    frames,
                    setup: self.setup,
                    redirects,
                };
                let pending = self.frames.iter().filter_map(|f| {
                    Some((
                        f.image.asset.clone(),
                        f.image.name.clone(),
                        f.image.pending.clone()?,
                    ))
                });
                editor.apply_mesh_sequence(
                    self.context.document,
                    self.revision,
                    &self.mesh,
                    edit,
                    pending,
                )?;
            }
            view.complete_edit(Ok(()), cx);
            Ok(())
        })?
    }

    fn button(
        id: &'static str,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        compact::button(Button::new(id))
            .label(label)
            .on_click(cx.listener(move |s, _, window, cx| {
                s.error = None;
                action(s, window, cx);
                cx.notify();
            }))
    }
    fn select(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = i;
        if self.motion.is_some() {
            self.mode = SequenceMode::Hold;
            self.offset
                .update(cx, |input, cx| input.set_value(i.to_string(), window, cx));
        }
        cx.notify();
    }
    fn strip(&mut self, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().items_center().gap_1();
        let n = self.frames.len();
        if n == 0 {
            return row.child(t!("sequence.select"));
        }
        let i = self.selected;
        row = row.child(
            Self::button("prev-frame", "‹", cx, move |s, w, cx| {
                s.select(i - 1, w, cx)
            })
            .disabled(i == 0),
        );
        let start = i.saturating_sub(3).min(n.saturating_sub(7));
        for (j, f) in self.frames.iter_mut().enumerate().skip(start).take(7) {
            if f.thumbnail.is_none()
                && let Some(owner) = self.owner.upgrade()
                && let Some(doc) = owner.read(cx).editor.document()
                && let Some(region) = doc.frame_thumbnail(
                    &self.mesh,
                    &f.image.asset,
                    f.previous,
                    f.image.pending.as_ref(),
                )
            {
                let mut pixels = region.rgba();
                for p in pixels.chunks_exact_mut(4) {
                    p.swap(0, 2);
                }
                let buffer =
                    image::RgbaImage::from_raw(MESH_THUMBNAIL_SIZE, MESH_THUMBNAIL_SIZE, pixels)
                        .unwrap();
                f.thumbnail = Some(Arc::new(RenderImage::new([image::Frame::new(buffer)])));
            }
            let text = format!("{}{}", if self.setup == Some(j) { "★ " } else { "" }, j);
            row = row.child(
                div()
                    .id(("seq-frame", j))
                    .test_support()
                    .flex()
                    .flex_col()
                    .items_center()
                    .p_1()
                    .rounded_sm()
                    .when(j == i, |d| d.bg(cx.theme().accent))
                    .when_some(f.thumbnail.clone(), |d, image| {
                        d.child(img(image).size(px(40.)))
                    })
                    .child(text)
                    .cursor_pointer()
                    .on_click(cx.listener(move |s, _, w, cx| s.select(j, w, cx))),
            );
        }
        row.child(
            Self::button("next-frame", "›", cx, move |s, w, cx| {
                s.select(i + 1, w, cx)
            })
            .disabled(i + 1 >= n),
        )
    }
}
fn natural_key(name: &str) -> Vec<(bool, usize, String)> {
    name.to_lowercase()
        .as_bytes()
        .chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit())
        .map(|run| {
            let digits = run[0].is_ascii_digit();
            let s = std::str::from_utf8(run).unwrap();
            let s = if digits { s.trim_start_matches('0') } else { s };
            (digits, if digits { s.len() } else { 0 }, s.to_owned())
        })
        .collect()
}

impl Render for SequenceDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use SequenceMode::*;
        let i = self.selected;
        let n = self.frames.len();
        let line = || div().flex().items_center().gap_2();
        let mut body = div().flex().flex_col().gap_2().child(self.strip(cx));
        if let Some(f) = self.frames.get(i) {
            body = body.child(format!(
                "{} / {n}   {} · {} × {}",
                i + 1,
                f.image.name,
                f.image.width,
                f.image.height
            ));
        }
        if let Some((_, _, duration)) = &self.motion {
            let mut modes = line();
            for (id, label, mode) in [
                ("hold", "sequence.hold", Hold),
                ("once", "sequence.once", Once),
                ("loop", "sequence.loop", Loop),
                ("ping", "sequence.pingpong", Pingpong),
            ] {
                let selected = matches!(
                    (self.mode, mode),
                    (OnceReverse, Once) | (LoopReverse, Loop) | (PingpongReverse, Pingpong)
                ) || self.mode == mode;
                modes = modes.child(
                    Self::button(id, t!(label), cx, move |s, _, _| s.mode = mode)
                        .selected(selected),
                );
            }
            modes = modes.child(
                Self::button("reverse", t!("sequence.reverse"), cx, |s, _, _| {
                    s.mode = match s.mode {
                        Once => OnceReverse,
                        Loop => LoopReverse,
                        Pingpong => PingpongReverse,
                        OnceReverse => Once,
                        LoopReverse => Loop,
                        PingpongReverse => Pingpong,
                        Hold => Hold,
                    }
                })
                .selected(matches!(
                    self.mode,
                    OnceReverse | LoopReverse | PingpongReverse
                ))
                .disabled(self.mode == Hold),
            );
            body = body
                .child(modes)
                .child(
                    line()
                        .child(t!("sequence.offset"))
                        .child(div().w(px(84.)).child(Input::new(&self.offset).xsmall()))
                        .child(t!("sequence.delay"))
                        .child(
                            div().w(px(126.)).child(
                                Input::new(&self.interval)
                                    .xsmall()
                                    .disabled(self.mode == Hold),
                            ),
                        )
                        .child(
                            Self::button(
                                "unit",
                                if self.fps { "FPS" } else { "s" },
                                cx,
                                |s, w, cx| {
                                    if let Ok(value) = s.interval.read(cx).value().parse::<f32>()
                                        && value > 0.
                                    {
                                        s.fps = !s.fps;
                                        s.interval.update(cx, |input, cx| {
                                            input.set_value((1. / value).to_string(), w, cx)
                                        });
                                    }
                                },
                            )
                            .disabled(self.mode == Hold),
                        ),
                )
                .child(format!("{} · {duration} s", t!("sequence.duration")));
        } else {
            body = body.child(t!("sequence.hint")).child(
                line()
                    .child(
                        Self::button("import-frames", t!("sequence.import"), cx, Self::import)
                            .disabled(self.loading),
                    )
                    .child(
                        Self::button("add-frame", t!("sequence.add"), cx, |s, _, _| {
                            s.pick = Some(0)
                        })
                        .disabled(self.available.is_empty()),
                    )
                    .child(
                        Self::button("set-setup", t!("sequence.setup"), cx, |s, _, _| {
                            s.setup = Some(s.selected)
                        })
                        .disabled(n == 0),
                    )
                    .child(
                        Self::button("earlier", "←", cx, |s, _, _| s.swap(s.selected - 1))
                            .disabled(i == 0),
                    )
                    .child(
                        Self::button("later", "→", cx, |s, _, _| s.swap(s.selected + 1))
                            .disabled(i + 1 >= n),
                    )
                    .child(
                        Self::button("remove", t!("sequence.remove"), cx, |s, _, _| s.remove())
                            .disabled(n == 0),
                    ),
            );
            if let Some(j) = self.pick {
                let image = &self.available[j];
                body = body.child(
                    line()
                        .child(
                            Self::button("prev-image", "‹", cx, move |s, _, _| {
                                s.pick = Some(j - 1)
                            })
                            .disabled(j == 0),
                        )
                        .child(format!(
                            "{} · {} × {}",
                            image.name, image.width, image.height
                        ))
                        .child(
                            Self::button("next-image", "›", cx, move |s, _, _| {
                                s.pick = Some(j + 1)
                            })
                            .disabled(j + 1 >= self.available.len()),
                        )
                        .child(Self::button("choose-image", "+", cx, move |s, _, _| {
                            s.add(s.available[j].clone())
                        })),
                );
            }
            if !self.removed.is_empty() && n > 0 {
                body = body.child(
                    Self::button(
                        "redirect",
                        format!("{} → {i}", t!("sequence.redirect")),
                        cx,
                        |s, _, _| s.redirect = Some(s.selected),
                    )
                    .selected(self.redirect == Some(i)),
                );
            }
            let mut impact = div()
                .id("sequence-impact")
                .max_h(px(96.))
                .overflow_y_scroll();
            for (name, time, index) in &self.readers {
                if index.is_none()
                    || index
                        .is_some_and(|j| self.frames.get(j).is_none_or(|f| f.previous != *index))
                {
                    let target = index.and_then(|j| {
                        self.frames
                            .iter()
                            .position(|f| f.previous == Some(j))
                            .or(self.redirect)
                    });
                    impact = impact.child(format!(
                        "{name} · {time} s · {}",
                        match index {
                            Some(old) => format!(
                                "{old} → {}",
                                target.map_or_else(|| "—".into(), |k| k.to_string())
                            ),
                            None => "↻".into(),
                        }
                    ));
                }
            }
            if !self.readers.is_empty() {
                body = body.child(t!("sequence.impact")).child(impact);
            }
        }
        body.when_some(self.error.clone(), |d, e| d.child(e)).child(
            line()
                .justify_end()
                .child(Self::button(
                    "cancel-sequence",
                    t!("sequence.cancel"),
                    cx,
                    |_, w, cx| w.close_dialog(cx),
                ))
                .child(
                    Self::button(
                        "apply-sequence",
                        t!("sequence.apply"),
                        cx,
                        |s, w, cx| match s.apply(cx) {
                            Ok(()) => w.close_dialog(cx),
                            Err(e) => s.error = Some(e.to_string()),
                        },
                    )
                    .primary()
                    .disabled(self.loading),
                ),
        )
    }
}
