//! Final-pose export. Sample the native playback graph before discarding constraints,
//! control parameters and shared calls. Bones under one identity root store solved
//! model-space transforms. A mesh retains its bind weights and gets residual deform
//! keys only where skinning the solved bones does not reproduce its final vertices.
use super::*;
use zipzi_animation::MotionPreview;
use zipzi_core::{evaluation::EvaluatedRigPose, Drawable};
mod mesh;
mod tracks;

type ResultOf<T> = Result<T, EncodeError>;

struct Frame {
    geometry: DrawableFrame,
    worlds: Vec<BoneWorld>,
}
fn sample(
    preview: &mut MotionPreview,
    time: f32,
    id: &str,
    check: &impl Fn() -> Result<(), Status>,
) -> ResultOf<Frame> {
    let err = |e: zipzi_animation::AnimationError| problem(id, &format!("Sample at {time}s: {e}"));
    preview
        .advance_to_with_progress(time, |_, _| check().is_ok())
        .map_err(err)?;
    let mut pose = EvaluatedRigPose::default();
    let mut geometry = preview
        .evaluate_observation(Some(&mut pose), None)
        .map_err(err)?;
    zipzi_animation::apply_model_opacity(&mut geometry, preview.snapshot().model_opacity)
        .map_err(err)?;
    if !geometry.polygon_clips.is_empty() || !geometry.offscreens.is_empty() {
        return Err(problem(
            id,
            "Cannot flatten clipping polygons or offscreen compositing into mesh tracks",
        ));
    }
    Ok(Frame {
        geometry,
        worlds: pose.worlds,
    })
}

const ROOT: &str = "__baked_root";
struct Scene {
    bones: Vec<String>,
    setup: Vec<tracks::Transform>,
    meshes: Vec<mesh::Binding>,
}
fn unique(used: &mut HashSet<String>, base: &str, kind: &str) -> String {
    let name = if base.trim().is_empty() { kind } else { base };
    if used.insert(name.to_owned()) {
        return name.to_owned();
    }
    for n in 2.. {
        let candidate = format!("{name}_{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!()
}

pub(super) fn encode(
    doc: &DocumentState,
    label: Option<&str>,
    check: &impl Fn() -> Result<(), Status>,
) -> ResultOf<SpineExport> {
    let setup = sample(&mut MotionPreview::new(doc), 0., doc.id(), check)?;
    let (version, format) = spine_version(doc);
    let mut data = json!({"skeleton":{"spine":label.unwrap_or(version),"images":"images/"}});
    let root = ROOT;
    let mut bones = vec![json!({"name":root})];
    let mut names = HashSet::from([root.to_owned()]);
    let mut indices = HashMap::new();
    let mut scene = Scene {
        bones: vec![],
        setup: vec![],
        meshes: vec![],
    };
    for (i, b) in doc.rig().into_iter().flat_map(|r| &r.bones).enumerate() {
        let name = unique(&mut names, &b.name, "bone");
        indices.insert(b.id.clone(), i + 1);
        let w = setup
            .worlds
            .get(i)
            .ok_or_else(|| problem(&b.id, "Missing evaluated bone"))?;
        let mut t = tracks::transform(w);
        for scale in &mut t[3..5] {
            if scale.abs() < 1e-7 {
                *scale = 1.;
            }
        }
        bones.push(json!({"name":name,"parent":root,"length":b.length,"x":t[0],"y":t[1],"rotation":t[2],"scaleX":t[3],"scaleY":t[4],"shearY":t[5]}));
        scene.bones.push(name);
        scene.setup.push(t);
    }
    data["bones"] = Value::Array(bones);
    let mut pages = BTreeMap::new();
    scene.meshes = mesh::build(doc, &setup, &indices, &mut data, &mut pages, check)?;
    let (atlas, images) = atlas_pages(doc, pages, check)?;
    let mut events = json!({});
    let mut playback = vec![];
    let mut names = HashSet::new();
    // Serialize each clip before sampling the next one. Never retain the expanded
    // JSON trees or evaluated geometry for all animations at once.
    let mut skeleton = String::from("{\"animations\":{");
    let motions = || doc.motion_order().iter().filter_map(|id| doc.motion(id));
    let expression_duration = motions()
        .map(|m| m.duration)
        .reduce(f32::max)
        .filter(|v| *v > 0.)
        .unwrap_or(1.);
    let expression_fps = motions().map(|m| m.fps).reduce(f32::max).unwrap_or(30.);
    // Expressions may only change an animated control's gain. Their neutral
    // pose alone cannot capture that effect. Keep the unmodified loops too.
    let variants = doc
        .motion_order()
        .iter()
        .filter(|id| doc.motion(id).is_some_and(|m| m.looping))
        .flat_map(|id| {
            doc.expression_order()
                .iter()
                .filter(|e| doc.expression_calls(e).next().is_some())
                .map(move |e| (id, Some(e)))
        });
    for (id, overlay) in doc
        .motion_order()
        .iter()
        .chain(doc.expression_order())
        .map(|id| (id, None))
        .chain(variants)
    {
        check()?;
        let mut preview = MotionPreview::new(doc);
        preview.set_motion_fades_enabled(false);
        let err = |e: zipzi_animation::AnimationError| problem(id, &e.to_string());
        let (base, duration, fps, looping, fade_in, fade_out) = if let Some(c) = doc.motion(id) {
            preview.schedule_motion(id, 0.).map_err(err)?;
            (&c.name, c.duration, c.fps, c.looping, c.fade_in, c.fade_out)
        } else {
            let e = doc
                .expression(id)
                .ok_or_else(|| problem(id, "Missing expression"))?;
            preview.schedule_expression(id, 0.).map_err(err)?;
            (
                &e.name,
                expression_duration,
                expression_fps,
                false,
                e.fade_in,
                e.fade_out,
            )
        };
        let combined;
        let base = if let Some(e) = overlay {
            preview.schedule_expression(e, 0.).map_err(err)?;
            combined = format!("{base} + {}", doc.expression(e).unwrap().name);
            &combined
        } else {
            base
        };
        let name = unique(&mut names, base, "animation");
        let mut out = scene.animation(&mut preview, id, duration, fps, check)?;
        // Native loops hold the last frame for one additional frame interval.
        let period = doc.motion(id).map_or(duration, |m| m.playback_period());
        out["bones"][ROOT]["translatex"] = json!([{"time":period,"value":0}]);
        if let Some(c) = doc.motion(id) {
            animation::write_events(c, &mut events, &mut out, &mut 0., check)?;
        }
        if !playback.is_empty() {
            skeleton.push(',');
        }
        skeleton.push_str(&json!(name).to_string());
        skeleton.push(':');
        skeleton.push_str(&out.to_string());
        playback.push(json!({"animation":name,"loop":looping,"duration":duration,"fps":fps,"fade_in":fade_in,"fade_out":fade_out}));
    }
    if events != json!({}) {
        data["events"] = events;
    }
    skeleton.push_str("},");
    skeleton.push_str(&data.to_string()[1..]);
    Ok(SpineExport {
        format,
        skeleton,
        atlas,
        images,
        playback,
    })
}

impl Scene {
    fn animation(
        &self,
        preview: &mut MotionPreview,
        id: &str,
        duration: f32,
        fps: f32,
        check: &impl Fn() -> Result<(), Status>,
    ) -> ResultOf<Value> {
        let count = (duration as f64 * fps as f64).ceil() as usize;
        if !(fps > 0. && fps.is_finite() && duration >= 0. && duration.is_finite())
            || count > 1_000_000
        {
            return Err(problem(id, "Invalid or excessive sample count"));
        }
        let mut times = Vec::new();
        let mut bones = vec![Vec::new(); self.bones.len()];
        let mut slots: Vec<_> = self
            .meshes
            .iter()
            .map(|_| mesh::Timeline::default())
            .collect();
        let mut previous: Vec<_> = (0..slots.len()).collect();
        let mut orders = Vec::new();
        for i in 0..=count {
            check()?;
            let time = if i == count { duration } else { i as f32 / fps };
            if i < count && time >= duration {
                continue;
            }
            let frame = sample(preview, time, id, check)?;
            if frame.worlds.len() != bones.len() {
                return Err(problem(id, "Inconsistent bone count"));
            }
            for (keys, w) in bones.iter_mut().zip(&frame.worlds) {
                keys.push(tracks::transform(w));
            }
            let mut order = Vec::with_capacity(slots.len());
            for (index, (binding, keys)) in self.meshes.iter().zip(&mut slots).enumerate() {
                let draw = binding.drawable(&frame)?;
                order.push((draw.render_order, index));
                keys.push(binding, draw, &frame.worlds)?;
            }
            order.sort_unstable();
            let sorted: Vec<_> = order.into_iter().map(|(_, i)| i).collect();
            if sorted != previous {
                let mut rank = vec![0; sorted.len()];
                for (i, &slot) in sorted.iter().enumerate() {
                    rank[slot] = i;
                }
                let offsets: Vec<_> = rank
                    .iter()
                    .enumerate()
                    .filter(|(i, r)| *i != **r)
                    .map(|(i, &r)| json!({"slot":self.meshes[i].name,"offset":r as i64-i as i64}))
                    .collect();
                orders.push(json!({"time":time,"offsets":offsets}));
                previous = sorted;
            }
            times.push(time);
        }
        let mut out = json!({});
        for (i, values) in bones.into_iter().enumerate() {
            check()?;
            tracks::write(&mut out, &self.bones[i], self.setup[i], &times, values);
        }
        for (binding, keys) in self.meshes.iter().zip(slots) {
            check()?;
            keys.write(&mut out, binding, &times)?;
        }
        if !orders.is_empty() {
            out["drawOrder"] = Value::Array(orders);
        }
        Ok(out)
    }
}
