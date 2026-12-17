//! Build the Joy acceptance project exclusively through SDK commands.
use zipzi_core::{document::ExpressionBlend, function::*, Parameter, Status};
use zipzi_sdk::Commands;

pub const CHEEK: &str = "57000000-0000-4000-8000-000000000001";
pub const RESPONSE: &str = "SmileResponse";
pub const USE: &str = "use-SmileResponse";

fn arg(port: &str, value: FunctionValue) -> FunctionArgument {
    FunctionArgument {
        port: port.into(),
        value,
    }
}
fn input(name: &str) -> FunctionValue {
    FunctionValue::Input { input: name.into() }
}
fn literal(unit: Unit, value: f32) -> FunctionValue {
    FunctionValue::Constant { unit, value }
}

pub fn create(c: &mut Commands) -> Result<(), Status> {
    use FunctionEdit::*;
    let doc = c.read_document()?;
    let parameter = |id: &str| doc.parameter_by_runtime_id(id).expect("Joy fixture");
    let smile = parameter("Smile");
    c.create_parameter(Parameter {
        id: CHEEK.into(),
        name: "Cheek".into(),
        runtime_id: "Cheek".into(),
        maximum: 1.,
        ..Default::default()
    })?;
    let mut edits = vec![
        CreateComposite {
            id: RESPONSE.into(),
            name: "笑容".into(),
            inputs: vec![
                Input {
                    id: "smile".into(),
                    name: "微笑".into(),
                    domain: Domain::Control(ControlDomain::from(smile)),
                },
                Input {
                    id: "strength".into(),
                    name: "力度".into(),
                    domain: Domain::Weight,
                },
            ],
        },
        AddCall {
            owner: RESPONSE.into(),
            id: "narrow".into(),
            function: "NarrowEyes".into(),
            arguments: vec![arg("x", input("smile"))],
            outputs: Some(vec![]),
        },
    ];
    for (id, label, unit, start, end) in [
        (
            "eyeRatio",
            "眼睛比例",
            Unit::Ratio,
            1.,
            FunctionValue::Output {
                call: "narrow".into(),
                output: "gain".into(),
            },
        ),
        ("cheek", "脸颊", Unit::Control, 0., input("smile")),
    ] {
        edits.push(AddScalarOp {
            owner: RESPONSE.into(),
            id: id.into(),
            function: format!("lerp-{id}"),
            operation: ScalarOp::Lerp { unit },
            arguments: vec![
                arg("a", literal(unit, start)),
                arg("b", end),
                arg("k", input("strength")),
            ],
        });
        edits.push(ExportOutput {
            owner: RESPONSE.into(),
            id: id.into(),
            call: id.into(),
            output: "value".into(),
        });
        edits.push(RenameOutput {
            owner: RESPONSE.into(),
            id: id.into(),
            name: Some(label.into()),
        });
    }
    edits.push(AddCall {
        owner: CHARACTER_INSTANCE.into(),
        id: USE.into(),
        function: RESPONSE.into(),
        arguments: vec![
            arg("smile", input(&smile.id)),
            arg("strength", literal(Unit::Weight, 0.5)),
        ],
        outputs: Some(vec![]),
    });
    for (id, port, target, blend) in [
        (
            "apply-NarrowEyes",
            "eyeRatio",
            parameter("EyeOpen").id.as_str(),
            ExpressionBlend::Multiply,
        ),
        ("apply-Cheek", "cheek", CHEEK, ExpressionBlend::Overwrite),
    ] {
        edits.push(ApplyControl {
            id: id.into(),
            call: USE.into(),
            output: port.into(),
            parameter: target.into(),
            blend,
            weight: literal(Unit::Weight, 1.),
        });
    }
    edits.push(RemoveCall {
        owner: CHARACTER_INSTANCE.into(),
        call: "use-NarrowEyes".into(),
    });
    c.edit_function_batch(edits)
}

pub fn dynamic(c: &mut Commands) -> Result<(), Status> {
    let doc = c.read_document()?;
    let joy = &doc.parameter_by_runtime_id("Joy").unwrap().id;
    c.edit_function_batch(
        [0., 1.]
            .into_iter()
            .map(|x| FunctionEdit::ArgumentKey {
                owner: CHARACTER_INSTANCE.into(),
                call: USE.into(),
                port: "strength".into(),
                axis: joy.clone(),
                curve: "JoyStrength".into(),
                create: x == 0.,
                coordinate: x,
                value: x,
            })
            .collect(),
    )
}

pub fn grid_id(index: u32) -> String {
    format!("58000000-0000-4000-8000-{index:012}")
}

/// Add a two-axis weight to the existing eye application in the smile fixture.
pub fn grid(c: &mut Commands) -> Result<(), Status> {
    use zipzi_core::BindingSample;
    let mut axes = Vec::new();
    let mut arguments = Vec::new();
    for (n, name) in [(10, "AngleX"), (20, "AngleY")] {
        c.create_parameter(Parameter {
            id: grid_id(n),
            name: name.into(),
            runtime_id: name.into(),
            minimum: -30.,
            maximum: 30.,
            ..Default::default()
        })?;
        axes.push(GridAxis {
            id: grid_id(n + 1),
            unassigned: false,
            samples: vec![
                BindingSample {
                    id: grid_id(n + 2),
                    value: -30.,
                },
                BindingSample {
                    id: grid_id(n + 3),
                    value: 30.,
                },
            ],
        });
        arguments.push(arg(&grid_id(n + 1), input(&grid_id(n))));
    }
    let cells = [0., 0.2, 0.6, 0.8]
        .into_iter()
        .enumerate()
        .map(|(i, value)| ScalarCell {
            samples: vec![
                axes[0].samples[i % 2].id.clone(),
                axes[1].samples[i / 2].id.clone(),
            ],
            value,
        })
        .collect();
    let binding = c
        .read_document()?
        .function_program()
        .unwrap()
        .weight_binding("apply-NarrowEyes")?;
    c.edit_function_batch(vec![
        FunctionEdit::AddScalarGrid {
            owner: CHARACTER_INSTANCE.into(),
            id: "eye-table".into(),
            function: "eye-weight".into(),
            grid: ScalarGrid {
                unit: Unit::Weight,
                axes,
                cells,
            },
            arguments,
        },
        binding.connect(FunctionValue::Output {
            call: "eye-table".into(),
            output: ScalarGrid::OUTPUT.into(),
        }),
    ])
}

pub fn center(c: &mut Commands) -> Result<(), Status> {
    let mut edits = vec![];
    for n in [20, 10] {
        edits.push(FunctionEdit::InsertScalarSample {
            function: "eye-weight".into(),
            axis: grid_id(n + 1),
            sample: zipzi_core::BindingSample {
                id: grid_id(n + 4),
                value: 0.,
            },
        });
    }
    edits.push(FunctionEdit::SetScalarCell {
        function: "eye-weight".into(),
        samples: [(grid_id(11), grid_id(14)), (grid_id(21), grid_id(24))].into(),
        value: 0.75,
    });
    c.edit_function_batch(edits)
}
