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
