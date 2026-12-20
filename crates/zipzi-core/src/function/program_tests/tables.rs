use super::*;

fn id(n: u128) -> String {
    uuid::Uuid::from_u128(n).to_string()
}

fn two_outputs(sampling: Sampling) -> FunctionGraph {
    let mut graph = FunctionGraph::default();
    let axis = GridAxis {
        id: id(1),
        unassigned: false,
        samples: vec![
            crate::BindingSample {
                id: id(2),
                value: 0.,
            },
            crate::BindingSample {
                id: id(3),
                value: 1.,
            },
        ],
    };
    let table = SampleTable {
        axes: Arc::new(vec![axis]),
        sampling,
        outputs: BTreeMap::from([
            (
                "left".into(),
                Column::Scalar {
                    unit: Unit::Ratio,
                    values: Arc::new(vec![1., 0.]),
                },
            ),
            (
                "right".into(),
                Column::Scalar {
                    unit: Unit::Degrees,
                    values: Arc::new(vec![0., 90.]),
                },
            ),
            (
                "unused".into(),
                Column::OptionalOrder {
                    values: Arc::new(vec![None, Some(1.)]),
                },
            ),
        ]),
    };
    let domain = Domain::Control(ControlDomain {
        minimum: -2.,
        maximum: 2.,
        default_value: 0.,
        decimal_places: 2,
        repeat: false,
    });
    let mut table_call = call("both", "data", "x".into());
    table_call.arguments = BTreeMap::from([(id(1), "x".into())]);
    graph
        .functions
        .insert("data".into(), FunctionDef::Table(table));
    graph.functions.insert(
        "nested".into(),
        composite(
            domain,
            vec![table_call],
            &[("a", "both", "left"), ("b", "both", "right")],
        ),
    );
    graph.functions.insert(
        "outer".into(),
        composite(
            domain,
            vec![
                call("one", "nested", "x".into()),
                call(
                    "two",
                    "nested",
                    Argument::Constant {
                        unit: Unit::Control,
                        value: 0.25,
                    },
                ),
            ],
            &[
                ("alpha", "one", "a"),
                ("angle", "one", "b"),
                ("second", "two", "a"),
            ],
        ),
    );
    graph
}

#[test]
fn shared_ports_require_the_same_occurrence_through_all_forwarding_layers() {
    let p = compile(two_outputs(Sampling::Exact));
    assert_eq!(
        p.shared_output_ports("outer", "alpha", "angle").unwrap(),
        Some(("left", "right"))
    );
    // Both paths end at nested/both/left, but their outer calls differ.
    assert_eq!(
        p.shared_output_ports("outer", "alpha", "second").unwrap(),
        None
    );
    // The outer calls agree and the final pair of calls diverges.
    let p = compile(graph());
    assert_eq!(
        p.shared_output_ports("Performance", "lid", "open").unwrap(),
        None
    );
}

#[test]
fn table_ports_preserve_types_order_and_per_call_weights() {
    let p = compile(two_outputs(Sampling::Exact));
    assert_eq!(
        p.scalar_outputs("outer"),
        [
            ("alpha", Unit::Ratio),
            ("angle", Unit::Degrees),
            ("second", Unit::Ratio)
        ]
    );
    let ports = ["angle", "alpha", "second", "alpha"];
    let plan = ScalarPlan::compile(&p, "outer", &ports, &[]).unwrap();
    for value in [0., 0.001, 0.5, 1., 1.2] {
        let args = x(value);
        let outputs = p.sample("outer", &args).unwrap();
        let expected = [
            (value <= 1.).then_some(90. * value),
            (value <= 1.).then_some(1. - value),
            Some(0.75),
            (value <= 1.).then_some(1. - value),
        ];
        assert_eq!(ports.map(|port| outputs[port].scalar()), expected);
        assert_eq!(plan.sample(&p, "outer", &args).unwrap(), expected);
    }
    assert_eq!(p.output_readers().consumers("data", Some("left")).len(), 2);
    assert_eq!(p.output_readers().consumers("data", Some("right")).len(), 1);
    assert!(p
        .output_readers()
        .consumers("data", Some("unused"))
        .is_empty());
    let snapped = compile(two_outputs(Sampling::Ordinary));
    assert_eq!(
        snapped.sample("outer", &x(0.001)).unwrap()["alpha"].scalar(),
        Some(1.)
    );
}

fn selected_graph(shared: bool) -> FunctionGraph {
    let mut g = two_outputs(Sampling::Ordinary);
    if !shared {
        let Some(FunctionDef::Composite(root)) = g.functions.get_mut("outer") else {
            unreachable!()
        };
        root.calls.pop();
        root.outputs.pop();
    }
    g.instances.insert(
        "actor".into(),
        Instance {
            mix_modes: Default::default(),
            function_id: "outer".into(),
            drivers: Default::default(),
            applications: ["nose", "cheek"]
                .into_iter()
                .map(|id| Application {
                    id: id.into(),
                    output_id: "alpha".into(),
                    weight: None,
                    target: Target::Property {
                        key: PropertyKey::MeshAppearance {
                            mesh: id.into(),
                            channel: crate::document::MeshAppearanceChannel::Opacity,
                        },
                        contribution: Contribution::Offset,
                    },
                })
                .collect(),
        },
    );
    g
}

#[test]
fn isolate_only_the_selected_nested_reader() {
    let mut g = selected_graph(false);
    let before = compile(g.clone());
    let split = isolate_column(&mut g, "actor", "nose").unwrap();
    let apps = &g.instances["actor"].applications;
    assert_eq!(
        apps.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ["nose", "cheek"]
    );
    let export = apps[0].output_id.clone();
    assert_ne!(export, "alpha");
    assert_eq!(apps[1].output_id, "alpha");
    let after = compile(g.clone());
    for v in [-1., 0., 0.001, 0.1, 0.5, 1., 2.] {
        let old = before.sample("outer", &x(v)).unwrap();
        let new = after.sample("outer", &x(v)).unwrap();
        assert_eq!(old["alpha"].value, new[&export].value);
        assert_eq!(old["alpha"].arguments, new[&export].arguments);
        assert_eq!(new[&export].definition, split.definition);
        assert_eq!(new[&export].path, ["one", &split.call]);
        assert_eq!(old["alpha"], new["alpha"]);
        assert_eq!(old["angle"], new["angle"]);
    }
    assert!(after
        .output_readers()
        .private_to(&split.definition, &split.port, "actor", "nose"));
    let Some(FunctionDef::Table(t)) = g.functions.get_mut(&split.definition) else {
        unreachable!()
    };
    assert_eq!(t.outputs.len(), 1);
    let Some(Column::Scalar { values, .. }) = t.outputs.get_mut(&split.port) else {
        unreachable!()
    };
    Arc::make_mut(values)[0] = 0.3;
    let edited = compile(g);
    let result = edited.sample("outer", &x(0.)).unwrap();
    assert_eq!(result[&export].scalar(), Some(0.3));
    assert_eq!(result["alpha"].scalar(), Some(1.));
    assert!(after.same_output(&edited, "outer", "alpha", None));
    assert!(!after.same_output(&edited, "outer", &export, None));
}

#[test]
fn isolate_forks_shared_parents_and_preserves_the_other_call_and_its_arguments() {
    let mut g = selected_graph(true);
    let before = compile(g.clone());
    let nested = g.functions["nested"].clone();
    let split = isolate_column(&mut g, "actor", "nose").unwrap();
    assert_eq!(g.functions["nested"], nested);
    let export = &g.instances["actor"].applications[0].output_id;
    let after = compile(g.clone());
    for v in [0., 0.25, 0.75, 1., 2.] {
        let old = before.sample("outer", &x(v)).unwrap();
        let new = after.sample("outer", &x(v)).unwrap();
        assert_eq!(new[export].value, old["alpha"].value);
        assert_eq!(new[export].definition, split.definition);
        for port in ["alpha", "second", "angle"] {
            assert_eq!(old[port], new[port]);
        }
    }
    assert!(after
        .output_readers()
        .private_to(&split.definition, &split.port, "actor", "nose"));
}

#[test]
fn isolate_moves_an_exclusive_column() {
    let mut g = selected_graph(false);
    g.instances.get_mut("actor").unwrap().applications.pop();
    let before = compile(g.clone());
    let split = isolate_column(&mut g, "actor", "nose").unwrap();
    let FunctionDef::Table(original) = &g.functions["data"] else {
        unreachable!()
    };
    assert!(!original.outputs.contains_key(&split.port));
    let after = compile(g);
    assert!(before.same_output(&after, "outer", "angle", None));
    assert_eq!(
        after.sample("outer", &x(0.5)).unwrap()["alpha"].scalar(),
        Some(0.5)
    );
}
