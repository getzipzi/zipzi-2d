//! Opt-in, deterministic, local-only differential test. The reference writer
//! lives in the baseline commit. Never commit models or exported frame data.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
use zipzi_core::{state::DocumentState, DrawableFrame, FrameEvaluator, PreviewValues, Vec2};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct Node {
    runtime: String,
    parent: String,
    part: String,
    bone: bool,
    axes: Vec<(String, Vec<f32>)>,
}

fn nodes(d: &DocumentState) -> BTreeMap<String, Node> {
    d.transform_order()
        .iter()
        .map(|id| {
            let t = d.transform(id).unwrap();
            (
                id.clone(),
                Node {
                    runtime: t.runtime_id.clone(),
                    parent: t.parent().into(),
                    part: t.part().into(),
                    bone: t.rotation().is_some(),
                    axes: d
                        .binding_for_scene(id)
                        .map(|b| {
                            b.axes
                                .iter()
                                .map(|a| (a.parameter_id.clone(), a.keys.clone()))
                                .collect()
                        })
                        .unwrap_or_default(),
                },
            )
        })
        .collect()
}

#[derive(Debug, Serialize, Deserialize)]
struct Output {
    enabled: bool,
    visible: bool,
    draw: i32,
    render: i32,
    opacity: f32,
    multiply: [f32; 4],
    screen: [f32; 4],
    points: Vec<Vec2>,
}
#[derive(Debug, Serialize, Deserialize)]
struct Frame {
    inputs: BTreeMap<String, f32>,
    controls: BTreeMap<String, (bool, Vec<Vec2>)>,
    meshes: BTreeMap<String, Output>,
    plan: serde_json::Value,
}

fn snapshot(f: &DrawableFrame, inputs: &PreviewValues) -> Frame {
    Frame {
        inputs: inputs.clone().into_iter().collect(),
        controls: f
            .deformers
            .iter()
            .map(|t| (t.id.clone(), (t.enabled, t.points.clone())))
            .collect(),
        meshes: f
            .drawables
            .iter()
            .map(|m| {
                (
                    m.id.clone(),
                    Output {
                        enabled: m.enabled,
                        visible: m.visible,
                        draw: m.draw_order,
                        render: m.render_order,
                        opacity: m.opacity,
                        multiply: m.multiply_color,
                        screen: m.screen_color,
                        points: m.positions.clone(),
                    },
                )
            })
            .collect(),
        plan: serde_json::to_value(&f.render_plan).unwrap(),
    }
}

#[derive(Default, Debug)]
struct Maximum {
    error: f32,
    where_: String,
}
impl Maximum {
    fn observe(&mut self, error: f32, frame: usize, id: &str, index: usize) {
        assert!(error.is_finite(), "{frame} {id} point {index}");
        if error > self.error {
            self.error = error;
            self.where_ = format!("frame={frame} id={id} point={index}");
        }
    }
    fn points(&mut self, frame: usize, id: &str, a: &[Vec2], b: &[Vec2]) {
        assert_eq!(a.len(), b.len(), "{frame} {id}");
        for (i, (a, b)) in a.iter().zip(b).enumerate() {
            self.observe((a.x - b.x).hypot(a.y - b.y), frame, id, i);
        }
    }
}
#[derive(Default, Debug)]
struct Errors {
    pivot: Maximum,
    warp: Maximum,
    vertices: Maximum,
    appearance: Maximum,
}
impl Errors {
    fn compare(&mut self, i: usize, nodes: &BTreeMap<String, Node>, a: &Frame, b: &Frame) {
        assert_eq!(a.inputs, b.inputs);
        assert_eq!(a.plan, b.plan);
        assert_eq!(a.controls.len(), b.controls.len());
        for (id, (enabled, points)) in &a.controls {
            let (other, actual) = &b.controls[id];
            assert_eq!(enabled, other, "{i} {id}");
            if nodes[id].bone {
                self.pivot.points(i, id, &points[..1], &actual[..1]);
            } else {
                self.warp.points(i, id, points, actual);
            }
        }
        assert_eq!(a.meshes.len(), b.meshes.len());
        for (id, x) in &a.meshes {
            let y = &b.meshes[id];
            assert_eq!(
                (x.enabled, x.visible, x.draw, x.render),
                (y.enabled, y.visible, y.draw, y.render),
                "{i} {id}"
            );
            self.vertices.points(i, id, &x.points, &y.points);
            let channels = |o: &Output| [o.opacity].into_iter().chain(o.multiply).chain(o.screen);
            for (j, (u, v)) in channels(x).zip(channels(y)).enumerate() {
                self.appearance.observe((u - v).abs(), i, id, j);
            }
        }
    }
}

fn stimuli(d: &DocumentState, nodes: &BTreeMap<String, Node>) -> Vec<PreviewValues> {
    let mut seed = 314159265u32;
    let mut frames = vec![PreviewValues::new()];
    for i in 1..36 {
        frames.push(
            d.parameter_order()
                .iter()
                .map(|id| {
                    let p = d.parameter(id).unwrap();
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let a = match i {
                        1 => 0.,
                        2 => 1.,
                        3 => 0.5,
                        _ => (seed >> 8) as f32 / 16777216.,
                    };
                    (id.clone(), p.minimum + (p.maximum - p.minimum) * a)
                })
                .collect(),
        );
    }
    // Probe every key and interval midpoint along each authored axis at
    // default values of other parameters. A frame exercises all its users.
    let mut probes = BTreeSet::new();
    for (id, keys) in nodes.values().flat_map(|node| &node.axes) {
        for value in keys
            .iter()
            .copied()
            .chain(keys.windows(2).map(|pair| (pair[0] + pair[1]) * 0.5))
        {
            probes.insert((id, value.to_bits()));
        }
    }
    frames.extend(
        probes
            .into_iter()
            .map(|(id, bits)| PreviewValues::from([(id.clone(), f32::from_bits(bits))])),
    );
    frames
}

#[test]
#[ignore = "requires the unmodified local MOC3 corpus and ZIPZI_BONE_REFERENCE"]
fn fixed_corpus() {
    let base =
        std::env::var_os("ZIPZI_BONE_REFERENCE").expect("absolute path to local frame directory");
    let base = Path::new(&base);
    assert!(base.is_absolute());
    let record = std::env::var_os("ZIPZI_RECORD_BONE_REFERENCE").is_some();
    if record {
        fs::create_dir(base).unwrap();
    }
    let mut totals = [0usize; 9];
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for line in include_str!("bone_reference/sources.sha256").lines() {
        let (hash, name) = line.split_once("  ").unwrap();
        let file = root.join(name);
        let bytes = fs::read(&file).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            hash,
            Sha256::digest(&bytes)
                .iter()
                .map(|x| format!("{x:02x}"))
                .collect::<String>(),
            "{name}"
        );
        let d = zipzi_moc3::import_from_bare_moc3_file(&file, &Default::default())
            .unwrap()
            .document;
        let nodes = nodes(&d);
        let dir = base.join(hash);
        let map_path = dir.join("nodes.json");
        if record {
            fs::create_dir(&dir).unwrap();
            fs::write(&map_path, serde_json::to_vec_pretty(&nodes).unwrap()).unwrap();
        }
        let expected: BTreeMap<String, Node> =
            serde_json::from_slice(&fs::read(map_path).unwrap()).unwrap();
        assert_eq!(nodes, expected, "{name}");
        totals[0] += 1;
        let mut count = 0;
        for n in nodes.values().filter(|n| n.bone) {
            count += 1;
            totals[1] += 1;
            totals[2] += usize::from(!n.parent.is_empty() && !nodes[&n.parent].bone);
            let mut parent = nodes.get(&n.parent);
            while let Some(p) = parent {
                if !p.bone {
                    totals[3] += 1;
                    break;
                }
                parent = nodes.get(&p.parent);
            }
            totals[4] += usize::from(!n.axes.is_empty());
            totals[5] += usize::from(n.axes.len() > 1);
            totals[6] += usize::from(n.part.is_empty());
        }
        if count == 0 {
            continue;
        }
        let inputs = stimuli(&d, &nodes);
        let mut eval = FrameEvaluator::default();
        let mut f = DrawableFrame::default();
        let mut errors = Errors::default();
        let mut haru = [Vec2::default(); 3];
        for (i, vals) in inputs.iter().enumerate() {
            eval.evaluate_with_hidden_geometry(&d, vals, &mut f, true, Default::default(), None)
                .into_result()
                .unwrap();
            let actual = snapshot(&f, vals);
            if i < 36 {
                totals[7] += 1;
                totals[8] += f.drawables.iter().map(|x| x.positions.len()).sum::<usize>();
            }
            if name.ends_with("/Haru.moc3") && i >= 36 {
                let (param, val) = vals.iter().next().unwrap();
                if d.parameter(param).unwrap().runtime_id == "ParamBodyUpper" {
                    if let Some(j) = [0., 5., 10.].iter().position(|v| v == val) {
                        let id = nodes
                            .iter()
                            .find(|(_, n)| n.runtime == "B_CORE_09")
                            .unwrap()
                            .0;
                        haru[j] = actual.controls[id].1[0];
                    }
                }
            }
            let path = dir.join(format!("{i}.json"));
            if record {
                fs::write(&path, serde_json::to_vec(&actual).unwrap()).unwrap();
            } else {
                let reference = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
                errors.compare(i, &nodes, &reference, &actual);
            }
        }
        if name.ends_with("/Haru.moc3") {
            let [a, m, b] = haru;
            let error = ((a.x + b.x) / 2. - m.x).hypot((a.y + b.y) / 2. - m.y);
            assert!((error - 0.538501).abs() < 0.01, "{haru:?}: {error}");
        }
        eprintln!("{name} frames={} {errors:?}", inputs.len());
        assert!(
            errors.vertices.error <= 0.01
                && errors.warp.error <= 0.01
                && errors.pivot.error <= 0.01
                && errors.appearance.error <= 1e-6
        );
    }
    assert_eq!(totals, [13, 596, 120, 508, 546, 115, 7, 432, 4_138_236]);
}
