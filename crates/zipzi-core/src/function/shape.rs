//! Validate the destinations of an ordinary table independently from its
//! axes. Several properties may share a port. Only a domain may have no ports.
use super::*;
use crate::{document::MeshAppearanceChannel, skeleton::BoneChannel, SpaceParentId};

pub fn validate_shape_column(
    key: &PropertyKey,
    column: &Column,
    warp_size: Option<(u32, u32)>,
) -> Result<(), Status> {
    let invalid = || Status::error("INCOMPATIBLE_FUNCTION_TARGET", format!("{key:?}"));
    let color = match (key, column) {
        (
            PropertyKey::Bone {
                channel: BoneChannel::X | BoneChannel::Y,
                ..
            },
            Column::Coordinate { .. },
        ) => return Ok(()),
        (PropertyKey::Bone { channel, .. }, Column::Reflection { .. }) if channel.discrete() => {
            return Ok(())
        }
        (PropertyKey::Bone { channel, .. }, Column::Scalar { unit, .. })
            if !matches!(channel, BoneChannel::X | BoneChannel::Y)
                && !channel.discrete()
                && *unit == channel.unit() =>
        {
            channel.appearance()
        }
        (
            PropertyKey::DeformerAppearance { channel, .. },
            Column::Scalar {
                unit: Unit::Ratio, ..
            },
        ) => Some(*channel),
        (PropertyKey::WarpPoints { .. }, Column::WarpPoints { rows, columns, .. }) => {
            if warp_size != Some((*rows, *columns)) {
                return Err(Status::error(
                    "INCOMPATIBLE_WARP_LAYOUT",
                    key.object().unwrap(),
                ));
            }
            return Ok(());
        }
        _ => return Err(invalid()),
    };
    if let (Some(ch), Column::Scalar { values, .. }) = (color, column) {
        if values
            .iter()
            .any(|&v| v < 0. || (ch != MeshAppearanceChannel::Opacity && v > 1.))
        {
            return Err(Status::error("INVALID_APPEARANCE", format!("{key:?}")));
        }
    }
    Ok(())
}

pub fn validate_shape_samples(
    id: &str,
    samples: &ShapeSamples,
    warp_size: Option<(u32, u32)>,
) -> Result<(), Status> {
    if samples.target.as_str().is_empty()
        || (matches!(samples.target, SpaceParentId::Transform(_)) != warp_size.is_some())
        || (samples.ports.is_empty() && !samples.domain)
    {
        return Err(Status::error("INVALID_SHAPE_TARGET", id));
    }
    for (field, port) in &samples.ports {
        let key = samples
            .property(field)
            .ok_or_else(|| Status::error("INVALID_SHAPE_PROPERTY", field))?;
        let column = samples
            .outputs
            .get(port)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", port))?;
        validate_shape_column(&key, column, warp_size)?;
    }
    Ok(())
}

/// Property-only edit addressed by definition-local axis and sample IDs.
/// Resolve and check before taking ownership of a shared buffer.
pub fn set_shape_cell(
    table: &mut SampleTable,
    port: &str,
    samples: &BTreeMap<String, String>,
    value: ShapeValue,
) -> Result<(), Status> {
    let column = table
        .outputs
        .get_mut(port)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", port))?;
    let slot = GridLayout::new(&table.axes).resolve_address(samples, column.cells())?;
    column.set_shape_value(slot, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        document::{AxisReduction, GridInsertion, GridOperation},
        skeleton::BoneLocal,
        Appearance, BindingSample, Vec2, WarpBezier, WarpBezierNode,
    };
    use std::sync::Arc;
    fn id(n: u128) -> String {
        uuid::Uuid::from_u128(n).to_string()
    }
    fn axes(count: u128) -> Arc<Vec<GridAxis>> {
        Arc::new(
            (1..=count)
                .map(|i| GridAxis {
                    id: id(i * 10),
                    unassigned: false,
                    samples: (1..=3)
                        .map(|j| BindingSample {
                            id: id(i * 10 + j),
                            value: j as f32 - 1.,
                        })
                        .collect(),
                })
                .collect(),
        )
    }
    fn add() -> GridOperation {
        GridOperation::InsertSamples {
            samples: [10, 20]
                .map(|axis| GridInsertion {
                    axis_id: id(axis),
                    sample: BindingSample {
                        id: id(axis + 4),
                        value: 0.5,
                    },
                })
                .into(),
        }
    }
    fn edit(table: &SampleTable, op: GridOperation) -> Result<SampleTable, Status> {
        edit_table(table, op, 0., Default::default(), &Default::default())
    }
    fn table(samples: &ShapeSamples) -> SampleTable {
        SampleTable {
            axes: axes(2),
            sampling: Sampling::Ordinary,
            outputs: samples.outputs.clone(),
        }
    }
    fn controller(rows: u32) -> WarpBezier {
        WarpBezier {
            rows,
            columns: 1,
            nodes: vec![
                WarpBezierNode {
                    position: Vec2::new(5., 6.),
                    handles: Default::default()
                };
                2 * (rows as usize + 1)
            ],
        }
    }

    #[test]
    fn precise_coordinates_and_discrete_reflection_keep_column_identity() {
        let start = 100_000.000_000_001;
        let poses: Vec<_> = (0..9)
            .map(|i| BoneLocal {
                x: start + i as f64,
                y: 8.,
                reflect_x: i % 2 == 1,
                ..Default::default()
            })
            .collect();
        let mut shape = ShapeSamples::bone(
            id(42),
            false,
            &[BoneChannel::X, BoneChannel::Y, BoneChannel::ReflectX],
            &poses,
        );
        validate_shape_samples("bone", &shape, None).unwrap();
        let before = table(&shape);
        let x = shape.property("x").unwrap();
        shape
            .set(2, &x, ShapeValue::Coordinate { value: start })
            .unwrap();
        let Column::Coordinate { values: old_y } = &before.outputs["y"] else {
            unreachable!()
        };
        let Column::Coordinate { values: y } = &shape.outputs["y"] else {
            unreachable!()
        };
        assert!(Arc::ptr_eq(old_y, y));
        assert_eq!(
            shape.outputs["x"].shape_value(2),
            Some(ShapeValue::Coordinate { value: start })
        );
        assert_ne!(
            before.outputs["x"].shape_value(2),
            shape.outputs["x"].shape_value(2)
        );
        let after = edit(&before, add()).unwrap();
        assert!(after.outputs.values().all(|v| v.cells() == 16));
        assert_eq!(
            after.outputs["x"].shape_value(1),
            Some(ShapeValue::Coordinate { value: start + 0.5 })
        );
        assert_eq!(
            after.outputs["reflect_x"].shape_value(1),
            Some(ShapeValue::Reflection { value: false })
        );
        assert_eq!(after.axes[0].samples[2].id, id(12));
        assert_eq!(after.axes[1].samples[2].id, id(22));
        let bytes = serde_json::to_vec(&after).unwrap();
        let read: SampleTable = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(after, read);
    }

    #[test]
    fn lattice_follows_the_row_and_only_safe_controller_interpolation_is_allowed() {
        let make = |middle: Option<WarpBezier>| {
            ShapeSamples::warp(
                id(55),
                1,
                1,
                (0..9).map(|i| {
                    (
                        WarpShape {
                            positions: vec![Vec2::new(i as f32, 0.); 4],
                            bezier: if i == 1 {
                                middle.clone()
                            } else {
                                Some(controller(1))
                            },
                        },
                        Appearance::default(),
                    )
                }),
            )
        };
        let mixed = make(None);
        validate_shape_samples("warp", &mixed, Some((1, 1))).unwrap();
        assert!(validate_shape_samples("warp", &mixed, Some((2, 1))).is_err());
        let initial = table(&mixed);
        let updated = edit(&initial, add()).unwrap();
        let Column::WarpPoints { values, .. } = &updated.outputs[WARP_POINTS] else {
            unreachable!()
        };
        assert_eq!(values.len(), 16);
        assert!(Arc::ptr_eq(&values[0], &mixed.lattices().unwrap()[0]));
        assert_eq!(values[1].positions[0].x, 0.5);
        assert!(values[1].bezier.is_none());
        assert!(values[4].bezier.is_some());
        let reduce = GridOperation::RemoveAxis {
            axis_id: id(10),
            reduction: Some(AxisReduction::Resample(0.5)),
            keep_pending: false,
        };
        assert_eq!(
            edit(&initial, reduce).unwrap_err().code,
            "BEZIER_NOT_REPRESENTABLE"
        );
        let different = make(Some(controller(2)));
        assert_eq!(
            edit(&table(&different), add()).unwrap_err().code,
            "BEZIER_NOT_REPRESENTABLE"
        );
        assert_eq!(initial, table(&mixed));
    }

    #[test]
    fn isolating_one_scale_application_keeps_the_domain_and_the_other_axis() {
        let locals = [BoneLocal::default(); 9];
        let samples = ShapeSamples::uniform_bone(id(62), &locals);
        let initial = table(&samples);
        let mut g = FunctionGraph::default();
        g.functions
            .insert("table".into(), FunctionDef::Table(initial.clone()));
        let args: BTreeMap<_, _> = initial
            .axes
            .iter()
            .map(|a| (a.id.clone(), Argument::from(a.id.clone())))
            .collect();
        let call = Call {
            id: "call".into(),
            function_id: "table".into(),
            arguments: args.clone(),
            weights: None,
        };
        let export = |name: &str, port: &str| Export {
            id: name.into(),
            call_id: "call".into(),
            output_id: port.into(),
        };
        g.functions.insert(
            "root".into(),
            FunctionDef::Composite(Composite {
                calls: vec![call],
                outputs: vec![
                    export("scale", "scale_x"),
                    export("range", SampleTable::DOMAIN),
                ],
                ..Default::default()
            }),
        );
        let apps = [BoneChannel::ScaleX, BoneChannel::ScaleY].map(|c| Application {
            id: c.port().into(),
            weight: None,
            output_id: "scale".into(),
            target: Target::Property {
                key: samples.property(c.port()).unwrap(),
                contribution: Contribution::Absolute,
            },
        });
        g.instances.insert(
            "i".into(),
            Instance {
                function_id: "root".into(),
                applications: apps.to_vec(),
                mix_modes: Default::default(),
                drivers: Default::default(),
            },
        );
        let split = isolate_column(&mut g, "i", "scale_x").unwrap();
        let FunctionDef::Table(t) = &g.functions[&split.definition] else {
            unreachable!()
        };
        assert_eq!(t.outputs.len(), 1);
        assert_eq!(t.outputs["scale_x"], initial.outputs["scale_x"]);
        assert_eq!(t.axes, initial.axes);
        assert_eq!(g.functions["table"], FunctionDef::Table(initial));
        assert_eq!(g.instances["i"].applications[1], apps[1]);
        let FunctionDef::Composite(c) = &g.functions["root"] else {
            unreachable!()
        };
        assert_eq!(c.calls[1].arguments, args);
        assert_eq!(c.outputs[1], export("range", SampleTable::DOMAIN));
        assert_eq!(edit(t, add()).unwrap().outputs["scale_x"].cells(), 16);
    }
}
