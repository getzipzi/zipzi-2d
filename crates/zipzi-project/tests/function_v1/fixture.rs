//! Isolated codec for the shape/curve subset of the proposed native document.
//! Only the fixture builder reads v48. Reopening and editing use the graph alone.
use super::support;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zipzi_animation::{sample_motion_curve, CompiledCurve};
use zipzi_core::{function::*, state::DocumentState, Mesh, PreviewValues, Status};

pub const BLINK: &[u8] = include_bytes!("../../../../fixtures/function_v1/blink-v48.zipzi");
pub const PREVIEW_VERSION: u64 = 53;
pub const ACTOR: &str = "actor";
pub const CHARACTER: &str = "character";
pub const IDLE: &str = "idle-instance";
pub const HAPPY: &str = "happy-instance";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub function_graph: FunctionGraph,
    pub character_instance: String,
    pub motion_instances: Vec<String>,
    pub meshes: Vec<Mesh>,
}

impl Document {
    pub fn plan(&self) -> Result<FunctionPlan<'_>, Status> {
        FunctionPlan::compile(
            &self.function_graph,
            &self.character_instance,
            &self.motion_instances,
            &self.meshes,
        )
    }

    pub fn composite(&mut self, id: &str) -> &mut Composite {
        let FunctionDef::Composite(c) = self.function_graph.functions.get_mut(id).unwrap() else {
            panic!("expected composite {id}")
        };
        c
    }

    pub fn grid(&mut self, id: &str) -> &mut MeshGrid {
        let FunctionDef::MeshGrid(grid) = self.function_graph.functions.get_mut(id).unwrap() else {
            panic!("expected grid {id}")
        };
        grid
    }

    pub fn archive(&self) -> Vec<u8> {
        self.plan().unwrap();
        let wire = serde_json::json!({
            "format": "zipzi-project", "format_version": PREVIEW_VERSION, "document": self
        });
        support::replace_project_json(BLINK, &wire)
    }

    pub fn roundtrip(&self) -> Self {
        let stored = support::project_json(&self.archive());
        assert_eq!(stored["format_version"], PREVIEW_VERSION);
        let loaded: Self = serde_json::from_value(stored["document"].clone()).unwrap();
        loaded.plan().unwrap();
        assert_eq!(*self, loaded);
        loaded
    }
}

/// Sample only raw motion outputs. No blending or clock state belongs to a definition.
pub fn pose(plan: &FunctionPlan, instance: &str, time: f32) -> PreviewValues {
    let mut inputs = PreviewValues::new();
    for bound in plan.applications(instance).unwrap() {
        let Target::Control { input_id, .. } = &bound.application.target else {
            unreachable!()
        };
        let BoundOutput::Curve {
            curve,
            fps,
            restricted_beziers,
        } = bound.output
        else {
            unreachable!()
        };
        let compiled = CompiledCurve::compile(curve.initial.point(), &curve.segments, fps);
        let value = sample_motion_curve(&compiled, time, restricted_beziers);
        assert!(inputs.insert(input_id.clone(), value).is_none());
    }
    inputs
}

pub fn mesh_grid<'a>(plan: &'a FunctionPlan<'_>, mesh: &Mesh) -> &'a PreparedMeshGrid<'a> {
    plan.applications(ACTOR)
        .unwrap()
        .iter()
        .find_map(|bound| match (&bound.application.target, &bound.output) {
            (Target::Mesh { mesh_id }, BoundOutput::Mesh(grid)) if *mesh_id == mesh.id => {
                Some(grid)
            }
            _ => None,
        })
        .unwrap()
}

pub fn example() -> Document {
    from_blink(&support::load_native(BLINK).unwrap())
}

pub fn from_blink(baseline: &DocumentState) -> Document {
    let mut graph = FunctionGraph::default();
    let (eye, driver) = baseline
        .character_input(&baseline.parameter_order()[0])
        .unwrap();
    let mut character = Composite {
        inputs: vec![eye.clone()],
        ..Default::default()
    };
    let mut actor = Instance {
        function_id: CHARACTER.into(),
        drivers: BTreeMap::from([(eye.id.clone(), driver.clone())]),
        applications: Vec::new(),
    };
    let mut meshes = Vec::new();
    for id in baseline.mesh_order() {
        let mesh = baseline.mesh(id).unwrap();
        let binding = baseline.binding_for_mesh(id).unwrap();
        let mut keyforms = binding.keyforms.clone();
        for form in &mut keyforms {
            form.keys.clear();
        }
        let grid = MeshGrid {
            output_id: "shape".into(),
            axes: binding
                .axes
                .iter()
                .map(|a| GridAxis {
                    unassigned: false,
                    id: a.id.clone(),
                    samples: a.samples.clone(),
                })
                .collect(),
            vertex_ids: mesh.vertex_ids.clone(),
            keyforms,
        };
        let source = format!("grid-{}", binding.id);
        graph
            .functions
            .insert(source.clone(), FunctionDef::MeshGrid(grid));
        character.calls.push(Call {
            id: binding.id.clone(),
            function_id: source,
            arguments: binding
                .axes
                .iter()
                .map(|a| (a.id.clone(), a.parameter_id.clone()))
                .collect(),
        });
        character.outputs.push(Export {
            id: id.clone(),
            call_id: binding.id.clone(),
            output_id: "shape".into(),
        });
        actor.applications.push(Application {
            id: binding.id.clone(),
            output_id: id.clone(),
            target: Target::Mesh {
                mesh_id: id.clone(),
            },
        });
        meshes.push(mesh.clone());
    }
    graph
        .functions
        .insert(CHARACTER.into(), FunctionDef::Composite(character));
    graph.instances.insert(ACTOR.into(), actor);

    let clip = baseline.motion(&baseline.motion_order()[0]).unwrap();
    let track = &clip.tracks[0];
    let curve = FunctionDef::Curve(Curve {
        input_id: "t".into(),
        output_id: "value".into(),
        initial: track.initial.clone(),
        segments: track.segments.to_vec(),
    });
    graph.functions.insert("blink".into(), curve.clone());
    graph.functions.insert("unused".into(), curve);
    let mut motion_instances = Vec::new();
    for name in ["idle", "happy", "empty"] {
        let mut motion = Composite {
            inputs: vec![Input {
                id: "time".into(),
                name: "Time".into(),
                domain: Domain::Seconds {
                    duration: clip.duration,
                    fps: clip.fps,
                    restricted_beziers: clip.restricted_beziers,
                },
            }],
            ..Default::default()
        };
        let mut applications = Vec::new();
        if name != "empty" {
            motion.calls.push(Call {
                id: "call".into(),
                function_id: "blink".into(),
                arguments: BTreeMap::from([("t".into(), "time".into())]),
            });
            motion.outputs.push(Export {
                id: "eye".into(),
                call_id: "call".into(),
                output_id: "value".into(),
            });
            applications.push(Application {
                id: track.id.clone(),
                output_id: "eye".into(),
                target: Target::Control {
                    instance_id: ACTOR.into(),
                    input_id: eye.id.clone(),
                },
            });
        }
        graph
            .functions
            .insert(name.into(), FunctionDef::Composite(motion));
        let id = format!("{name}-instance");
        graph.instances.insert(
            id.clone(),
            Instance {
                function_id: name.into(),
                drivers: BTreeMap::from([(
                    "time".into(),
                    Driver::Clock {
                        looping: clip.looping,
                    },
                )]),
                applications,
            },
        );
        motion_instances.push(id);
    }
    Document {
        function_graph: graph,
        character_instance: ACTOR.into(),
        motion_instances,
        meshes,
    }
}
