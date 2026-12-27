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
            grid: zipzi_core::function::input::ScalarGrid {
                unit: Unit::Weight,
                axes,
                cells,
            },
            arguments,
        },
        binding.connect(FunctionValue::Output {
            call: "eye-table".into(),
            output: SampleTable::VALUE.into(),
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
        output: "value".into(),
        function: "eye-weight".into(),
        samples: [(grid_id(11), grid_id(14)), (grid_id(21), grid_id(24))].into(),
        value: 0.75,
    });
    c.edit_function_batch(edits)
}

pub const HEAD: &str = "59000000-0000-4000-8000-000000000002";
pub const AMOUNT: &str = "59000000-0000-4000-8000-000000000003";

/// One occurrence feeds both character controls and the incoming bone pose.
pub fn turn(c: &mut Commands) -> Result<(), Status> {
    use zipzi_core::skeleton::{Bone, BoneLocal, Inherit};
    use FunctionEdit::*;
    let part = "59000000-0000-4000-8000-000000000001";
    c.create_part(zipzi_core::Part {
        id: part.into(),
        name: "Head rig".into(),
        runtime_id: "HeadRig".into(),
        ..Default::default()
    })?;
    c.create_bone(
        Some(part.into()),
        Bone {
            id: HEAD.into(),
            name: "Head".into(),
            length: 12.,
            parent_id: None,
            surface_anchor: None,
            motion_space: None,
            inherit: Inherit::Normal,
            setup: BoneLocal {
                rotation: 10.,
                ..Default::default()
            },
            ..Default::default()
        },
    )?;
    c.create_parameter(Parameter {
        id: AMOUNT.into(),
        name: "Amount".into(),
        runtime_id: "Amount".into(),
        maximum: 1.,
        ..Default::default()
    })?;
    let owner = "HeadTurn";
    let mut edits = vec![CreateComposite {
        id: owner.into(),
        name: "Head turn".into(),
        inputs: vec![Input {
            id: "x".into(),
            name: "Amount".into(),
            domain: Domain::Value {
                unit: Unit::Control,
            },
        }],
    }];
    let out = |call: &str, output: &str| FunctionValue::Output {
        call: call.into(),
        output: output.into(),
    };
    for (id, operation, arguments) in [
        (
            "pass",
            ScalarOp::Identity {
                unit: Unit::Control,
            },
            vec![arg("x", input("x"))],
        ),
        (
            "factor",
            ScalarOp::Remap {
                input: Unit::Control,
                unit: Unit::Weight,
            },
            vec![
                arg("x", out("pass", "value")),
                arg("from", literal(Unit::Control, 0.)),
                arg("to", literal(Unit::Control, 1.)),
                arg("start", literal(Unit::Weight, 0.)),
                arg("end", literal(Unit::Weight, 1.)),
            ],
        ),
        (
            "angle",
            ScalarOp::Lerp {
                unit: Unit::Degrees,
            },
            vec![
                arg("a", literal(Unit::Degrees, 0.)),
                arg("b", literal(Unit::Degrees, 20.)),
                arg("k", out("factor", "value")),
            ],
        ),
    ] {
        edits.push(AddScalarOp {
            owner: owner.into(),
            id: id.into(),
            function: format!("turn-{id}"),
            operation,
            arguments,
        });
    }
    for (id, call) in [("amount", "pass"), ("turn", "angle"), ("weight", "factor")] {
        edits.push(ExportOutput {
            owner: owner.into(),
            id: id.into(),
            call: call.into(),
            output: "value".into(),
        });
    }
    edits.extend([
        AddCall {
            owner: CHARACTER_INSTANCE.into(),
            function: owner.into(),
            id: "head".into(),
            arguments: vec![arg("x", literal(Unit::Control, 0.5))],
        },
        ApplyControl {
            id: "amount-link".into(),
            call: "head".into(),
            output: "amount".into(),
            parameter: AMOUNT.into(),
            blend: ExpressionBlend::Overwrite,
            weight: literal(Unit::Weight, 1.),
        },
        ApplyBone {
            channel: zipzi_core::skeleton::BoneChannel::Rotation,
            id: "turn-link".into(),
            call: "head".into(),
            output: "turn".into(),
            bone: HEAD.into(),
            weight: literal(Unit::Weight, 0.5),
        },
    ]);
    c.edit_function_batch(edits)
}

pub fn happy_id(n: u32) -> String {
    format!("60000000-0000-4000-8000-{n:012}")
}

/// Keep the shared definition. Only the expression queue now applies its two results.
pub fn happy(c: &mut Commands) -> Result<(), Status> {
    use zipzi_core::document::{
        ExpressionAsset, ExpressionEntry, ExpressionTarget, MotionCurve, MotionKey, MotionSegment,
    };
    use FunctionEdit::*;
    c.edit_function_batch(vec![
        RemoveControl {
            id: "apply-NarrowEyes".into(),
        },
        RemoveControl {
            id: "apply-Cheek".into(),
        },
        RemoveCall {
            owner: CHARACTER_INSTANCE.into(),
            call: USE.into(),
        },
    ])?;
    let doc = c.read_document()?;
    let param = |name: &str| doc.parameter_by_runtime_id(name).unwrap().id.clone();
    for (n, name) in [(10, "Happy smile"), (20, "Happy reprise")] {
        let mut entries = vec![];
        for (i, parameter_id, blend, value) in [
            (1, param("EyeOpen"), ExpressionBlend::Multiply, 1.),
            (2, CHEEK.into(), ExpressionBlend::Overwrite, 0.),
        ] {
            entries.push(ExpressionEntry {
                id: happy_id(n + i),
                target: ExpressionTarget::Resolved { parameter_id },
                value,
                blend: Some(blend),
                extensions: Default::default(),
            });
        }
        c.create_expression(ExpressionAsset {
            id: happy_id(n),
            name: name.into(),
            file_type: Some("Live2D Expression".into()),
            fade_in: Some(0.),
            fade_out: Some(0.5),
            entries,
            source_scene: None,
            extensions: Default::default(),
            opaque_source_ids: None,
            opaque_source_content_hash: None,
        })?;
        let strength = ExpressionInput::Curve {
            unit: Unit::Weight,
            fps: 30.,
            initial: 0.,
            segments: vec![MotionSegment::new(
                MotionKey {
                    id: happy_id(n + 3),
                    time: 1.,
                    value: 1.,
                },
                MotionCurve::Linear {},
            )],
        };
        c.edit_function(BindExpression {
            expression: happy_id(n),
            call: ExpressionCall {
                id: "face".into(),
                function: RESPONSE.into(),
                arguments: [
                    (
                        "smile".into(),
                        ExpressionInput::Parameter {
                            parameter: param("Smile"),
                        },
                    ),
                    ("strength".into(), strength),
                ]
                .into(),
                outputs: [
                    (happy_id(n + 1), "eyeRatio".into()),
                    (happy_id(n + 2), "cheek".into()),
                ]
                .into(),
            },
        })?;
    }
    Ok(())
}
