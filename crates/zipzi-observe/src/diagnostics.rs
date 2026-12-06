//! GPU probes use the same frame, textures, mask roles and viewport as the artwork.
use std::collections::{BTreeSet, HashMap, HashSet};

use crate::{DrawableBounds, ObservationError, ObservationInput};
use serde_json::{json, Value};
use zipzi_contract::{
    evaluation::RenderCommand,
    model::BlendMode,
    observation::{ObservationDiagnostics, ObservationPixels},
};
use zipzi_core::DrawableFrame;
use zipzi_sdk::ConversionControl;

fn error(code: &str, message: impl Into<String>) -> ObservationError {
    ObservationError {
        code: code.into(),
        message: message.into(),
        asset_id: None,
    }
}

fn group_paths(frame: &DrawableFrame) -> Result<HashMap<&str, Vec<&str>>, ObservationError> {
    let mut path_elements = 0usize;
    let mut paths = HashMap::new();
    let mut stack = Vec::new();
    for cmd in &frame.render_plan {
        match cmd {
            RenderCommand::BeginOffscreen { offscreen_id } => stack.push(offscreen_id.as_str()),
            RenderCommand::EndOffscreen { .. } => {
                stack.pop();
            }
            RenderCommand::DrawMesh { mesh_id } => {
                path_elements = path_elements.saturating_add(stack.len());
                if path_elements > 65536 {
                    return Err(error(
                        "RESOURCE_LIMIT",
                        "Offscreen path selection exceeds 65536 entries",
                    ));
                }
                if !stack.is_empty() {
                    paths.insert(mesh_id.as_str(), stack.clone());
                }
            }
        }
    }
    Ok(paths)
}

pub(super) fn render(
    input: &ObservationInput,
    options: &ObservationDiagnostics,
    width: u32,
    height: u32,
    bounds: &[DrawableBounds],
    control: &ConversionControl,
    mut draw: impl FnMut(&DrawableFrame) -> Result<Vec<u8>, ObservationError>,
) -> Result<(Vec<u8>, Option<Value>), ObservationError> {
    let mut report = json!({"version": zipzi_contract::observation::DIAGNOSTICS_VERSION});
    let frame = &input.frame;
    let selected = options
        .isolate
        .as_ref()
        .map(|targets| {
            zipzi_sdk::resolve_mesh_ids_controlled(
                &input.authoring.meshes,
                &input.authoring.parts,
                targets,
                control,
            )
        })
        .transpose()
        .map_err(|e| error(&e.code, e.message))?;
    let paths = if selected.is_some() || options.pixels.is_some() {
        group_paths(frame)?
    } else {
        HashMap::new()
    };
    let mut isolated;
    let scene = if let Some(ids) = selected {
        let set: HashSet<_> = ids.iter().map(String::as_str).collect();
        let mut masks = BTreeSet::new();
        let mut groups = BTreeSet::new();
        let mut background = false;
        isolated = frame.clone();
        // Visibility gates color draws. Raw mask draws still sample the original geometry and texture.
        for d in &mut isolated.drawables {
            d.visible &= set.contains(d.id.as_str());
            if set.contains(d.id.as_str()) {
                masks.extend(d.masks.iter().cloned());
                groups.extend(paths.get(d.id.as_str()).into_iter().flatten().copied());
                background |= d.raw_blend_mode.is_some() || d.blend_mode != BlendMode::Normal;
            }
        }
        for group in &frame.offscreens {
            if groups.contains(group.id.as_str()) {
                masks.extend(group.masks.iter().cloned());
                background |= group.blend_mode != 0;
            }
        }
        report["isolation"] = json!({
            "mesh_ids": ids,
            "mask_sources": masks,
            "offscreens": groups,
            "background": "transparent",
            "background_dependent": background,
        });
        &isolated
    } else {
        frame
    };
    let rgba = draw(scene)?;
    if let Some(probe) = &options.pixels {
        report["pixels"] = inspect(
            scene, probe, &rgba, width, height, bounds, &paths, control, &mut draw,
        )?;
    }
    Ok((rgba, Some(report)))
}

fn inspect(
    scene: &DrawableFrame,
    probe: &ObservationPixels,
    rgba: &[u8],
    width: u32,
    height: u32,
    bounds: &[DrawableBounds],
    paths: &HashMap<&str, Vec<&str>>,
    control: &ConversionControl,
    draw: &mut impl FnMut(&DrawableFrame) -> Result<Vec<u8>, ObservationError>,
) -> Result<Value, ObservationError> {
    let [left, top, right, bottom] = probe.region;
    let cols = (right - left) as usize;
    let area = cols * (bottom - top) as usize;
    let offset =
        |i: usize| ((top as usize + i / cols) * width as usize + left as usize + i % cols) * 4;
    let mut indices: Vec<_> = scene
        .drawables
        .iter()
        .enumerate()
        .filter(|(_, d)| d.visible && d.renderable && d.opacity > 0. && !d.indices.is_empty())
        .map(|(i, _)| i)
        .collect();
    // Offscreen groups can composite their own surfaces. A mesh's rectangle is
    // sufficient to cull its isolated draw, not to classify the scene's blend semantics.
    let ordinary = indices.iter().all(|&i| {
        let d = &scene.drawables[i];
        d.blend_mode == BlendMode::Normal
            && d.raw_blend_mode.is_none()
            && paths.get(d.id.as_str()).is_none_or(Vec::is_empty)
    });
    indices.retain(|&i| {
        bounds[i]
            .bounds
            .is_some_and(|(x0, y0, x1, y1)| x0 < right && left < x1 && y0 < bottom && top < y1)
    });
    indices.sort_by_key(|&i| std::cmp::Reverse((scene.drawables[i].render_order, i)));
    let passes = indices.len() + usize::from(probe.without_mesh.is_some());
    if passes > 64 || passes as u64 * u64::from(width) * u64::from(height) > 64_000_000 {
        return Err(error(
            "RESOURCE_LIMIT",
            "Pixel diagnostic render budget exceeded",
        ));
    }
    let mut report = json!({
        "region": probe.region,
        "threshold": probe.threshold,
        "total_pixels": area,
        "attribution": if ordinary { "source_over" } else { "unsupported_compositing" },
    });
    if area == 1 {
        let k = offset(0);
        report["rgba"] = json!(&rgba[k..k + 4]);
    }
    let mut probe_scene = scene.clone();
    for d in &mut probe_scene.drawables {
        d.visible = false;
    }
    let mut remaining = vec![1_f64; area];
    let mut layers = Vec::new();
    let mut run_count = 0;
    let mut foremost = None;
    for i in indices {
        control.check().map_err(|e| error(&e.code, e.message))?;
        probe_scene.drawables[i].visible = true;
        let layer = draw(&probe_scene)?;
        probe_scene.drawables[i].visible = false;
        let d = &scene.drawables[i];
        let mut item = json!({
            "mesh_id": d.id,
            "offscreens": paths.get(d.id.as_str()).cloned().unwrap_or_default(),
            "mask_sources": d.masks,
        });
        if ordinary {
            let mut count = 0;
            let mut bounds = None;
            let mut runs = Vec::<[u32; 3]>::new();
            for (j, transmission) in remaining.iter_mut().enumerate() {
                let alpha = layer[offset(j) + 3];
                let contribution = f64::from(alpha) * *transmission;
                *transmission *= 1. - f64::from(alpha) / 255.;
                if area == 1 {
                    item["coverage_alpha"] = json!(alpha);
                    item["contribution_alpha"] = json!(contribution);
                }
                if contribution <= 0. || contribution < f64::from(probe.threshold) {
                    continue;
                }
                let x = left + (j % cols) as u32;
                let y = top + (j / cols) as u32;
                expand(&mut bounds, x, y);
                count += 1;
                if area == 1 && foremost.is_none() {
                    foremost = Some(&d.id);
                }
                if let Some(last) = runs.last_mut().filter(|last| last[0] == y && last[2] == x) {
                    last[2] = x + 1;
                } else {
                    run_count += 1;
                    if run_count > 16384 {
                        return Err(error(
                            "RESOURCE_LIMIT",
                            "Visible contour exceeds 16384 scanline runs",
                        ));
                    }
                    runs.push([y, x, x + 1]);
                }
            }
            item["visible_pixels"] = json!(count);
            item["bounds"] = json!(bounds);
            item["visible_runs"] = json!(runs);
        } else if area == 1 {
            item["isolated_rgba"] = json!(&layer[offset(0)..offset(0) + 4]);
        }
        layers.push(item);
    }
    if ordinary && area == 1 {
        report["front_mesh_id"] = json!(foremost);
    }
    report["layers"] = json!(layers);
    if let Some(id) = &probe.without_mesh {
        let index = scene
            .drawables
            .iter()
            .position(|d| d.id == *id)
            .ok_or_else(|| error("MISSING_MESH", id))?;
        control.check().map_err(|e| error(&e.code, e.message))?;
        probe_scene
            .drawables
            .iter_mut()
            .zip(&scene.drawables)
            .for_each(|(d, original)| d.visible = original.visible);
        probe_scene.drawables[index].visible = false;
        let without = draw(&probe_scene)?;
        let mut count = 0;
        let mut bounds = None;
        let mut max_delta = 0;
        for j in 0..area {
            let k = offset(j);
            let delta = (0..4)
                .map(|c| rgba[k + c].abs_diff(without[k + c]))
                .max()
                .unwrap_or(0);
            if delta > 0 {
                count += 1;
                max_delta = max_delta.max(delta);
                expand(
                    &mut bounds,
                    left + (j % cols) as u32,
                    top + (j / cols) as u32,
                );
            }
        }
        report["without_mesh"] = json!({
            "mesh_id": id, "changed_pixels": count, "bounds": bounds, "max_rgba_delta": max_delta,
        });
    }
    Ok(report)
}

fn expand(bounds: &mut Option<[u32; 4]>, x: u32, y: u32) {
    *bounds = Some(bounds.map_or([x, y, x + 1, y + 1], |[l, t, r, b]| {
        [l.min(x), t.min(y), r.max(x + 1), b.max(y + 1)]
    }));
}
