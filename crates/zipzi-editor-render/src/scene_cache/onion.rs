//! Prepare viewport-only color layers on the render worker. A reference is
//! flattened with its original masks, blend modes and opacity before filtering.
use super::{SceneCache, SceneInput};
use std::{borrow::Cow, collections::HashSet, sync::Arc};
use zipzi_core::{
    Drawable, DrawableFrame, Vec2,
    evaluation::{
        OffscreenFrame,
        RenderCommand::{self, *},
    },
};
use zipzi_editor_core::{
    ObjectKind, OnionImage, OnionLayer, OnionPreview, SceneSnapshot, SceneTexture,
};
use zipzi_render::{CompositeFilter, RenderModel};

impl SceneInput<'_> {
    pub(crate) fn prepare_textures(&self) -> Cow<'_, [SceneTexture]> {
        let sources = self.textures();
        if !matches!(self, Self::Full(scene) if scene.onion.as_ref().is_some_and(|o| o.plan.settings.guides()))
        {
            return Cow::Borrowed(sources);
        }
        let mut asset_id = "zipzi-editor:onion:guides".to_owned();
        while sources.iter().any(|t| t.asset_id == asset_id) {
            asset_id.push('_');
        }
        let mut result = sources.to_vec();
        result.push(SceneTexture {
            asset_id,
            cache_key: "zipzi-editor:white".into(),
            width: 1,
            height: 1,
            rgba: Arc::from([255; 4]),
        });
        Cow::Owned(result)
    }
}

impl<T> SceneCache<T> {
    pub(crate) fn prepare_model(
        &mut self,
        scene: &SceneInput<'_>,
        previous: Option<&SceneSnapshot>,
        scale: f32,
        textures: &[SceneTexture],
    ) -> anyhow::Result<Option<RenderModel>> {
        match scene {
            SceneInput::Full(scene)
                if previous.is_none_or(|last| !super::same_scene(last, scene)) =>
            {
                self.render_model(scene, scale, textures).map(Some)
            }
            SceneInput::Playback(_) => {
                self.onion.clear();
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    pub(crate) fn render_model(
        &mut self,
        scene: &SceneSnapshot,
        scale: f32,
        textures: &[SceneTexture],
    ) -> anyhow::Result<RenderModel> {
        let mut model = RenderModel::from(scene.render_frame()?);
        let Some(preview) = &scene.onion else {
            self.onion.clear();
            return Ok(model);
        };
        let layers = self.onion.layers(preview);
        if layers.is_empty() {
            return Ok(model);
        }
        let frame = Arc::make_mut(&mut model.frame);
        let mut prefix = "zipzi-editor:onion:".to_owned();
        while frame.drawables.iter().any(|m| m.id.starts_with(&prefix))
            || frame.offscreens.iter().any(|g| g.id.starts_with(&prefix))
        {
            prefix.push('_');
        }
        let mut commands = Vec::new();
        let settings = preview.plan.settings;
        for (i, layer) in layers.iter().rev().enumerate() {
            let name = format!("{prefix}{i}");
            if settings.image != OnionImage::None {
                append_image(
                    frame,
                    &mut model.filters,
                    &mut commands,
                    preview,
                    layer,
                    &name,
                );
            }
            if settings.guides() {
                let mut lines = Lines::default();
                lines.collect(preview, layer, scale);
                if !lines.positions.is_empty() {
                    let id = format!("{name}:lines");
                    commands.push(DrawMesh {
                        mesh_id: id.clone(),
                    });
                    frame.drawables.push(lines.mesh(id, layer, textures));
                }
            }
        }
        if !commands.is_empty() {
            let mut main = std::mem::take(&mut frame.render_plan);
            if main.is_empty() {
                main = implicit_plan(&scene.viewport_frame);
            }
            if settings.above {
                main.extend(commands);
                frame.render_plan = main;
            } else {
                commands.extend(main);
                frame.render_plan = commands;
            }
        }
        Ok(model)
    }
}

fn implicit_plan(frame: &DrawableFrame) -> Vec<RenderCommand> {
    let mut draws = frame
        .drawables
        .iter()
        .filter(|d| d.renderable)
        .collect::<Vec<_>>();
    draws.sort_by_key(|d| d.render_order);
    draws
        .into_iter()
        .map(|d| DrawMesh {
            mesh_id: d.id.clone(),
        })
        .collect()
}

fn color(rgb: u32) -> [f32; 4] {
    let [_, r, g, b] = rgb.to_be_bytes();
    [r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.]
}

fn append_image(
    frame: &mut DrawableFrame,
    filters: &mut Vec<CompositeFilter>,
    out: &mut Vec<RenderCommand>,
    preview: &OnionPreview,
    layer: &OnionLayer,
    id: &str,
) {
    let source = &layer.frame;
    let visible: HashSet<_> = source
        .drawables
        .iter()
        .filter(|d| {
            d.renderable && d.visible && d.opacity > 0. && preview.includes(ObjectKind::Mesh, &d.id)
        })
        .map(|d| d.id.as_str())
        .collect();
    if visible.is_empty() || layer.model_opacity <= 0. {
        return;
    }
    let (filter, tint) = match preview.plan.settings.image {
        OnionImage::None => return,
        OnionImage::Original => (CompositeFilter::Normal, [1.; 4]),
        OnionImage::Tint => (CompositeFilter::Tint, color(layer.sample.color)),
        OnionImage::Silhouette => (CompositeFilter::Silhouette, color(layer.sample.color)),
        OnionImage::Outline => (CompositeFilter::Outline, color(layer.sample.color)),
    };
    let name = |key: &str| format!("{id}:object:{key}");
    filters.resize(frame.offscreens.len(), CompositeFilter::Normal);
    filters.push(filter);
    frame.offscreens.push(OffscreenFrame {
        id: id.into(),
        runtime_id: id.into(),
        enabled: true,
        opacity: layer.sample.opacity,
        multiply_color: tint,
        ..Default::default()
    });
    out.push(BeginOffscreen {
        offscreen_id: id.into(),
    });
    let implicit;
    let plan = if source.render_plan.is_empty() {
        implicit = implicit_plan(source);
        &implicit
    } else {
        &source.render_plan
    };

    // Keep only ancestors of included draws. Raw mask inputs still require
    // one (invisible) draw command, even if their own group was excluded.
    let mut groups = HashSet::new();
    let mut stack = Vec::new();
    for command in plan {
        match command {
            BeginOffscreen { offscreen_id } => stack.push(offscreen_id.as_str()),
            EndOffscreen { .. } => {
                stack.pop();
            }
            DrawMesh { mesh_id } if visible.contains(mesh_id.as_str()) => {
                groups.extend(stack.iter().copied())
            }
            _ => {}
        }
    }
    let mut masks = HashSet::new();
    for group in source
        .offscreens
        .iter()
        .filter(|g| groups.contains(g.id.as_str()))
    {
        masks.extend(group.masks.iter().map(String::as_str));
        let mut g = group.clone();
        g.id = name(&group.id);
        g.runtime_id = g.id.clone();
        g.parent_offscreen_id = Some(
            group
                .parent_offscreen_id
                .as_deref()
                .map_or_else(|| id.into(), name),
        );
        g.masks = group.masks.iter().map(|m| name(m)).collect();
        frame.offscreens.push(g);
    }
    for d in &source.drawables {
        if visible.contains(d.id.as_str()) {
            masks.extend(d.masks.iter().map(String::as_str));
        }
    }
    let mut slots = vec![None; source.drawables.len()];
    for (slot, d) in source.drawables.iter().enumerate() {
        let draw = visible.contains(d.id.as_str());
        if !draw && !masks.contains(d.id.as_str()) {
            continue;
        }
        let mut mesh = d.clone();
        mesh.id = name(&d.id);
        mesh.runtime_id = mesh.id.clone();
        mesh.opacity *= layer.model_opacity;
        if draw {
            mesh.masks = d.masks.iter().map(|m| name(m)).collect();
        } else {
            mesh.visible = false;
            mesh.masks.clear();
            out.push(DrawMesh {
                mesh_id: mesh.id.clone(),
            });
        }
        slots[slot] = Some(frame.drawables.len());
        frame.drawables.push(mesh);
    }
    for clip in &source.polygon_clips {
        let drawables: Vec<_> = clip.drawables.iter().filter_map(|&i| slots[i]).collect();
        if !drawables.is_empty() {
            frame
                .polygon_clips
                .push(zipzi_core::evaluation::PolygonClip {
                    drawables,
                    ..clip.clone()
                });
        }
    }
    for command in plan {
        out.push(match command {
            DrawMesh { mesh_id } if visible.contains(mesh_id.as_str()) => DrawMesh {
                mesh_id: name(mesh_id),
            },
            BeginOffscreen { offscreen_id } if groups.contains(offscreen_id.as_str()) => {
                BeginOffscreen {
                    offscreen_id: name(offscreen_id),
                }
            }
            EndOffscreen { offscreen_id } if groups.contains(offscreen_id.as_str()) => {
                EndOffscreen {
                    offscreen_id: name(offscreen_id),
                }
            }
            _ => continue,
        });
    }
    out.push(EndOffscreen {
        offscreen_id: id.into(),
    });
}

#[derive(Default)]
struct Lines {
    positions: Vec<Vec2>,
    indices: Vec<u32>,
}

impl Lines {
    fn collect(&mut self, preview: &OnionPreview, layer: &OnionLayer, scale: f32) {
        let settings = preview.plan.settings;
        let mut line = |a: Vec2, b: Vec2| {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let length = dx.hypot(dy);
            if length <= f32::EPSILON {
                return;
            }
            let r = 0.75 / (scale * length);
            let (u, v) = (-dy * r, dx * r);
            let i = self.positions.len() as u32;
            self.positions.extend([
                Vec2::new(a.x + u, a.y + v),
                Vec2::new(a.x - u, a.y - v),
                Vec2::new(b.x - u, b.y - v),
                Vec2::new(b.x + u, b.y + v),
            ]);
            self.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
        };
        if settings.meshes {
            for d in &layer.frame.drawables {
                if !d.visible || !d.enabled || !preview.includes(ObjectKind::Mesh, &d.id) {
                    continue;
                }
                let mut edges = HashSet::new();
                for t in d.indices.chunks_exact(3) {
                    for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        if edges.insert((a.min(b), a.max(b)))
                            && let (Some(&start), Some(&end)) =
                                (d.positions.get(a as usize), d.positions.get(b as usize))
                        {
                            line(start, end);
                        }
                    }
                }
            }
        }
        if settings.bones {
            for (id, a, b) in layer.bones.iter() {
                if preview.includes(ObjectKind::Bone, id) {
                    line(*a, *b);
                }
            }
        }
        if settings.deformers {
            for d in &layer.frame.deformers {
                if !d.enabled || !preview.includes(ObjectKind::Deformer, &d.id) {
                    continue;
                }
                if let Some(width) = preview.warp_columns(&d.id) {
                    for (i, &p) in d.points.iter().enumerate() {
                        if i % width != 0 {
                            line(d.points[i - 1], p);
                        }
                        if i >= width {
                            line(d.points[i - width], p);
                        }
                    }
                } else if let [origin, x, y] = d.points.as_slice() {
                    for end in [x, y] {
                        let (dx, dy) = (end.x - origin.x, end.y - origin.y);
                        let length = dx.hypot(dy);
                        if length > 0. {
                            let r = 20. / (scale * length);
                            line(*origin, Vec2::new(origin.x + dx * r, origin.y + dy * r));
                        }
                    }
                }
            }
        }
    }

    fn mesh(self, id: String, layer: &OnionLayer, textures: &[SceneTexture]) -> Drawable {
        let slot = textures.len() - 1;
        Drawable {
            runtime_id: id.clone(),
            id,
            texture_asset_id: textures[slot].asset_id.clone(),
            texture_slot: slot as i32,
            opacity: layer.sample.opacity,
            multiply_color: color(layer.sample.color),
            uvs: vec![Vec2::new(0.5, 0.5); self.positions.len()].into(),
            positions: self.positions,
            indices: self.indices.into(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_editor_core::{Document, Editor, ViewportId, ViewportMetrics};

    fn face() -> anyhow::Result<Editor> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/function/calls/face-v53.zipzi");
        let mut editor = Editor::from_document(Document::open(&path)?);
        let viewport = ViewportId::new();
        editor.register_primary_viewport(viewport, editor.workspace())?;
        editor.set_viewport_metrics(
            viewport,
            ViewportMetrics {
                width: 640.,
                height: 480.,
                scale_factor: 1.,
            },
        );
        editor.open_character_axis(
            editor.active_id().unwrap(),
            "54000000-0000-0000-0000-000000000001",
        )?;
        editor.edit_onion(|onion| onion.settings.enabled = true);
        Ok(editor)
    }

    #[test]
    fn muted_parameter_rows_drop_their_keys_and_fixed_coordinates_survive_drag_cancel()
    -> anyhow::Result<()> {
        use zipzi_contract::kernel_tasks::ClipSelectionMode;
        use zipzi_editor_core::TimelineId;
        let mut editor = face()?;
        let doc = editor.active_id().unwrap();
        let markers = |e: &Editor| e.onion_markers(&e.function_projection().unwrap()).unwrap();
        let axis = markers(&editor).axis;
        let view = editor.document().unwrap().parameter_timeline().unwrap();
        let items = view
            .groups
            .iter()
            .flat_map(|g| g.items.iter().cloned())
            .collect::<Vec<_>>();
        editor.toggle_parameter_items(doc, view.source(), ClipSelectionMode::Exclude, &items)?;
        assert!(markers(&editor).samples.is_empty());
        assert!(editor.preview()?.scene.onion.is_none());
        editor.toggle_parameter_comparison(doc)?;
        assert_eq!(markers(&editor).samples.len(), 2);
        editor.edit_onion(|s| {
            s.settings.parameter.counts = [0, 0];
            s.pin(axis.clone(), -5.);
            s.pin(axis.clone(), 5.);
        });
        let panel = TimelineId::new();
        editor.set_timeline_visible(panel, true);
        let binding = editor.timeline_binding(panel).unwrap();
        let drag = editor.begin_onion_drag(binding, axis.clone(), -5.).unwrap();
        assert!(editor.move_onion_drag(drag, 5.));
        assert_eq!(markers(&editor).samples.len(), 1);
        assert!(editor.move_onion_drag(drag, 10.));
        assert_eq!(markers(&editor).samples.len(), 2);
        editor.unregister_timeline(panel);
        assert!(!editor.move_onion_drag(drag, 15.));
        editor.end_onion_drag(drag, true);
        assert_eq!(editor.document().unwrap().onion.pins(&axis), [-5., 5.]);
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
        Ok(())
    }

    #[test]
    fn parameter_layers_preserve_live_draws_and_support_guides_alone() -> anyhow::Result<()> {
        let mut editor = face()?;
        let mut cache = SceneCache::<()>::default();
        for (image, above) in [
            (OnionImage::Tint, true),
            (OnionImage::Original, false),
            (OnionImage::None, true),
        ] {
            editor.edit_onion(|s| {
                s.settings.image = image;
                s.settings.above = above;
                s.settings.meshes = image == OnionImage::None;
            });
            let scene = editor.preview()?.scene;
            let repeated = editor.preview()?.scene;
            assert_eq!(
                super::super::same_scene(&scene, &repeated),
                image != OnionImage::None
            );
            let input = SceneInput::Full(&scene);
            let textures = input.prepare_textures();
            let model = cache.render_model(&scene, 1., &textures)?;
            let status = zipzi_render::validate_frame(&model.frame);
            assert!(status.is_ok(), "{status:?}");
            let main = &scene.viewport_frame;
            assert!(model.frame.drawables.len() > main.drawables.len());
            assert!(model.frame.drawables.starts_with(&main.drawables));
            let plan = &model.frame.render_plan;
            assert!(if above {
                plan.starts_with(&main.render_plan)
            } else {
                plan.ends_with(&main.render_plan)
            });
            if image == OnionImage::None {
                assert_eq!(textures.len(), scene.textures.len() + 1);
                assert_eq!(model.frame.offscreens.len(), main.offscreens.len());
            } else {
                assert_eq!(model.frame.offscreens.len(), main.offscreens.len() + 2);
            }
        }
        editor.edit_onion(|s| s.settings.meshes = false);
        let scene = editor.preview()?.scene;
        assert!(scene.onion.is_none());
        assert!(Arc::ptr_eq(
            &cache.render_model(&scene, 1., &scene.textures)?.frame,
            &scene.viewport_frame
        ));
        Ok(())
    }

    #[test]
    fn affected_subset_keeps_hidden_mask_and_nested_groups_only() -> anyhow::Result<()> {
        let mut editor = face()?;
        let scene = editor.preview()?.scene;
        let preview = scene.onion.unwrap();
        let mut layer = zipzi_editor_core::OnionCache::default()
            .layers(&preview)
            .remove(0);
        let mesh = layer
            .frame
            .drawables
            .iter()
            .find(|d| preview.includes(ObjectKind::Mesh, &d.id))
            .unwrap()
            .clone();
        let mut mask = mesh.clone();
        mask.id = "mask".into();
        let mut excluded = mesh.clone();
        excluded.id = "unrelated".into();
        let group = OffscreenFrame {
            id: "group".into(),
            masks: vec![mask.id.clone()],
            enabled: true,
            opacity: 1.,
            ..Default::default()
        };
        layer.frame = Arc::new(DrawableFrame {
            render_plan: vec![
                DrawMesh {
                    mesh_id: mask.id.clone(),
                },
                DrawMesh {
                    mesh_id: excluded.id.clone(),
                },
                BeginOffscreen {
                    offscreen_id: group.id.clone(),
                },
                DrawMesh {
                    mesh_id: mesh.id.clone(),
                },
                EndOffscreen {
                    offscreen_id: group.id.clone(),
                },
            ],
            drawables: vec![mask, excluded, mesh],
            offscreens: vec![group],
            ..Default::default()
        });
        let mut frame = DrawableFrame::default();
        let mut commands = Vec::new();
        append_image(
            &mut frame,
            &mut vec![],
            &mut commands,
            &preview,
            &layer,
            "ref",
        );
        frame.render_plan = commands;
        let status = zipzi_render::validate_frame(&frame);
        assert!(status.is_ok(), "{status:?}");
        assert_eq!(frame.drawables.len(), 2);
        assert!(!frame.drawables[0].visible);
        assert_eq!(frame.offscreens[1].masks, [frame.drawables[0].id.clone()]);
        Ok(())
    }
}
