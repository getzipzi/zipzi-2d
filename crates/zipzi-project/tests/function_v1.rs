//! First persistence experiment for Function v1. Only the one-input, scalar-output
//! subset is modeled here. The production ProjectIo reader and writer stay on v48.
mod support;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use zipzi_animation::{sample_motion_curve, CompiledCurve};
use zipzi_core::document::{MotionKey, MotionSegment};

const BLINK: &[u8] = include_bytes!("../../../fixtures/function_v1/blink-v48.zipzi");
const PREVIEW_VERSION: u64 = 53;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Domain {
    Seconds { duration: f32, fps: f32 },
    Control { min: f32, max: f32, default: f32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Function {
    input: String,
    domain: Domain,
    body: Body,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Body {
    Curve {
        initial: MotionKey,
        segments: Vec<MotionSegment>,
    },
    // The map key is the local output ID. Each call forwards the root input.
    Composite {
        outputs: BTreeMap<String, Call>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    callee: String,
    input: String,
    output: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Instance {
    function: String,
    // Motion output ID -> public input ID on the character instance.
    applications: BTreeMap<String, String>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Graph {
    functions: BTreeMap<String, Function>,
    instances: BTreeMap<String, Instance>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    function_graph: Graph,
    character_instance: String,
    motion_instances: Vec<String>,
}

impl Graph {
    // Resolve a use, keeping the identity of its source even when two curves
    // have byte-for-byte equal keys. No lookup by name, time or value.
    fn source<'a>(
        &'a self,
        root: &str,
        output: &str,
    ) -> Result<(&'a str, &'a Function), &'static str> {
        let mut entry = self
            .functions
            .get_key_value(root)
            .ok_or("missing definition")?;
        let mut port = output;
        let mut visited = BTreeSet::new();
        loop {
            let (id, function) = entry;
            if !visited.insert(id) {
                return Err("cyclic call");
            }
            match &function.body {
                Body::Curve { .. } if port == "value" => return Ok((id, function)),
                Body::Curve { .. } => return Err("missing output"),
                Body::Composite { outputs } => {
                    let call = outputs.get(port).ok_or("missing output")?;
                    entry = self
                        .functions
                        .get_key_value(&call.callee)
                        .ok_or("missing definition")?;
                    if entry.1.input != call.input {
                        return Err("missing input");
                    }
                    if entry.1.domain != function.domain {
                        return Err("incompatible input");
                    }
                    port = &call.output;
                }
            }
        }
    }

    fn validate(&self) -> Result<(), &'static str> {
        // Unused definitions must also survive admission and round trips.
        for (id, function) in &self.functions {
            match &function.body {
                Body::Curve { initial, segments } => {
                    let Domain::Seconds { fps, .. } = function.domain else {
                        return Err("curve needs time");
                    };
                    if !fps.is_finite() || fps <= 0. {
                        return Err("invalid fps");
                    }
                    let mut keys = BTreeSet::from([&initial.id]);
                    let mut time = initial.time;
                    for segment in segments {
                        let end = segment.end();
                        if !keys.insert(&end.id) || end.time <= time {
                            return Err("invalid key");
                        }
                        time = end.time;
                    }
                }
                Body::Composite { outputs } => {
                    for output in outputs.keys() {
                        self.source(id, output)?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl Document {
    fn validate(&self) -> Result<(), &'static str> {
        let graph = &self.function_graph;
        graph.validate()?;
        let instance = |id: &str| graph.instances.get(id).ok_or("missing instance");
        let definition =
            |i: &Instance| graph.functions.get(&i.function).ok_or("missing definition");
        let character = definition(instance(&self.character_instance)?)?;
        if !matches!(character.domain, Domain::Control { .. }) {
            return Err("missing control");
        }
        let mut seen = BTreeSet::new();
        for id in &self.motion_instances {
            if !seen.insert(id)
                || !matches!(definition(instance(id)?)?.domain, Domain::Seconds { .. })
            {
                return Err("invalid motion");
            }
        }
        for item in graph.instances.values() {
            definition(item)?;
            for (output, input) in &item.applications {
                graph.source(&item.function, output)?;
                if *input != character.input {
                    return Err("missing control");
                }
            }
        }
        Ok(())
    }

    fn source(&self, instance: &str, output: &str) -> Result<(&str, &Function), &'static str> {
        let graph = &self.function_graph;
        let motion = graph.instances.get(instance).ok_or("missing instance")?;
        if !motion.applications.contains_key(output) {
            return Err("unassigned output");
        }
        graph.source(&motion.function, output)
    }

    fn sample(&self, instance: &str, output: &str, time: f32) -> Result<f32, &'static str> {
        let (_, source) = self.source(instance, output)?;
        let Domain::Seconds { fps, .. } = source.domain else {
            return Err("curve needs time");
        };
        let Body::Curve { initial, segments } = &source.body else {
            return Err("expected curve");
        };
        let curve = CompiledCurve::compile(initial.point(), segments, fps);
        Ok(sample_motion_curve(&curve, time, false))
    }

    fn set_initial(&mut self, instance: &str, output: &str, value: f32) {
        let id = self.source(instance, output).unwrap().0.to_owned();
        let source = self.function_graph.functions.get_mut(&id).unwrap();
        let Body::Curve { initial, .. } = &mut source.body else {
            unreachable!()
        };
        initial.value = value;
    }

    fn archive(&self) -> Vec<u8> {
        self.validate().unwrap();
        let wire = serde_json::json!({
            "format": "zipzi-project", "format_version": PREVIEW_VERSION, "document": self
        });
        // Keep the native ZIP envelope and checksum while exercising only the
        // proposed graph payload. Do not publish a second production codec.
        support::replace_project_json(BLINK, &wire)
    }

    fn roundtrip(&self) -> Self {
        let stored = support::project_json(&self.archive());
        assert_eq!(stored["format_version"], PREVIEW_VERSION);
        let loaded: Self = serde_json::from_value(stored["document"].clone()).unwrap();
        loaded.validate().unwrap();
        assert_eq!(*self, loaded);
        loaded
    }
}

fn example() -> Document {
    let baseline = support::load_native(BLINK).unwrap();
    let clip = baseline.motion(&baseline.motion_order()[0]).unwrap();
    let track = &clip.tracks[0];
    let eye = baseline.parameter(&baseline.parameter_order()[0]).unwrap();
    let seconds = Domain::Seconds {
        duration: clip.duration,
        fps: clip.fps,
    };
    let curve = Function {
        input: "t".into(),
        domain: seconds.clone(),
        body: Body::Curve {
            initial: track.initial.clone(),
            segments: track.segments.to_vec(),
        },
    };
    let character = Function {
        input: eye.id.clone(),
        domain: Domain::Control {
            min: eye.minimum,
            max: eye.maximum,
            default: eye.default_value,
        },
        body: Body::Composite {
            outputs: BTreeMap::new(),
        },
    };
    let mut functions = BTreeMap::from([
        ("character".into(), character),
        ("blink".into(), curve.clone()),
        ("unused".into(), curve),
    ]);
    let mut instances = BTreeMap::from([(
        "actor".into(),
        Instance {
            function: "character".into(),
            applications: BTreeMap::new(),
        },
    )]);
    let mut motion_instances = Vec::new();
    for name in ["idle", "happy", "empty"] {
        let mut outputs = BTreeMap::new();
        let mut applications = BTreeMap::new();
        if name != "empty" {
            outputs.insert(
                "eye".into(),
                Call {
                    callee: "blink".into(),
                    input: "t".into(),
                    output: "value".into(),
                },
            );
            applications.insert("eye".into(), eye.id.clone());
        }
        functions.insert(
            name.into(),
            Function {
                input: "time".into(),
                domain: seconds.clone(),
                body: Body::Composite { outputs },
            },
        );
        let id = format!("{name}-instance");
        instances.insert(
            id.clone(),
            Instance {
                function: name.into(),
                applications,
            },
        );
        motion_instances.push(id);
    }
    Document {
        function_graph: Graph {
            functions,
            instances,
        },
        character_instance: "actor".into(),
        motion_instances,
    }
}

fn eye_call<'a>(doc: &'a mut Document, id: &str) -> &'a mut Call {
    let Body::Composite { outputs } = &mut doc.function_graph.functions.get_mut(id).unwrap().body
    else {
        unreachable!()
    };
    outputs.get_mut("eye").unwrap()
}

#[test]
fn two_motion_instances_share_one_curve_until_one_call_is_detached() {
    let mut doc = example().roundtrip();
    let outputs = |d: &Document| {
        ["idle-instance", "happy-instance"].map(|id| d.sample(id, "eye", 0.5).unwrap())
    };
    assert_eq!(outputs(&doc), [0.5, 0.5]);
    assert_eq!(
        doc.sample("empty-instance", "eye", 0.5),
        Err("unassigned output")
    );
    doc.set_initial("idle-instance", "eye", 0.5);
    let mut doc = doc.roundtrip();
    assert_eq!(outputs(&doc), [0.75, 0.75]);
    assert_ne!(
        doc.function_graph.functions["unused"],
        doc.function_graph.functions["blink"]
    );

    let detached = doc.source("happy-instance", "eye").unwrap().1.clone();
    doc.function_graph.functions.insert("copy".into(), detached);
    eye_call(&mut doc, "happy").callee = "copy".into();
    let mut doc = doc.roundtrip();
    doc.set_initial("happy-instance", "eye", 0.);
    assert_eq!(outputs(&doc.roundtrip()), [0.75, 0.5]);
}

#[test]
fn rejects_invalid_calls_even_outside_the_motion_library() {
    let mut doc = example();
    doc.motion_instances.retain(|id| id != "idle-instance");
    let call = eye_call(&mut doc, "idle");
    call.callee = "missing".into();
    assert_eq!(doc.validate(), Err("missing definition"));
    let input = doc.function_graph.functions["character"].input.clone();
    let call = eye_call(&mut doc, "idle");
    call.callee = "character".into();
    call.input = input;
    assert_eq!(doc.validate(), Err("incompatible input"));
    let call = eye_call(&mut doc, "idle");
    call.callee = "idle".into();
    call.input = "time".into();
    call.output = "eye".into();
    assert_eq!(doc.validate(), Err("cyclic call"));
}

#[test]
fn legacy_decoder_stops_at_v48_even_for_an_otherwise_valid_legacy_payload() {
    let mut wire = support::project_json(BLINK);
    assert_eq!(wire["format_version"], 48);
    for version in 49..PREVIEW_VERSION {
        wire["format_version"] = version.into();
        let bytes = support::replace_project_json(BLINK, &wire);
        let err = support::load_native(&bytes).unwrap_err();
        assert_eq!(err.code, "UNSUPPORTED_VERSION", "v{version}");
    }
}

#[test]
fn production_reader_does_not_publish_experimental_graphs() {
    let err = support::load_native(&example().archive()).unwrap_err();
    assert_eq!(err.code, "UNSUPPORTED_VERSION");
}
