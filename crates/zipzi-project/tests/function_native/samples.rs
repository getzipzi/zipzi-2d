use super::*;
use zipzi_core::{DrawableFrame, PreviewValues};

pub const SINGLE: &[u8] = include_bytes!("../../../../fixtures/function/calls/single-v53.zipzi");
pub const SHARED: &[u8] = include_bytes!("../../../../fixtures/function/calls/shared-v53.zipzi");
pub const CAT: &[u8] = include_bytes!("../../../../fixtures/function/calls/cat-v53.zipzi");
pub const FACE: &[u8] = include_bytes!("../../../../fixtures/function/calls/face-v53.zipzi");

#[test]
fn v53_source_identity_and_key_aliases() {
    let idle = "440fc326-bb8d-4cb9-a885-becc3f56bca9";
    let happy = "30000000-0000-4000-8000-000000000099";
    let definition = "curve/52011fd9-93bd-4e7b-8f53-43ba4bbb47dd";
    for bytes in [SINGLE, SHARED, CAT] {
        let base = load_native_with_resources(bytes).unwrap();
        assert_eq!(base.document_version, 53);
        let doc = base.document;
        let source = doc.motion_source(idle).unwrap();
        assert_eq!(
            source.tracks.iter().next().unwrap().call.function_id,
            definition
        );
        let track = &doc.motion(idle).unwrap().tracks[0];
        if bytes == CAT {
            assert_eq!(doc.mesh_order().len(), 34);
            assert_eq!(
                track
                    .segments
                    .iter()
                    .map(|s| (s.end.time, s.end.value))
                    .collect::<Vec<_>>(),
                [(0.8, 1.), (1., 0.), (1.2, 1.), (2., 1.)]
            );
        } else {
            assert_eq!(track.initial.id, "fb363160-23dd-4658-95d0-297a8769cdab");
        }
        if bytes != SINGLE {
            assert_eq!(
                doc.motion_source(happy)
                    .unwrap()
                    .tracks
                    .iter()
                    .next()
                    .unwrap()
                    .call
                    .function_id,
                definition
            );
            assert_ne!(
                track.initial.id,
                doc.motion(happy).unwrap().tracks[0].initial.id
            );
        }
    }
}

#[test]
fn v53_bilinear_face() {
    let base = load_native_with_resources(FACE).unwrap();
    assert_eq!(base.document_version, 53);
    let doc = base.document;
    let mut frame = DrawableFrame::default();
    for x in [-30., 0., 15., 30.] {
        for y in [-30., 0., 15., 30.] {
            let preview = PreviewValues::from([
                ("54000000-0000-0000-0000-000000000001".to_owned(), x),
                ("54000000-0000-0000-0000-000000000002".to_owned(), y),
            ]);
            assert!(zipzi_core::evaluate_frame(&doc, &preview, &mut frame).is_ok());
            let nose = &frame.drawables[0];
            assert!(nose.enabled);
            assert_eq!(nose.draw_order, 0);
            assert_eq!(nose.multiply_color, [1.; 4]);
            assert_eq!(nose.screen_color, [0., 0., 0., 1.]);
            assert_eq!(nose.positions.len(), 4);
            for (point, (u, v)) in
                nose.positions
                    .iter()
                    .zip([(128., 24.), (232., 128.), (128., 232.), (24., 128.)])
            {
                assert_eq!((point.x, point.y), (u + x * 0.5, v + y * 0.5));
            }
            assert_eq!(nose.opacity, 1. - x.max(0.) * y.max(0.) / 900.);
        }
    }
}

#[test]
fn pure_calls_preserve_every_v53_motion_key_and_subframe() {
    use zipzi_animation::{sample_motion_curve, CompiledCurve};
    use zipzi_core::function::{Arguments, FunctionProgram};
    for bytes in [SINGLE, SHARED, CAT] {
        let doc = load_native(bytes).unwrap();
        let program =
            FunctionProgram::compile(doc.function_data().unwrap().function_graph.into()).unwrap();
        for id in doc.motion_order() {
            let clip = doc.motion(id).unwrap();
            let source = doc.motion_source(id).unwrap();
            for half_frame in 0..=(clip.duration * clip.fps * 2.) as usize {
                let seconds = half_frame as f32 / (clip.fps * 2.);
                let outputs = program
                    .sample_instance(id, &Arguments::from([(source.time.id.clone(), seconds)]))
                    .unwrap();
                assert_eq!(outputs.len(), clip.tracks.len());
                for ((application, sample), track) in outputs.iter().zip(&clip.tracks) {
                    assert_eq!(application.id, track.id);
                    assert_eq!(sample.path, [track.id.clone()]);
                    assert_eq!(
                        sample.scalar(),
                        Some(sample_motion_curve(
                            &CompiledCurve::from_track(track, clip.fps),
                            seconds,
                            clip.restricted_beziers
                        ))
                    );
                }
            }
        }
    }
}

#[test]
fn motion_call_rejects_an_argument_with_the_wrong_unit() {
    let mut wire = project_json(CAT);
    let functions = wire["document"]["function_graph"]["functions"]
        .as_object_mut()
        .unwrap();
    let call = &mut functions
        .get_mut("motion/30000000-0000-4000-8000-000000000099")
        .unwrap()["calls"][0];
    call["arguments"]["t"] = json!({"unit":"weight","value":0.25});
    assert!(load_native(&replace_project_json(CAT, &wire)).is_err());
}

#[test]
fn property_catalog_agrees_across_hosts_and_traces() {
    use zipzi_core::{
        document::MeshAppearanceChannel,
        function::{Contribution, PropertyKey, Unit},
        skeleton::BoneChannel,
        state::PropertyHost,
    };
    let face = load_native(FACE).unwrap();
    let properties = face
        .properties(PropertyHost::Parameter(&face.parameter_order()[0]))
        .unwrap();
    let nose = PropertyKey::MeshAppearance {
        mesh: face.mesh_order()[0].clone(),
        channel: MeshAppearanceChannel::Opacity,
    };
    for key in [
        PropertyKey::MeshGeometry {
            mesh: face.mesh_order()[0].clone(),
        },
        PropertyKey::Selection {
            member: zipzi_core::function::StepTarget::MeshOrder {
                mesh: face.mesh_order()[0].clone(),
            },
        },
    ] {
        let entry = properties.iter().find(|p| p.key == key).unwrap();
        assert_eq!(
            (entry.unit, entry.neutral, entry.unavailable),
            (None, None, None)
        );
    }
    let opacity = properties.iter().find(|p| p.key == nose).unwrap();
    assert_eq!(opacity.unit, Some(Unit::Ratio));
    assert_eq!(opacity.contribution, Contribution::Offset);
    assert_eq!(opacity.neutral, Some(0.));
    let absolute = format!("{}/opacity", face.binding_order()[0]);
    assert_eq!(opacity.absolute_application.as_ref(), Some(&absolute));
    let detached = prepare(&face, |b| {
        b.edit_function(zipzi_core::function::FunctionEdit::IsolateColumn {
            application: absolute.clone(),
        })
    });
    let independent = detached
        .properties(PropertyHost::Parameter(&face.parameter_order()[0]))
        .unwrap()
        .into_iter()
        .find(|p| p.key == nose)
        .unwrap();
    for doc in [&face, &detached] {
        let mut preview = zipzi_animation::MotionPreview::new(doc);
        let trace = preview
            .seek_with_trace(0., &face.mesh_order()[0], |_, _| true)
            .unwrap();
        let source = trace
            .sources
            .iter()
            .position(|s| s.record == absolute)
            .unwrap();
        let hits: Vec<_> = trace
            .contributions
            .iter()
            .filter(|e| e.source == source)
            .collect();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].value, Some(1.));
        assert_eq!(hits[0].weight, Some(1.));
    }
    assert_eq!(independent.absolute_application, Some(absolute));
    assert_eq!(independent.unavailable, None);
    assert!(independent.applications.is_empty());
    assert_eq!(opacity.unavailable, None);
    let doc = load_native(include_bytes!(
        "../../../../fixtures/function/properties/turn-v53.zipzi"
    ))
    .unwrap();
    let axis = &doc.parameter_order()[0];
    let parameters = doc.properties(PropertyHost::Parameter(axis)).unwrap();
    assert!(parameters
        .iter()
        .any(|p| p.key.object() == Some(axis) && p.unavailable == Some("FUNCTION_CYCLE")));
    for motion in doc.motion_order() {
        let time = doc.properties(PropertyHost::Motion(motion)).unwrap();
        assert!(parameters
            .iter()
            .map(|p| (&p.key, p.unit))
            .eq(time.iter().map(|p| (&p.key, p.unit))));
    }
    let rotation = parameters
        .iter()
        .find(|p| {
            matches!(
                p.key,
                PropertyKey::Bone {
                    channel: BoneChannel::Rotation,
                    ..
                }
            ) && p.requires_confirmation
        })
        .unwrap();
    assert_eq!(rotation.unit, Some(Unit::Degrees));
    assert!(doc
        .function_sources(rotation.key.object().unwrap())
        .unwrap()
        .iter()
        .any(|row| row.property.as_ref() == Some(&rotation.key)
            && rotation.applications.contains(&row.record)));
}

#[test]
fn face_columns_share_one_layout_but_not_buffers() {
    use std::sync::Arc;
    use zipzi_core::{
        document::{AxisReduction, GridOperation as Op},
        function::*,
    };
    let face = load_native(FACE).unwrap();
    let source = face.mesh_shape(&face.binding_order()[0]).unwrap();
    let table = source.definition.clone();
    let Column::Positions {
        values: positions, ..
    } = &table.outputs["positions"]
    else {
        panic!()
    };
    assert_eq!(table.outputs.len(), 9);
    validate_table("face", &table).unwrap();
    let mut draft = table.clone();
    let address = GridLayout::new(&table.axes).address(8).unwrap();
    set_table_scalar(&mut draft, "opacity", &address, 0.125).unwrap();
    let Column::Positions { values, .. } = &draft.outputs["positions"] else {
        panic!()
    };
    assert!(Arc::ptr_eq(values, positions));
    assert!(Arc::ptr_eq(&draft.axes, &table.axes));
    assert_ne!(draft.outputs["opacity"], table.outputs["opacity"]);
    for (port, column) in &table.outputs {
        if port != "opacity" {
            assert_eq!(column, &draft.outputs[port]);
        }
    }
    let change = |t: &SampleTable, op| {
        edit_table(t, op, 0., Default::default(), &Default::default()).unwrap()
    };
    let x = table.axes[0].id.clone();
    let y = table.axes[1].id.clone();
    let insert = |axis_id: String| Op::InsertSample {
        axis_id,
        id: uuid::Uuid::new_v4().to_string(),
        value: 15.,
    };
    let twelve = change(&table, insert(x.clone()));
    assert!(twelve.outputs.values().all(|c| c.cells() == 12));
    let sixteen = change(&twelve, insert(y.clone()));
    assert!(sixteen.outputs.values().all(|c| c.cells() == 16));
    let Column::Scalar { values, .. } = &sixteen.outputs["opacity"] else {
        panic!()
    };
    assert_eq!(values[10], 0.75);
    let Column::Positions { values, .. } = &sixteen.outputs["positions"] else {
        panic!()
    };
    assert_eq!((values[10][0].x, values[10][0].y), (135.5, 31.5));
    let swapped = change(
        &sixteen,
        Op::ReorderAxes {
            axis_ids: vec![y.clone(), x.clone()],
        },
    );
    assert_eq!(
        change(
            &swapped,
            Op::ReorderAxes {
                axis_ids: vec![x, y.clone()]
            }
        ),
        sixteen
    );
    let reduced = change(
        &swapped,
        Op::RemoveAxis {
            axis_id: y,
            reduction: Some(AxisReduction::Slice(15.)),
            keep_pending: false,
        },
    );
    assert!(reduced.outputs.values().all(|c| c.cells() == 4));
    assert!(set_table_scalar(
        &mut draft,
        "opacity",
        &GridLayout::new(&sixteen.axes).address(10).unwrap(),
        1.
    )
    .is_err());
}

#[test]
fn face_isolate_absolute_opacity_edit_and_two_reopens() {
    use std::sync::Arc;
    use zipzi_core::document::GridOperation;
    use zipzi_core::function::{FunctionEdit as Edit, *};
    let base = load_native_with_resources(FACE).unwrap();
    let doc = base.document;
    let id = &doc.binding_order()[0];
    let group = doc.mesh_shape(id).unwrap();
    let application = format!("{id}/opacity");
    let at = |d: &DocumentState, x: f32, y: f32| {
        let mut frame = DrawableFrame::default();
        let inputs = PreviewValues::from([
            (doc.parameter_order()[0].clone(), x),
            (doc.parameter_order()[1].clone(), y),
        ]);
        zipzi_core::evaluate_frame(d, &inputs, &mut frame)
            .into_result()
            .unwrap();
        frame.drawables.remove(0)
    };
    let changed = prepare(&doc, |b| {
        b.edit_function(Edit::SetColumnScalar {
            application: application.clone(),
            samples: GridLayout::new(&group.definition.axes).address(8).unwrap(),
            value: 0.5,
        })
    });
    let after = &changed.mesh_shape(id).unwrap().definition;
    let Column::Positions { values: a, .. } = &group.definition.outputs["positions"] else {
        panic!()
    };
    let Column::Positions { values: b, .. } = &after.outputs["positions"] else {
        panic!()
    };
    assert!(Arc::ptr_eq(a, b));
    assert_eq!(at(&changed, 15., 15.).opacity, 0.875);
    let split = prepare(&doc, |b| {
        b.edit_function(Edit::IsolateColumn {
            application: application.clone(),
        })
    });
    let join = || Edit::RejoinColumn {
        application: application.clone(),
    };
    let rejoined = prepare(&split, |b| b.edit_function(join()));
    assert_eq!(rejoined.mesh_shape(id).unwrap(), group);
    assert_eq!(at(&rejoined, 15., 15.), at(&doc, 15., 15.));
    let unbound = prepare(&split, |b| {
        b.edit_function(Edit::DisconnectColumn {
            application: application.clone(),
        })
    });
    let restored = load_native(&upgrade(&unbound, &base.resources)).unwrap();
    assert_eq!(restored.mesh_shape(id).unwrap().ports.0.len(), 8);
    assert_eq!(at(&restored, 15., 15.).opacity, 1.);
    let graph = split.function_data().unwrap();
    assert_eq!(
        graph.function_graph.instances["character"].applications,
        doc.function_data().unwrap().function_graph.instances["character"].applications
    );
    let reopened = load_native_with_resources(&upgrade(&split, &base.resources)).unwrap();
    let split = reopened.document;
    assert_eq!(graph, split.function_data().unwrap());
    for x in [-30., -6., 0., 0.001, 15., 30.] {
        for y in [-30., -2., 0., 9., 15., 30.] {
            assert_eq!(at(&doc, x, y), at(&split, x, y));
        }
    }
    let mut edits = vec![];
    let mut samples = std::collections::BTreeMap::new();
    for a in group.definition.axes.iter() {
        let sample = uuid::Uuid::new_v4().to_string();
        samples.insert(a.id.clone(), sample.clone());
        edits.push(Edit::EditColumnLayout {
            application: application.clone(),
            operation: GridOperation::InsertSample {
                axis_id: a.id.clone(),
                id: sample,
                value: 15.,
            },
        });
    }
    // The layout matches at preflight, but the insertions invalidate the join.
    let mut mixed = edits.clone();
    mixed.push(join());
    let mut candidate = split.builder();
    assert_eq!(
        candidate.edit_function_batch(mixed).unwrap_err().code,
        "INCOMPATIBLE_COLUMN_LAYOUT"
    );
    assert!(candidate.freeze().is_err());
    let keyed = prepare(&split, |b| b.edit_function_batch(edits));
    assert_eq!(at(&keyed, 15., 15.), at(&doc, 15., 15.));
    let mut lossy = keyed.builder();
    assert_eq!(
        lossy.edit_function(join()).unwrap_err().code,
        "INCOMPATIBLE_COLUMN_LAYOUT"
    );
    assert!(lossy.freeze().is_err());
    let edited = prepare(&keyed, |b| {
        b.edit_function(Edit::SetColumnScalar {
            application: application.clone(),
            samples,
            value: 0.25,
        })
    });
    let edited = load_native(&upgrade(&edited, &reopened.resources)).unwrap();
    assert_eq!(at(&edited, 15., 15.).opacity, 0.25);
    assert_eq!(
        at(&edited, 15., 15.).positions,
        at(&doc, 15., 15.).positions
    );
    let ordinary = &edited.mesh_shape(id).unwrap().definition;
    assert_eq!(ordinary.outputs.len(), 8);
    assert!(ordinary.outputs.values().all(|c| c.cells() == 9));
    let program = edited.function_snapshot().unwrap();
    let (_, leaf, port) = program.output_source("character", &application).unwrap();
    let Some(FunctionDef::Table(t)) = program.definition(leaf) else {
        panic!()
    };
    assert_eq!(t.outputs.len(), 1);
    assert_eq!(t.outputs[port].cells(), 16);
}

#[test]
fn face_independent_positions_follow_vertex_ids_through_topology_and_reopen() {
    use zipzi_core::{evaluation::authoring_mesh_positions, function::*};
    let base = load_native_with_resources(FACE).unwrap();
    let doc = base.document;
    let binding = &doc.binding_order()[0];
    let mesh_id = &doc.mesh_order()[0];
    let inputs = PreviewValues::from([
        (doc.parameter_order()[0].clone(), 15.),
        (doc.parameter_order()[1].clone(), 15.),
    ]);
    let application = format!("{binding}/positions");
    let split = prepare(&doc, |b| {
        b.edit_function(FunctionEdit::IsolateColumn {
            application: application.clone(),
        })
    });
    let mut expected = authoring_mesh_positions(&doc, mesh_id, &inputs).unwrap();
    assert_eq!(
        authoring_mesh_positions(&split, mesh_id, &inputs).unwrap(),
        expected
    );
    let mut mesh = split.mesh(mesh_id).unwrap().clone();
    let mapping = mesh.vertex_ids.iter().map(|&v| (v, Some(v))).collect();
    mesh.base_positions.swap(0, 1);
    mesh.uvs.swap(0, 1);
    mesh.vertex_ids.swap(0, 1);
    expected.swap(0, 1);
    let edited = prepare(&split, |b| {
        b.replace_mesh_topology(
            mesh,
            split.binding_for_mesh(mesh_id).cloned(),
            vec![],
            vec![],
            mapping,
        )
    });
    assert_eq!(split.mesh_shape(binding), edited.mesh_shape(binding));
    let reopened = load_native(&upgrade(&edited, &base.resources)).unwrap();
    assert_eq!(
        authoring_mesh_positions(&reopened, mesh_id, &inputs).unwrap(),
        expected
    );
    let mut frame = DrawableFrame::default();
    zipzi_core::evaluate_frame(&reopened, &inputs, &mut frame)
        .into_result()
        .unwrap();
    assert_eq!(frame.drawables[0].positions, expected);
    let p = reopened.function_snapshot().unwrap();
    let (_, leaf, port) = p.output_source(CHARACTER_INSTANCE, &application).unwrap();
    let Some(FunctionDef::Table(t)) = p.definition(leaf) else {
        panic!()
    };
    let Column::Positions { vertex_ids, values } = &t.outputs[port] else {
        panic!()
    };
    assert_eq!(
        vertex_ids.as_slice(),
        reopened.mesh(mesh_id).unwrap().vertex_ids
    );
    let old = doc
        .mesh_shape(binding)
        .unwrap()
        .columns()
        .positions
        .unwrap();
    assert_eq!(values.len(), 9);
    for (before, after) in old.iter().zip(values.iter()) {
        let mut reordered = before.as_ref().clone();
        reordered.swap(0, 1);
        assert_eq!(reordered, **after);
    }
}

#[test]
fn face_grid_edits_preserve_private_columns_and_existing_vertex_buffers() {
    use std::sync::Arc;
    use zipzi_core::{
        document::{AxisReduction, BindingGridEdit, GridOperation},
        function::*,
    };
    let base = load_native_with_resources(FACE).unwrap();
    let doc = base.document;
    let binding = &doc.binding_order()[0];
    let split = prepare(&doc, |b| {
        b.edit_function(FunctionEdit::IsolateColumn {
            application: format!("{binding}/positions"),
        })
    });
    let program = split.function_snapshot().unwrap();
    let (_, leaf, _) = program
        .output_source(CHARACTER_INSTANCE, &format!("{binding}/positions"))
        .unwrap();
    let before = split.function_definition(leaf).unwrap();
    let operation = |doc: &DocumentState, operation| {
        prepare(doc, |b| {
            b.edit_binding_grid(
                BindingGridEdit::Edit {
                    owner: binding.clone(),
                    operation,
                },
                Default::default(),
                &Default::default(),
            )
            .map(|_| ())
        })
    };
    let mut grouped = doc.clone();
    let mut edited = split.clone();
    let axes = &doc.mesh_shape(binding).unwrap().definition.axes;
    for (i, axis) in axes.iter().enumerate() {
        let insert = GridOperation::InsertSample {
            axis_id: axis.id.clone(),
            id: uuid::Uuid::new_v4().to_string(),
            value: 15.,
        };
        grouped = operation(&grouped, insert.clone());
        edited = operation(&edited, insert);
        assert_eq!(edited.function_definition(leaf), Some(before));
        let shape = edited.mesh_shape(binding).unwrap();
        assert_eq!(shape.definition.outputs.len(), 8);
        assert!(shape
            .definition
            .outputs
            .values()
            .all(|v| v.cells() == [12, 16][i]));
        assert!(Arc::ptr_eq(
            &doc.mesh_shape(binding)
                .unwrap()
                .columns()
                .positions
                .unwrap()[0],
            &grouped
                .mesh_shape(binding)
                .unwrap()
                .columns()
                .positions
                .unwrap()[0]
        ));
    }
    for axis in axes.iter() {
        edited = operation(
            &edited,
            GridOperation::RemoveAxis {
                axis_id: axis.id.clone(),
                reduction: Some(AxisReduction::Slice(0.)),
                keep_pending: false,
            },
        );
        assert_eq!(edited.function_definition(leaf), Some(before));
    }
    let reopened = load_native(&upgrade(&edited, &base.resources)).unwrap();
    assert_eq!(reopened.function_definition(leaf), Some(before));
    let mesh = &doc.mesh_order()[0];
    assert_eq!(
        doc.mesh(mesh).unwrap().base_positions,
        reopened.mesh(mesh).unwrap().base_positions
    );
}

#[test]
fn ordinary_cell_writes_respect_readers_and_draft_membership() {
    use std::sync::Arc;
    use zipzi_contract::authoring::MeshCellEdit;
    use zipzi_core::{document::MeshAppearanceChannel as Ch, function::*, MeshCellValue};
    let mut wire = project_json(FACE);
    let ports = wire["document"]["function_graph"]["functions"]["character"]["outputs"]
        .as_array_mut()
        .unwrap();
    let other = ports
        .iter_mut()
        .find(|e| e["output_id"] == "multiply_r")
        .unwrap();
    other["output_id"] = json!("opacity");
    let opened = load_native_with_resources(&replace_project_json(FACE, &wire)).unwrap();
    let doc = opened.document;
    let id = &doc.binding_order()[0];
    let b = doc.binding(id).unwrap();
    let samples = GridLayout::new(&b.axes).sample_ids(8).unwrap();
    let edit = |channel| MeshCellEdit {
        samples: samples.clone(),
        value: MeshCellValue::Scalar {
            channel,
            value: 0.5,
        },
    };
    for channel in [Ch::Opacity, Ch::MultiplyRed] {
        let mut d = doc.builder();
        let err = d
            .set_mesh_cell(id, edit(channel))
            .and_then(|_| d.freeze())
            .unwrap_err();
        assert_eq!(err.code, "SHARED_FUNCTION_SOURCE");
    }
    let readers = doc.mesh_table_readers(id, Some("opacity")).unwrap();
    assert_eq!(readers.len(), 2);
    let change = |applications| FunctionEdit::SetSharedScalar {
        binding: id.clone(),
        output: "opacity".into(),
        applications,
        samples: GridLayout::new(&b.axes).address(8).unwrap(),
        value: 0.5,
    };
    let mut invalid = doc.builder();
    assert_eq!(
        invalid
            .edit_function(change(vec![readers[0].id.clone()]))
            .unwrap_err()
            .code,
        "SHARED_FUNCTION_SOURCE"
    );
    assert!(invalid.freeze().is_err());
    let approved = prepare(&doc, |builder| {
        builder.edit_function(change(readers.iter().map(|a| a.id.clone()).collect()))
    });
    let reopened = load_native(&upgrade(&approved, &opened.resources)).unwrap();
    let next = reopened.binding(id).unwrap();
    let a = next.columns.appearance(8, Default::default());
    assert_eq!((a.opacity, a.multiply[0]), (0.5, 0.5));
    assert!(Arc::ptr_eq(
        b.columns.positions.as_ref().unwrap(),
        approved
            .binding(id)
            .unwrap()
            .columns
            .positions
            .as_ref()
            .unwrap()
    ));
    let mut d = doc.builder();
    let application = format!("{id}/opacity");
    d.edit_function(FunctionEdit::IsolateColumn {
        application: application.clone(),
    })
    .unwrap();
    d.set_mesh_cell(id, edit(Ch::ScreenBlue)).unwrap();
    let detached = d.freeze().unwrap().state;
    let result = detached.binding(id).unwrap();
    assert!(result.columns.components[0].is_none());
    assert_eq!(
        result.columns.appearance(8, Default::default()).screen[2],
        0.5
    );
    assert_eq!(
        result.columns.appearance(8, Default::default()).multiply[0],
        0.
    );
    assert!(Arc::ptr_eq(
        b.columns.positions.as_ref().unwrap(),
        result.columns.positions.as_ref().unwrap()
    ));
    let mut invalid = detached.builder();
    invalid.replace_binding(b.clone()).unwrap();
    assert_eq!(
        invalid.freeze().unwrap_err().code,
        "FUNCTION_SOURCE_REQUIRED"
    );
    let saved = load_native(&upgrade(&detached, &opened.resources)).unwrap();
    assert_eq!(
        saved.function_data().unwrap(),
        detached.function_data().unwrap()
    );
    assert_eq!(saved.binding(id), Some(result));
}

#[test]
fn face_joint_insert_uses_four_original_corners_and_checks_the_final_budget() {
    use zipzi_core::{
        document::{BindingGridEdit, GridInsertion, GridOperation},
        state::ConversionLimits,
        BindingSample,
    };
    let doc = load_native(FACE).unwrap();
    let id = &doc.binding_order()[0];
    let binding = doc.binding(id).unwrap();
    let samples: Vec<_> = binding
        .axes
        .iter()
        .map(|a| GridInsertion {
            axis_id: a.id.clone(),
            sample: BindingSample {
                id: uuid::Uuid::new_v4().to_string(),
                value: 15.,
            },
        })
        .collect();
    let operation = |samples| BindingGridEdit::Edit {
        owner: id.clone(),
        operation: GridOperation::InsertSamples { samples },
    };
    let mut rejected = doc.builder();
    let limits = ConversionLimits {
        max_sample_combinations: 12,
        ..Default::default()
    };
    assert_eq!(
        rejected
            .edit_binding_grid(operation(samples.clone()), limits, &Default::default())
            .unwrap_err()
            .code,
        "AUTHORING_GRID_LIMIT"
    );
    assert!(rejected.freeze().is_err());
    let mut previous = None;
    for order in [samples.clone(), samples.into_iter().rev().collect()] {
        let mut builder = doc.builder();
        let outcome = builder
            .edit_binding_grid(operation(order), Default::default(), &Default::default())
            .unwrap();
        assert_eq!(outcome.work.sample_combinations, 16);
        let mut intersections = outcome
            .report
            .reconstructed
            .iter()
            .filter(|row| row.sources.len() == 4);
        let row = intersections.next().unwrap();
        assert!(intersections.next().is_none());
        assert!(row
            .sources
            .iter()
            .all(|(a, w)| a.owner == *id && *w == 0.25));
        let frozen = builder.freeze().unwrap().state;
        let cells = &frozen.binding(id).unwrap().columns;
        assert_eq!(cells.appearance(10, Default::default()).opacity, 0.75);
        assert_eq!(
            cells.positions(10).unwrap()[0],
            zipzi_core::Vec2::new(135.5, 31.5)
        );
        if let Some(old) = previous {
            assert_eq!(&old, cells);
        }
        previous = Some(cells.clone());
    }
}

#[test]
fn model_opacity_composes_once_in_static_and_player_frames() {
    use zipzi_core::function::*;
    let doc = load_native_with_resources(FACE).unwrap().document;
    let at = |doc: &DocumentState| {
        let mut frame = DrawableFrame::default();
        zipzi_core::evaluate_frame(doc, &PreviewValues::default(), &mut frame)
            .into_result()
            .unwrap();
        frame.drawables[0].opacity
    };
    let original = at(&doc);
    assert!(original > 0.);
    let doc = prepare(&doc, |b| {
        b.edit_function(FunctionEdit::SetProperty {
            address: PropertyAddress::State {
                key: PropertyKey::ModelOpacity,
                application: None,
                blend: None,
            },
            source: Some(FunctionValue::Constant {
                unit: Unit::Control,
                value: 0.25,
            }),
        })
    });
    assert_eq!(at(&doc), original * 0.25);
    let mut player = zipzi_animation::MotionPreview::new(&doc);
    let opacity = player.advance(0.).unwrap().model_opacity;
    let mut frame = player.evaluate_drawables().unwrap();
    assert_eq!(frame.drawables[0].opacity, original);
    zipzi_animation::apply_model_opacity(&mut frame, opacity).unwrap();
    assert_eq!(frame.drawables[0].opacity, at(&doc));
    let reset = prepare(&doc, |b| {
        b.edit_function(FunctionEdit::SetSceneScalar {
            key: PropertyKey::ModelOpacity,
            source: None,
        })
    });
    assert_eq!(at(&reset), original);
}

#[test]
fn scene_motion_and_character_properties_keep_addresses_on_reopen() {
    use zipzi_core::{
        document::MotionPoint,
        function::{FunctionEdit, FunctionValue, PropertyAddress, PropertyKey as K, Unit},
        skeleton::{Bone, BoneChannel as R},
        skeleton::{BoundChannel, Channel, NumericCurve, SkeletalMotion},
    };
    let base = load_native_with_resources(BLINK).unwrap();
    let next = || uuid::Uuid::new_v4().to_string();
    let deformer = next();
    let channel = |channel| K::Bone {
        bone: deformer.clone(),
        channel,
    };
    let id = base.document.motion_order()[0].clone();
    let mut clip = base.document.motion(&id).unwrap().clone();
    let track = next();
    let motion = clip.skeletal.get_or_insert_with(|| SkeletalMotion {
        binding_name: clip.name.clone(),
        channels: Default::default(),
    });
    std::sync::Arc::make_mut(&mut motion.channels)
        .scalars
        .push(BoundChannel {
            before_first: zipzi_contract::function::BeforeFirst::Evaluate,
            id: track.clone(),
            initial_key_id: next(),
            target: deformer.clone(),
            channel: Channel::Bone(R::ScaleX),
            curve: NumericCurve {
                initial: MotionPoint {
                    time: 0.,
                    value: 2.,
                },
                segments: Default::default(),
            },
        });
    let mut state = prepare(&base.document, |b| {
        b.create_bone(
            None,
            Bone {
                id: deformer.clone(),
                runtime_id: "Pose".into(),
                ..Default::default()
            },
        )?;
        b.replace_motion(clip.clone())?;
        b.edit_function(FunctionEdit::SetProperty {
            address: PropertyAddress::State {
                key: channel(R::Rotation),
                application: None,
                blend: None,
            },
            source: Some(FunctionValue::Constant {
                unit: Unit::Degrees,
                value: 45.,
            }),
        })
    });
    let mut resources = base.resources;
    for _ in 0..2 {
        let loaded = load_native_with_resources(&upgrade(&state, &resources)).unwrap();
        state = loaded.document;
        resources = loaded.resources;
        assert_eq!(state.motion(&id).unwrap(), &clip);
        let mut playback = zipzi_animation::MotionPreview::new(&state);
        let trace = playback
            .seek_with_trace(0., &deformer, |_, _| true)
            .unwrap();
        assert!(trace
            .contributions
            .iter()
            .any(
                |c| trace.sources[c.source].property == Some(channel(R::Rotation))
                    && c.value == Some(45.)
                    && c.weight == Some(1.)
            ));
        let mut preview = zipzi_animation::MotionEditingPreview::new(&state);
        preview.sample(Some(&id), 0.).unwrap();
        let (frame, pose) = preview.evaluate_drawables_with_pose().unwrap();
        let slot = state
            .bone_order()
            .iter()
            .position(|id| id == &deformer)
            .unwrap();
        assert_eq!(pose.locals[slot].scale_x, 2.);
        assert_eq!(pose.locals[slot].scale_y, 1.);
        let axis = frame
            .bones
            .iter()
            .find(|d| d.id == deformer)
            .unwrap()
            .x_axis;
        assert!((axis[0].abs() - std::f64::consts::SQRT_2).abs() < 1e-5);
        assert!((axis[1].abs() - std::f64::consts::SQRT_2).abs() < 1e-5);
    }
}

#[test]
fn shape_fields_keep_rotations_precise_and_address_only_one_member() {
    use zipzi_core::{
        function::{FunctionEdit, PropertyKey as K},
        skeleton::{Bone, BoneChannel as R},
        BindingAxis, BindingSample, SceneBinding, SceneTrack, ShapeSamples,
    };
    let base = load_native_with_resources(FACE).unwrap();
    let next = || uuid::Uuid::new_v4().to_string();
    let deformer = next();
    let id = next();
    let axis = next();
    let samples = [next(), next()];
    let state = prepare(&base.document, |b| {
        b.create_bone(
            None,
            Bone {
                id: deformer.clone(),
                runtime_id: "Precision".into(),
                ..Default::default()
            },
        )?;
        b.create_scene_binding(SceneBinding {
            id: id.clone(),
            axes: vec![BindingAxis {
                id: axis.clone(),
                parameter_id: base.document.parameter_order()[0].clone(),
                samples: samples
                    .iter()
                    .enumerate()
                    .map(|(i, id)| BindingSample {
                        id: id.clone(),
                        value: i as f32,
                    })
                    .collect(),
                ..Default::default()
            }],
            track: SceneTrack::Properties(ShapeSamples::uniform_bone(
                deformer.clone(),
                &[Default::default(); 2],
            )),
        })
    });
    let rotation = |channel| K::Bone {
        bone: deformer.clone(),
        channel,
    };
    let address = |i: usize| std::collections::BTreeMap::from([(axis.clone(), samples[i].clone())]);
    let write = |key, value| FunctionEdit::SetShapeScalar {
        binding: id.clone(),
        key,
        samples: address(0),
        value,
    };
    let opacity = rotation(R::Opacity);
    let x = 10.0000000000123;
    let edited = prepare(&state, |b| {
        b.edit_function_batch(vec![
            write(rotation(R::X), x),
            write(rotation(R::ReflectX), 1.),
            write(opacity.clone(), 0.25),
        ])
    });
    let saved = load_native_with_resources(&upgrade(&edited, &base.resources))
        .unwrap()
        .document;
    for doc in [&edited, &saved] {
        assert_eq!(
            doc.shape_scalar(&id, &rotation(R::X), &address(0)).unwrap(),
            x
        );
        assert_eq!(
            doc.shape_scalar(&id, &rotation(R::ReflectX), &address(0))
                .unwrap(),
            1.
        );
        assert_eq!(doc.shape_scalar(&id, &opacity, &address(0)).unwrap(), 0.25);
        assert_eq!(doc.shape_scalar(&id, &opacity, &address(1)).unwrap(), 1.);
        assert_eq!(
            doc.scene_binding(&id).unwrap().axes,
            state.scene_binding(&id).unwrap().axes
        );
    }
}

#[test]
fn face_paste_copies_detached_column_within_and_between_projects() {
    use zipzi_core::{function::*, state::PasteDestination};
    let base = load_native_with_resources(FACE).unwrap();
    let doc = base.document;
    let old = &doc.binding_order()[0];
    let mesh = &doc.mesh_order()[0];
    let detached = prepare(&doc, |b| {
        b.edit_function(FunctionEdit::IsolateColumn {
            application: format!("{old}/opacity"),
        })
    });
    let clipboard = detached
        .capture_objects(std::slice::from_ref(mesh))
        .unwrap();
    let mut other = project_json(FACE);
    other["document"]["id"] = json!(uuid::Uuid::new_v4().to_string());
    let other = load_native_with_resources(&replace_project_json(FACE, &other)).unwrap();
    for (target, resources) in [
        (&detached, &base.resources),
        (&other.document, &other.resources),
    ] {
        let mut b = target.builder();
        let pasted = b
            .paste_objects(
                &clipboard,
                &PasteDestination::Original,
                &Default::default(),
                "copy",
            )
            .unwrap();
        let result = b.freeze().unwrap().state;
        let copy = &pasted.copied_ids[mesh];
        let program = result.function_snapshot().unwrap();
        let key = PropertyKey::MeshAppearance {
            mesh: copy.clone(),
            channel: zipzi_core::document::MeshAppearanceChannel::Opacity,
        };
        let app = program.instances()[CHARACTER_INSTANCE]
            .applications
            .iter()
            .find(|a| a.target.mesh_absolute() == Some(&key))
            .unwrap();
        let (_, leaf, _) = program
            .output_source(CHARACTER_INSTANCE, &app.output_id)
            .unwrap();
        let Some(FunctionDef::Table(t)) = program.definition(leaf) else {
            panic!()
        };
        assert_eq!(t.outputs.len(), 1);
        let rejoined = prepare(&result, |b| {
            b.edit_function(FunctionEdit::RejoinColumn {
                application: app.id.clone(),
            })
        });
        assert_eq!(
            rejoined.mesh_shape_for_target(copy).unwrap().ports.0.len(),
            9
        );
        assert_eq!(rejoined.mesh_shape(old), target.mesh_shape(old));
        let changed = prepare(&result, |b| {
            b.edit_function(FunctionEdit::SetColumnScalar {
                application: app.id.clone(),
                samples: GridLayout::new(&t.axes).address(8).unwrap(),
                value: 0.5,
            })
        });
        let opened = load_native_with_resources(&upgrade(&changed, resources)).unwrap();
        let reopened = opened.document;
        let mut frame = DrawableFrame::default();
        let inputs = PreviewValues::from([
            (doc.parameter_order()[0].clone(), 15.),
            (doc.parameter_order()[1].clone(), 15.),
        ]);
        zipzi_core::evaluate_frame(&reopened, &inputs, &mut frame)
            .into_result()
            .unwrap();
        assert_eq!(frame.drawables.len(), 2);
        let deleted = delete_mesh(&reopened, copy);
        assert_eq!(deleted.mesh_order(), target.mesh_order());
        let saved = load_native(&upgrade(&deleted, &opened.resources)).unwrap();
        assert_eq!(
            saved.function_snapshot().unwrap().instances()[CHARACTER_INSTANCE].applications,
            target.function_snapshot().unwrap().instances()[CHARACTER_INSTANCE].applications
        );
        for d in frame.drawables {
            assert_eq!(d.opacity, if &d.id == copy { 0.875 } else { 0.75 });
        }
    }
}

fn paste_meshes(d: &DocumentState) -> (DocumentState, std::collections::BTreeMap<String, String>) {
    use zipzi_core::state::PasteDestination;
    let clip = d.capture_objects(d.mesh_order()).unwrap();
    let mut b = d.builder();
    let ids = b
        .paste_objects(
            &clip,
            &PasteDestination::Original,
            &Default::default(),
            "copy",
        )
        .unwrap()
        .copied_ids;
    (b.freeze().unwrap().state, ids)
}

fn shared_face(edit: impl FnOnce(&mut serde_json::Value, &str)) -> zipzi_project::LoadedProject {
    let base = load_native_with_resources(FACE).unwrap();
    let doc = base.document;
    let (pair, _) = paste_meshes(&doc);
    let bytes = upgrade(&pair, &base.resources);
    let mut wire = project_json(&bytes);
    let definitions = wire["document"]["function_graph"]["functions"]
        .as_object_mut()
        .unwrap();
    let calls = definitions.get_mut("character").unwrap()["calls"]
        .as_array_mut()
        .unwrap();
    let unused = calls[1]["function_id"].as_str().unwrap().to_owned();
    calls[1]["function_id"] = calls[0]["function_id"].clone();
    calls[1]["arguments"] = calls[0]["arguments"].clone();
    let table = calls[0]["function_id"].as_str().unwrap().to_owned();
    definitions.remove(&unused);
    edit(&mut wire["document"], &table);
    load_native_with_resources(&replace_project_json(&bytes, &wire)).unwrap()
}

#[test]
fn shared_binding_table_survives_until_the_last_mesh_detaches() {
    let project = shared_face(|_, _| {});
    let doc = &project.document;
    let [first, second] = doc.binding_order() else {
        panic!("Expected two mesh bindings");
    };
    let table = &doc.mesh_shape(first).unwrap().call.function_id;
    assert_eq!(&doc.mesh_shape(second).unwrap().call.function_id, table);
    let remaining = prepare(doc, |b| b.remove_binding(first));
    let reopened = load_native(&upgrade(&remaining, &project.resources)).unwrap();
    assert_eq!(
        &reopened.mesh_shape(second).unwrap().call.function_id,
        table
    );
    let detached = prepare(&reopened, |b| b.remove_binding(second));
    assert!(!detached
        .function_data()
        .unwrap()
        .function_graph
        .functions
        .contains_key(table));
}

#[test]
fn ordinary_write_checks_readers_added_in_the_same_draft() {
    use zipzi_contract::authoring::MeshCellEdit;
    use zipzi_core::{document::MeshAppearanceChannel as Ch, function::*, MeshCellValue};
    let d = load_native(FACE).unwrap();
    let binding = &d.binding_order()[0];
    let group = d.mesh_shape(binding).unwrap();
    let add = FunctionEdit::ApplyMeshAppearance {
        id: uuid::Uuid::new_v4().to_string(),
        mesh: d.mesh_order()[0].clone(),
        channel: Ch::ScreenRed,
        call: group.call.id.clone(),
        output: "opacity".into(),
    };
    let edit = MeshCellEdit {
        samples: GridLayout::new(&group.definition.axes)
            .sample_ids(8)
            .unwrap(),
        value: MeshCellValue::Scalar {
            channel: Ch::Opacity,
            value: 0.25,
        },
    };
    let mut b = d.builder();
    b.edit_function(add).unwrap();
    let wired = b.preview().unwrap();
    assert_eq!(
        wired
            .mesh_table_readers(binding, Some("opacity"))
            .unwrap()
            .len(),
        2
    );
    for mut draft in [wired.builder(), b] {
        let err = draft
            .set_mesh_cell(binding, edit.clone())
            .and_then(|_| draft.freeze().map(|_| ()))
            .unwrap_err();
        assert_eq!(err.code, "SHARED_FUNCTION_SOURCE");
    }
}

#[test]
fn private_port_remains_writable_on_a_shared_layout() {
    use zipzi_contract::authoring::MeshCellEdit;
    use zipzi_core::{document::MeshAppearanceChannel as Ch, function::*, MeshCellValue};
    let shared = shared_face(|_, _| {});
    let d = &shared.document;
    let first = &d.binding_order()[0];
    let second = &d.binding_order()[1];
    let split = prepare(d, |b| {
        b.edit_function(FunctionEdit::IsolateColumn {
            application: format!("{first}/opacity"),
        })
    });
    let axes = &split.binding(second).unwrap().axes;
    let readers = split.mesh_table_readers(second, Some("opacity")).unwrap();
    assert_eq!(readers.len(), 1);
    for ordinary in [false, true] {
        let changed = prepare(&split, |b| {
            if ordinary {
                b.set_mesh_cell(
                    second,
                    MeshCellEdit {
                        samples: GridLayout::new(axes).sample_ids(8).unwrap(),
                        value: MeshCellValue::Scalar {
                            channel: Ch::Opacity,
                            value: 0.25,
                        },
                    },
                )
            } else {
                b.edit_function(FunctionEdit::SetColumnScalar {
                    application: readers[0].id.clone(),
                    samples: GridLayout::new(axes).address(8).unwrap(),
                    value: 0.25,
                })
            }
        });
        let saved = load_native(&upgrade(&changed, &shared.resources)).unwrap();
        assert_eq!(
            saved.mesh_shape(first).unwrap().definition,
            saved.mesh_shape(second).unwrap().definition
        );
        assert_eq!(saved.binding(first), split.binding(first));
        assert_eq!(
            saved.binding(second).unwrap().columns.components[0]
                .as_ref()
                .unwrap()[8],
            0.25
        );
    }
}

#[test]
fn shared_insertions_through_two_bindings_use_the_original_four_corners() {
    use zipzi_core::{document::GridOperation, function::*};
    let project = shared_face(|_, _| {});
    let d = &project.document;
    // At these coordinates resampling one axis at a time rounds differently.
    let preview = PreviewValues::from([
        ("54000000-0000-0000-0000-000000000001".to_owned(), 3.),
        ("54000000-0000-0000-0000-000000000002".to_owned(), 7.),
    ]);
    let mut frame = DrawableFrame::default();
    assert!(zipzi_core::evaluate_frame(d, &preview, &mut frame).is_ok());
    let edits = d
        .binding_order()
        .iter()
        .enumerate()
        .map(|(i, binding)| FunctionEdit::EditSharedLayout {
            binding: binding.clone(),
            applications: d
                .mesh_table_readers(binding, None)
                .unwrap()
                .into_iter()
                .map(|a| a.id)
                .collect(),
            operation: GridOperation::InsertSample {
                axis_id: d.binding(binding).unwrap().axes[i].id.clone(),
                id: uuid::Uuid::new_v4().to_string(),
                value: [3., 7.][i],
            },
        })
        .collect();
    let after = prepare(d, |b| b.edit_function_batch(edits));
    for id in d.binding_order() {
        let columns = &after.binding(id).unwrap().columns;
        assert_eq!(
            columns.appearance(10, Default::default()).opacity,
            frame.drawables[0].opacity
        );
        assert_eq!(
            columns.positions(10).unwrap(),
            frame.drawables[0].positions.as_slice()
        );
    }
}

#[test]
fn shared_order_insertion_never_bakes_one_mesh_base_into_another() {
    use zipzi_core::{document::GridOperation, function::*};
    let project = shared_face(|doc, table| {
        doc["scene"]["meshes"][0]["draw_order"] = json!(2.);
        doc["scene"]["meshes"][1]["draw_order"] = json!(12.);
        doc["function_graph"]["functions"][table]["outputs"]["order"]["values"][8] = json!(20.);
    });
    let d = &project.document;
    let binding = &d.binding_order()[0];
    let insert = |value| FunctionEdit::EditSharedLayout {
        binding: binding.clone(),
        applications: d
            .mesh_table_readers(binding, None)
            .unwrap()
            .into_iter()
            .map(|a| a.id)
            .collect(),
        operation: GridOperation::InsertSample {
            axis_id: d.binding(binding).unwrap().axes[0].id.clone(),
            id: uuid::Uuid::new_v4().to_string(),
            value,
        },
    };
    // Both corners inherit the base on the negative side. The positive
    // side mixes a missing order with an explicit one at Y = 30.
    let legal = prepare(d, |b| b.edit_function(insert(-15.)));
    for id in d.binding_order() {
        assert_eq!(legal.binding(id).unwrap().columns.draw_order(9), None);
    }
    let mut b = d.builder();
    assert_eq!(
        b.edit_function(insert(15.)).unwrap_err().code,
        "FUNCTION_SOURCE_REQUIRED"
    );
    assert!(b.freeze().is_err());
}

#[test]
fn face_paste_preserves_one_table_for_two_readers_and_updates_both() {
    use zipzi_core::function::*;
    let shared = shared_face(|_, _| {});
    let d = &shared.document;
    let id = &d.binding_order()[0];
    let readers = d.mesh_table_readers(id, Some("opacity")).unwrap();
    assert_eq!(readers.len(), 2);
    let address = GridLayout::new(&d.binding(id).unwrap().axes)
        .address(8)
        .unwrap();
    let write = |binding: &str, value| FunctionEdit::SetSharedScalar {
        binding: binding.into(),
        output: "opacity".into(),
        applications: readers.iter().map(|a| a.id.clone()).collect(),
        samples: address.clone(),
        value,
    };
    let mut rejected = d.builder();
    assert_eq!(
        rejected
            .edit_function_batch(vec![write(id, 0.5), write(&d.binding_order()[1], 0.25)])
            .unwrap_err()
            .code,
        "CONFLICTING_FUNCTION_EDIT"
    );
    assert!(rejected.freeze().is_err());
    let mut mixed = d.builder();
    assert_eq!(
        mixed
            .edit_function_batch(vec![
                write(id, 0.5),
                FunctionEdit::DisconnectColumn {
                    application: readers[0].id.clone(),
                },
            ])
            .unwrap_err()
            .code,
        "CONFLICTING_FUNCTION_EDIT"
    );
    assert!(mixed.freeze().is_err());
    let edited = prepare(d, |builder| {
        builder.edit_function(FunctionEdit::SetSharedScalar {
            binding: id.clone(),
            output: "opacity".into(),
            applications: readers.into_iter().map(|a| a.id).collect(),
            samples: address,
            value: 0.5,
        })
    });
    for i in d.binding_order() {
        assert_eq!(
            edited
                .binding(i)
                .unwrap()
                .columns
                .appearance(8, Default::default())
                .opacity,
            0.5
        );
    }
    let (copy, map) = paste_meshes(&edited);
    let opened = load_native_with_resources(&upgrade(&copy, &shared.resources)).unwrap();
    let saved = opened.document;
    let copied = &map[id];
    let readers = saved.mesh_table_readers(copied, Some("opacity")).unwrap();
    assert_eq!(readers.len(), 2);
    assert!(readers.iter().all(|a| d
        .mesh(a.target.property_key().unwrap().object().unwrap())
        .is_none()));
    assert_eq!(
        saved.mesh_table_readers(id, Some("opacity")).unwrap().len(),
        2
    );

    let removed = delete_mesh(&saved, &map[&d.mesh_order()[0]]);
    let remaining = &map[&d.binding_order()[1]];
    let reopened = load_native(&upgrade(&removed, &opened.resources)).unwrap();
    let readers = reopened
        .mesh_table_readers(remaining, Some("opacity"))
        .unwrap();
    assert_eq!(readers.len(), 1);
    let changed = prepare(&reopened, |b| {
        b.edit_function(FunctionEdit::SetColumnScalar {
            application: readers[0].id.clone(),
            samples: GridLayout::new(&reopened.binding(remaining).unwrap().axes)
                .address(8)
                .unwrap(),
            value: 0.125,
        })
    });
    assert_eq!(
        changed
            .binding(remaining)
            .unwrap()
            .columns
            .appearance(8, Default::default())
            .opacity,
        0.125
    );
}

fn delete_mesh(d: &DocumentState, mesh: &str) -> DocumentState {
    use zipzi_core::document::{OrganizationDeletePolicy, OrganizationEdit};
    let mut b = d.builder();
    b.edit_organization(OrganizationEdit::Delete {
        ids: vec![mesh.into()],
        policy: OrganizationDeletePolicy::Contents,
    })
    .unwrap();
    b.freeze().unwrap().state
}
