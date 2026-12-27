//! Run with --release -- --nocapture. Only the calling thread is measured.
//! Timed passes never run inside the allocation window.
#[allow(dead_code)]
#[path = "function_bindings/fixture.rs"]
mod fixture;
mod support;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    hint::black_box,
    sync::Arc,
    time::Instant,
};
use zipzi_animation::MotionPreview;
use zipzi_core::function::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Cost {
    calls: usize,
    bytes: usize,
    live: isize,
    peak: isize,
}
thread_local! {
    static COST: Cell<Option<Cost>> = const { Cell::new(None) };
}
struct Counter;
fn charge(bytes: usize, released: usize) {
    let _ = COST.try_with(|c| {
        if let Some(mut n) = c.get() {
            n.calls += usize::from(bytes > 0);
            n.live += bytes as isize - released as isize;
            n.peak = n.peak.max(n.live);
            n.bytes += bytes;
            c.set(Some(n));
        }
    });
}
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        charge(layout.size(), 0);
        System.alloc(layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        charge(layout.size(), 0);
        System.alloc_zeroed(layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, bytes: usize) -> *mut u8 {
        charge(bytes, layout.size());
        System.realloc(ptr, layout, bytes)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        charge(0, layout.size());
        System.dealloc(ptr, layout)
    }
}
#[global_allocator]
static ALLOCATOR: Counter = Counter;

fn count(f: impl FnOnce()) -> Cost {
    COST.with(|c| c.set(Some(Cost::default())));
    f();
    COST.with(|c| c.replace(None).unwrap())
}

fn report(label: &str, mut f: impl FnMut()) {
    f();
    let cost = count(&mut f);
    let mut times = [std::time::Duration::ZERO; 120];
    for t in &mut times {
        let start = Instant::now();
        f();
        *t = start.elapsed();
    }
    times.sort();
    println!(
        "{label} {cost:?} median {:?} p95 {:?}",
        times[60], times[113]
    );
}

#[test]
fn shared_constant() {
    for n in [1, 10, 100] {
        let mut graph = FunctionGraph::default();
        graph.functions.insert(
            "fixed".into(),
            FunctionDef::Constant(Constant {
                unit: Unit::Control,
                value: 0.8,
            }),
        );
        let mut root = Composite::default();
        for i in 0..n {
            let id = format!("out_{i}");
            root.calls.push(Call {
                id: id.clone(),
                function_id: "fixed".into(),
                ..Default::default()
            });
            root.outputs.push(Export {
                id: id.clone(),
                call_id: id,
                output_id: "value".into(),
            });
        }
        let ports: Vec<_> = root.outputs.iter().map(|e| e.id.clone()).collect();
        graph
            .functions
            .insert("root".into(), FunctionDef::Composite(root));
        let p = FunctionProgram::compile(Arc::new(graph)).unwrap();
        let all: Vec<_> = ports.iter().map(String::as_str).collect();
        for ids in [&all[..1], &all[..]] {
            report(&format!("sample {}/{n}", ids.len()), || {
                black_box(p.sample_outputs("root", &Arguments::new(), ids).unwrap());
            });
        }
    }
}

const JOY: &[u8] = include_bytes!("../../../fixtures/function/playback/joy-v53.zipzi");
const SMILE: &[u8] = include_bytes!("../../../fixtures/function/scalar/smile-v53.zipzi");

#[test]
fn joy() {
    compare_controls(JOY, false);
}

#[test]
fn smile() {
    compare_controls(SMILE, true);
}

fn compare_controls(seed: &[u8], smile: bool) {
    let doc = support::load_native(seed).unwrap();
    let direct = support::prepare(&doc, |b| {
        b.edit_function_batch(
            ["apply-NarrowEyes", "apply-HappyFace"]
                .into_iter()
                .chain(smile.then_some("apply-Cheek"))
                .map(|id| FunctionEdit::RemoveControl { id: id.into() })
                .collect(),
        )
    });
    let parameter = |name: &str| {
        doc.parameter_order()
            .iter()
            .find(|id| doc.parameter(id).unwrap().runtime_id == name)
            .unwrap()
    };
    let eye = parameter("EyeOpen");
    let make = |linked| {
        let mut p = MotionPreview::new(if linked { &doc } else { &direct });
        p.schedule_parameter_input(parameter("Joy"), 0.5, 1.)
            .unwrap();
        if !linked {
            p.schedule_parameter_input(parameter("Smile"), 0.5, 0.8)
                .unwrap();
            p.schedule_parameter_input(eye, 0.5, if smile { 0.8 } else { 0.6 })
                .unwrap();
            if smile {
                p.schedule_parameter_input(parameter("Cheek"), 0.5, 0.4)
                    .unwrap();
            }
        }
        p
    };
    let advance = |p: &mut MotionPreview| {
        p.advance(1. / 60.).unwrap();
    };
    let (mut a, mut b) = (make(true), make(false));
    let mut costs = vec![];
    for _ in 0..120 {
        costs.push([count(|| advance(&mut a)), count(|| advance(&mut b))]);
        assert_eq!(a.snapshot().parameters, b.snapshot().parameters);
        assert_eq!(a.physics_snapshot(), b.physics_snapshot());
    }
    println!("first {:?}, steady {:?}", costs[0], costs[1]);
    assert!(costs[1..].iter().all(|c| c[0] == c[1]), "{:?}", &costs[..4]);
    for linked in [true, false] {
        let mut p = make(linked);
        report(&format!("advance links={linked}"), || advance(&mut p));
        report(&format!("advance + draw links={linked}"), || {
            advance(&mut p);
            black_box(p.evaluate_drawables().unwrap());
        });
        report(&format!("cold seek links={linked}"), || {
            p.clear_seek_cache();
            p.seek(3.37).unwrap();
        });
        report(&format!("warm seek links={linked}"), || {
            p.seek(3.37).unwrap();
        });
        println!("cache {:?}", p.seek_cache_stats());
    }
    let program = doc.function_program().unwrap();
    report("detailed controls", || {
        black_box(program.apply_controls(&mut Arguments::new()).unwrap());
    });
    report("sources", || {
        black_box(doc.function_sources(eye).unwrap());
    });
}

#[test]
fn shared_controls() {
    measure_shared_controls(false);
}

#[test]
fn shared_lerp() {
    measure_shared_controls(true);
}

fn measure_shared_controls(lerp: bool) {
    for n in [1, 10, 100] {
        let mut graph = FunctionGraph::default();
        graph.functions.insert(
            "fixed".into(),
            if lerp {
                FunctionDef::ScalarOp(ScalarOp::Lerp {
                    unit: Unit::Control,
                })
            } else {
                FunctionDef::Constant(Constant {
                    unit: Unit::Control,
                    value: 0.8,
                })
            },
        );
        let mut definition = "fixed".to_owned();
        for layer in ["inner", "outer"] {
            let nested = Composite {
                calls: vec![Call {
                    id: "child".into(),
                    function_id: definition,
                    arguments: if lerp && layer == "inner" {
                        [
                            ("a", Unit::Control, 0.),
                            ("b", Unit::Control, 1.),
                            ("k", Unit::Weight, 0.8),
                        ]
                        .map(|(id, unit, value)| (id.into(), Argument::Constant { unit, value }))
                        .into()
                    } else {
                        Default::default()
                    },
                    ..Default::default()
                }],
                outputs: vec![Export {
                    id: "value".into(),
                    call_id: "child".into(),
                    output_id: "value".into(),
                }],
                ..Default::default()
            };
            graph
                .functions
                .insert(layer.into(), FunctionDef::Composite(nested));
            definition = layer.into();
        }
        let mut root = Composite::default();
        root.inputs.push(Input {
            id: "x".into(),
            name: "x".into(),
            domain: Domain::Control(ControlDomain {
                minimum: 0.,
                maximum: 1.,
                default_value: 0.,
                decimal_places: 2,
                repeat: false,
            }),
        });
        let mut actor = Instance {
            mix_modes: Default::default(),
            function_id: CHARACTER_INSTANCE.into(),
            drivers: [("x".into(), Driver::KeyedValue)].into(),
            applications: vec![],
        };
        for i in 0..n {
            let id = format!("out_{i}");
            root.calls.push(Call {
                id: id.clone(),
                function_id: definition.clone(),
                ..Default::default()
            });
            root.outputs.push(Export {
                id: id.clone(),
                call_id: id.clone(),
                output_id: "value".into(),
            });
            actor.applications.push(Application {
                id: id.clone(),
                output_id: id,
                target: Target::parameter(
                    "x".into(),
                    zipzi_core::document::ExpressionBlend::Overwrite,
                ),
                weight: None,
            });
        }
        let ports: Vec<_> = root.outputs.iter().map(|e| e.id.clone()).collect();
        graph
            .functions
            .insert(CHARACTER_INSTANCE.into(), FunctionDef::Composite(root));
        graph.instances.insert(CHARACTER_INSTANCE.into(), actor);
        let graph = Arc::new(graph);
        let start = Instant::now();
        let p = FunctionProgram::compile(graph).unwrap();
        let compile = start.elapsed();
        let mut workspace = ControlWorkspace::default();
        let mut frame = None;
        let mut args = Arguments::new();
        let start = Instant::now();
        workspace.advance(&p, &mut args, &mut frame).unwrap();
        let first = start.elapsed();
        let mut expected = Arguments::new();
        let detailed = p.apply_controls(&mut expected).unwrap();
        assert_eq!(detailed.contributions.len(), n);
        assert_eq!(args, expected);
        let retained = frame.as_ref().unwrap();
        println!(
            "controls {n} compile {compile:?}, first {first:?}, retained {} bytes",
            retained.estimated_bytes()
        );
        for outputs in [&ports[..1], &ports[..], &ports[n - 1..]] {
            assert_eq!(
                p.control_outputs(&args, outputs, retained).unwrap(),
                p.control_outputs(&args, outputs, &detailed).unwrap()
            );
        }
        let mut advance = || workspace.advance(&p, &mut args, &mut frame).unwrap();
        assert_eq!(count(&mut advance), Cost::default());
        report(&format!("controls {n}"), advance);
    }
}

#[test]
fn joy_replay_agrees_with_tracing_after_eviction_and_cancellation() {
    compare_replay(JOY);
}

#[test]
fn smile_replay_agrees_with_tracing_after_eviction_and_cancellation() {
    compare_replay(SMILE);
}

fn compare_replay(seed: &[u8]) {
    let doc = support::load_native(seed).unwrap();
    let joy = &doc.parameter_by_runtime_id("Joy").unwrap().id;
    let eye = &doc.parameter_by_runtime_id("EyeOpen").unwrap().id;
    let make = || {
        let mut p = MotionPreview::new(&doc);
        for (time, value) in [(0.5, 1.), (1.2, 0.), (2.4, 0.75)] {
            p.schedule_parameter_input(joy, time, value).unwrap();
        }
        p
    };
    let (mut warm, mut cold, mut traced) = (make(), make(), make());
    cold.set_seek_cache_budget(0);
    warm.seek(1.).unwrap();
    let budget = warm.seek_cache_stats().estimated_bytes * 2;
    warm.set_seek_cache_budget(budget);
    for t in [5.37, 1., 1.2, 0.75, 3., 3., 2.4, 3.37] {
        assert_eq!(warm.seek(t).unwrap(), cold.seek(t).unwrap());
        let trace = traced.seek_with_trace(t, eye, |_, _| true).unwrap();
        assert_eq!(warm.snapshot(), traced.snapshot());
        assert_eq!(warm.physics_snapshot(), traced.physics_snapshot());
        let writes: Vec<_> = trace
            .contributions
            .iter()
            .filter(|c| trace.sources[c.source].kind == SourceKind::Control)
            .collect();
        assert_eq!(writes.len(), 2);
        assert_eq!(writes[1].after, Some(warm.snapshot().parameters[eye]));
        let before = warm.seek_cache_stats();
        assert!(before.estimated_bytes <= budget);
        assert!(before.evictions > 0);
        assert!(warm.seek_with_progress(8., |i, _| i < 100).is_err());
        assert_eq!(before, warm.seek_cache_stats());
        assert_eq!(warm.snapshot(), cold.snapshot());
        assert_eq!(warm.physics_snapshot(), cold.physics_snapshot());
        for _ in 0..2 {
            assert_eq!(
                warm.evaluate_drawables().unwrap().parameters,
                traced.evaluate_drawables().unwrap().parameters
            );
        }
        assert_eq!(warm.physics_snapshot(), cold.physics_snapshot());
    }
}

#[test]
fn rotation_expression_and_ordered_pose_costs() {
    use zipzi_core::evaluation::EvaluatedRigPose;
    let turn = include_bytes!("../../../fixtures/function/properties/turn-v53.zipzi").as_slice();
    let happy = include_bytes!("../../../fixtures/function/properties/happy-v53.zipzi").as_slice();
    let look = include_bytes!("../../../fixtures/function/properties/look-at-v53.zipzi").as_slice();
    for (name, bytes, target) in [
        ("turn", turn, "59000000-0000-4000-8000-000000000002"),
        ("happy", happy, "57000000-0000-4000-8000-000000000001"),
        ("look", look, "61000000-0000-4000-8000-000000000004"),
    ] {
        let doc = support::load_native(bytes).unwrap();
        let mut p = MotionPreview::new(&doc);
        if name == "happy" {
            for n in [10, 20] {
                p.schedule_expression(&format!("60000000-0000-4000-8000-{n:012}"), 0.)
                    .unwrap();
            }
        }
        if name == "look" {
            let program = doc.function_program().unwrap();
            let args = Arguments::from([
                ("angle".into(), 15.),
                ("amount".into(), 0.5),
                ("offset".into(), 5.),
            ]);
            for ports in [&["eye"][..], &["eye", "lid"][..]] {
                report(&format!("LookAt {ports:?}"), || {
                    black_box(program.sample_outputs("LookAt", &args, ports).unwrap());
                });
            }
        }
        let mut pose = EvaluatedRigPose::default();
        report(&format!("{name} seek + pose"), || {
            p.seek(0.5).unwrap();
            black_box(p.evaluate_drawables_with_pose(&mut pose).unwrap());
        });
        let mut traced = EvaluatedRigPose::default();
        report(&format!("{name} trace + pose"), || {
            black_box(
                p.observe_with_trace(0.5, target, |_, _| true, Some(&mut traced), None)
                    .unwrap(),
            );
        });
        assert_eq!(pose.worlds, traced.worlds);
        println!("{name} cache {:?}", p.seek_cache_stats());
    }
}

fn grid_axis(prefix: u128, count: usize) -> GridAxis {
    GridAxis {
        id: uuid::Uuid::from_u128(prefix).to_string(),
        unassigned: false,
        samples: (0..count)
            .map(|i| zipzi_core::BindingSample {
                id: uuid::Uuid::from_u128(prefix + 1 + i as u128).to_string(),
                value: i as f32 / (count - 1) as f32,
            })
            .collect(),
    }
}

fn measure_edit<T>(name: &str, mut edit: impl FnMut() -> T) -> T {
    let cost = count(|| {
        black_box(edit());
    });
    let start = Instant::now();
    let result = edit();
    println!("{name} {cost:?} elapsed {:?}", start.elapsed());
    result
}

#[test]
fn grid_scalar_playback_reuses_the_workspace() {
    let doc = support::load_native(include_bytes!(
        "../../../fixtures/function/scalar/grid-v53.zipzi"
    ))
    .unwrap();
    let mut preview = MotionPreview::new(&doc);
    let mut advance = || {
        preview.advance(1. / 60.).unwrap();
    };
    advance();
    for n in 1..121 {
        assert_eq!(count(&mut advance), Cost::default(), "advance {n}");
    }
    report("Grid steady playback", advance);
}

#[test]
fn grid_scalar_capacity() {
    let doc = support::load_native(SMILE).unwrap();
    let axes = vec![grid_axis(1000, 255), grid_axis(2000, 256)];
    let cells = axes[1]
        .samples
        .iter()
        .flat_map(|y| {
            axes[0].samples.iter().map(move |x| ScalarCell {
                samples: vec![x.id.clone(), y.id.clone()],
                value: x.value,
            })
        })
        .collect();
    let insert = |n, value| FunctionEdit::InsertScalarSample {
        function: "capacity".into(),
        axis: uuid::Uuid::from_u128(1000).to_string(),
        sample: zipzi_core::BindingSample {
            id: uuid::Uuid::from_u128(n).to_string(),
            value,
        },
    };
    let doc = support::prepare(&doc, |b| {
        b.edit_function_batch(vec![FunctionEdit::AddScalarGrid {
            owner: CHARACTER_INSTANCE.into(),
            id: "large".into(),
            function: "capacity".into(),
            arguments: axes
                .iter()
                .map(|axis| FunctionArgument {
                    port: axis.id.clone(),
                    value: FunctionValue::Constant {
                        unit: Unit::Control,
                        value: 0.,
                    },
                })
                .collect(),
            grid: zipzi_core::function::input::ScalarGrid {
                unit: Unit::Weight,
                axes,
                cells,
            },
        }])
    });
    let next = measure_edit("Scalar 255x256 + 256", || {
        support::prepare(&doc, |b| b.edit_function_batch(vec![insert(3000, 0.001)]))
    });
    let Some(FunctionDef::Table(g)) = next.function_definition("capacity") else {
        panic!()
    };
    assert_eq!(g.scalar("value").unwrap().1.len(), 65536);
    // Interrupt first the interpolation pass and then the relocation pass.
    for at in [32, 300] {
        let control = zipzi_core::state::ConversionControl::with_progress(move |n| n < at);
        let mut cancelled = doc.builder();
        assert_eq!(
            cancelled
                .edit_function_batch_controlled(vec![insert(3000, 0.001)], &control)
                .unwrap_err()
                .code,
            "AUTHORING_CANCELLED"
        );
        assert_eq!(control.checkpoints(), at);
        assert!(cancelled.freeze().is_err());
    }
    let mut builder = doc.builder();
    assert_eq!(
        builder
            .edit_function_batch(vec![insert(3000, 0.001), insert(3001, 0.002)])
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    assert!(builder.freeze().is_err());
    let Some(FunctionDef::Table(original)) = doc.function_definition("capacity") else {
        panic!()
    };
    assert_eq!(original.scalar("value").unwrap().1.len(), 255 * 256);
}

#[test]
fn grid_mesh_reorder() {
    use fixture::*;
    let mut doc = example();
    let source = doc.plan().unwrap().applications(ACTOR).unwrap()[0]
        .source_id
        .to_owned();
    let mut axes = vec![grid_axis(1000, 48), grid_axis(2000, 48)];
    let actor = doc.composite(CHARACTER);
    let mut y = actor.inputs[0].clone();
    y.id = uuid::Uuid::from_u128(3000).to_string();
    y.name = "Y".into();
    actor.inputs.push(y.clone());
    actor.calls[0]
        .arguments
        .insert(axes[1].id.clone(), y.id.clone().into());
    doc.function_graph
        .instances
        .get_mut(ACTOR)
        .unwrap()
        .drivers
        .insert(
            y.id,
            Driver::Control {
                runtime_id: "Y".into(),
                classification: zipzi_core::ParameterKind::Normal,
            },
        );
    let grid = doc.grid(&source);
    axes[0].id = grid.axes[0].id.clone();
    for column in grid.outputs.values_mut() {
        use zipzi_core::function::Column;
        match column {
            Column::Scalar { values, .. } => *values = vec![values[0]; 48 * 48].into(),
            Column::OptionalOrder { values } => *values = vec![values[0]; 48 * 48].into(),
            Column::Positions { values, .. } => {
                *values = (0..48 * 48)
                    .map(|_| std::sync::Arc::new((*values[0]).clone()))
                    .collect::<Vec<_>>()
                    .into()
            }
            _ => unreachable!(),
        }
    }
    let ids: Vec<_> = axes.iter().rev().map(|a| a.id.clone()).collect();
    grid.axes = axes.into();
    let plan = doc.plan().unwrap();
    let lid = mesh_grid(&plan, &doc.meshes[0]);
    let result = measure_edit("Mesh 48x48 reorder", || {
        lid.reorder_axes(ids.clone(), Default::default(), &Default::default())
            .unwrap()
    });
    assert!(result.outputs.values().all(|col| col.cells() == 48 * 48));
}

#[test]
fn grid_face_opacity_publish_and_sample() {
    let doc = support::load_native(include_bytes!(
        "../../../fixtures/function/calls/face-v53.zipzi"
    ))
    .unwrap();
    let id = &doc.binding_order()[0];
    let table = &doc.mesh_shape(id).unwrap().definition;
    let address = GridLayout::new(&table.axes).address(8).unwrap();
    let changed = measure_edit("Face Opacity only, through publication", || {
        let mut b = doc.builder();
        b.edit_function(FunctionEdit::SetColumnScalar {
            application: format!("{id}/opacity"),
            samples: address.clone(),
            value: 0.5,
        })
        .unwrap();
        b.freeze().unwrap().state
    });
    let edited = &changed.mesh_shape(id).unwrap().definition;
    assert!(Arc::ptr_eq(&table.axes, &edited.axes));
    let Column::Positions { values: before, .. } = &table.outputs["positions"] else {
        panic!()
    };
    let Column::Positions { values: after, .. } = &edited.outputs["positions"] else {
        panic!()
    };
    assert!(Arc::ptr_eq(before, after));
    let preview: zipzi_core::PreviewValues = doc
        .parameter_order()
        .iter()
        .map(|p| (p.clone(), 15.))
        .collect();
    let mut frame = zipzi_core::DrawableFrame::default();
    let mut sample = || {
        zipzi_core::evaluate_frame(&changed, &preview, &mut frame)
            .into_result()
            .unwrap()
    };
    sample();
    report("Face 9 columns", sample);
    assert_eq!(frame.drawables[0].opacity, 0.875);
}
