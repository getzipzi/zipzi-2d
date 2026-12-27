//! One shared pure function, run between a single-bone IK and a world-space copy.
use zipzi_contract::authoring::RigEdit;
use zipzi_core::{function::*, skeleton::*, Status};
use zipzi_sdk::Commands;

pub fn id(n: u32) -> String {
    format!("61000000-0000-4000-8000-{n:012}")
}
pub fn create(c: &mut Commands) -> Result<(), Status> {
    use FunctionEdit::*;
    use Unit::*;
    c.create_part(zipzi_core::Part {
        id: id(0),
        name: "Look rig".into(),
        runtime_id: "LookRig".into(),
        ..Default::default()
    })?;
    let (y, x) = 15f32.to_radians().sin_cos();
    for (n, name) in ["Root", "Head", "Target", "Eye", "Lid", "Observer"]
        .into_iter()
        .enumerate()
    {
        let mut setup = BoneLocal::default();
        if n == 2 {
            setup.x = f64::from(x) * 100.;
            setup.y = f64::from(y) * 100.;
        }
        c.create_bone(
            Some(id(0).into()),
            Bone {
                id: id(n as u32 + 1),
                name: name.into(),
                parent_id: ((n != 0).then(|| id(1))).map(zipzi_core::SpaceParentId::Bone),
                length: 10.,
                surface_anchor: None,
                motion_space: None,
                inherit: Inherit::Normal,
                setup,
                ..Default::default()
            },
        )?;
    }
    let owner = "LookAt";
    let mut edits = vec![CreateComposite {
        id: owner.into(),
        name: owner.into(),
        inputs: [("angle", Degrees), ("amount", Weight), ("offset", Degrees)]
            .into_iter()
            .map(|(name, unit)| Input {
                id: name.into(),
                name: name.into(),
                domain: Domain::Value { unit },
            })
            .collect(),
    }];
    let arg = |port: &str, value| FunctionArgument {
        port: port.into(),
        value,
    };
    let input = |port: &str| FunctionValue::Input { input: port.into() };
    let output = |call: &str| FunctionValue::Output {
        call: call.into(),
        output: "value".into(),
    };
    for (key, operation, arguments) in [
        (
            "sum",
            ScalarOp::Add { unit: Degrees },
            vec![arg("a", input("angle")), arg("b", input("offset"))],
        ),
        (
            "eye",
            ScalarOp::Lerp { unit: Degrees },
            vec![
                arg(
                    "a",
                    FunctionValue::Constant {
                        unit: Degrees,
                        value: 0.,
                    },
                ),
                arg("b", output("sum")),
                arg("k", input("amount")),
            ],
        ),
        (
            "lid",
            ScalarOp::Multiply { unit: Degrees },
            vec![
                arg("a", output("eye")),
                arg(
                    "b",
                    FunctionValue::Constant {
                        unit: Ratio,
                        value: 0.5,
                    },
                ),
            ],
        ),
    ] {
        edits.push(AddScalarOp {
            owner: owner.into(),
            id: key.into(),
            function: format!("look-{key}"),
            operation,
            arguments,
        });
        if key != "sum" {
            edits.push(ExportOutput {
                owner: owner.into(),
                id: key.into(),
                call: key.into(),
                output: "value".into(),
            });
        }
    }
    c.edit_function_batch(edits)?;
    let mut add = |n, name: &str, target, bones, kind| {
        c.edit_rig(RigEdit::CreateConstraint {
            constraint: RigConstraint {
                id: id(n),
                name: name.into(),
                target,
                bones,
                kind,
                globals: vec![],
                setup: Default::default(),
                skin_required: false,
                legacy_spine_42: false,
            },
        })
    };
    add(
        10,
        "Head IK",
        id(3),
        vec![id(2)],
        ConstraintKind::Ik {
            scale_y: ScaleYMode::None,
        },
    )?;
    add(
        11,
        owner,
        owner.into(),
        vec![id(4), id(5)],
        ConstraintKind::Function {
            inputs: [
                ("angle".into(), SolverSource::LocalRotation { bone: id(2) }),
                (
                    "amount".into(),
                    SolverSource::Constant {
                        unit: Weight,
                        value: 0.5,
                    },
                ),
                (
                    "offset".into(),
                    SolverSource::Constant {
                        unit: Degrees,
                        value: 5.,
                    },
                ),
            ]
            .into(),
            outputs: ["eye", "lid"]
                .map(|port| RotationOutput {
                    port: port.into(),
                    weight: 1.,
                })
                .into(),
            after: None,
        },
    )?;
    add(
        12,
        "Copy eye",
        id(4),
        vec![id(6)],
        ConstraintKind::Transform {
            local_source: false,
            local_target: false,
            additive: false,
            clamp: false,
            offsets: [0.; 6],
            mappings: vec![TransformMapping {
                from: TransformProperty::Rotate,
                to: TransformProperty::Rotate,
                origin: 0.,
                offset: 0.,
                scale: 1.,
                max: 360.,
            }],
        },
    )
}
