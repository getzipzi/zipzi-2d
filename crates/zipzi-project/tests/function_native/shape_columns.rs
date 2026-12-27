use super::*;
use std::sync::Arc;
use zipzi_core::{
    document::{GridOperation, MeshAppearanceChannel},
    function::{
        FunctionEdit as Edit, GridLayout, PropertyKey as Key, CHARACTER_INSTANCE, WARP_POINTS,
    },
    skeleton::{Bone, BoneChannel as B, BoneLocal},
    Appearance, BindingAxis, BindingSample, DrawableFrame, PreviewValues, SceneBinding, SceneTrack,
    ShapeSamples, SpaceParentId, Transform, WarpShape,
};

fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}
struct Fixture {
    doc: DocumentState,
    resources: std::cell::RefCell<ResourceView>,
    warp: String,
    bone: String,
    wg: String,
    bg: String,
}
impl Fixture {
    fn new() -> Self {
        let base = load_native_with_resources(samples::FACE).unwrap();
        let (warp, bone, wg, bg) = (uuid(), uuid(), uuid(), uuid());
        let axes = || {
            base.document
                .parameter_order()
                .iter()
                .take(2)
                .map(|parameter| BindingAxis {
                    id: uuid(),
                    parameter_id: parameter.clone(),
                    samples: [-20., 0., 20.]
                        .map(|value| BindingSample { id: uuid(), value })
                        .into(),
                    ..Default::default()
                })
                .collect()
        };
        let doc = prepare(&base.document, |b| {
            let w = Transform {
                id: warp.clone(),
                runtime_id: "Parent".into(),
                ..Default::default()
            };
            let samples = ShapeSamples::warp(
                warp.clone(),
                1,
                1,
                (0..9).map(|i| {
                    let mut positions = w.warp.points.clone();
                    positions[3].x += i as f32 * 0.01;
                    (
                        WarpShape {
                            positions,
                            bezier: None,
                        },
                        Appearance {
                            opacity: 0.1 * i as f32 + 0.1,
                            ..Default::default()
                        },
                    )
                }),
            );
            b.create_transform(w)?;
            b.create_bone(
                None,
                Bone {
                    id: bone.clone(),
                    runtime_id: "Child".into(),
                    parent_id: SpaceParentId::warp(&warp),
                    ..Default::default()
                },
            )?;
            let mut mesh = base
                .document
                .mesh(&base.document.mesh_order()[0])
                .unwrap()
                .clone();
            mesh.parent_id = SpaceParentId::bone(&bone);
            b.replace_mesh(mesh)?;
            b.create_scene_binding(SceneBinding {
                id: wg.clone(),
                axes: axes(),
                track: SceneTrack::Properties(samples),
            })?;
            let poses = (0..9)
                .map(|i| BoneLocal {
                    x: 0.01 + i as f64 * 0.03,
                    y: 0.5,
                    rotation: i as f32 * 15.,
                    reflect_x: i == 2,
                    ..Default::default()
                })
                .collect::<Vec<_>>();
            b.create_scene_binding(SceneBinding {
                id: bg.clone(),
                axes: axes(),
                track: SceneTrack::Properties(ShapeSamples::uniform_bone(bone.clone(), &poses)),
            })
        });
        Self {
            doc,
            resources: base.resources.into(),
            warp,
            bone,
            wg,
            bg,
        }
    }
    fn channel(&self, channel: B) -> Key {
        Key::Bone {
            bone: self.bone.clone(),
            channel,
        }
    }
    fn reopen(&self, doc: &DocumentState) -> DocumentState {
        let loaded = load_native_with_resources(&upgrade(doc, &self.resources.borrow())).unwrap();
        let copy = loaded.document;
        self.resources.borrow_mut().extend_images(
            copy.image_resources()
                .map(|(key, _, _)| loaded.resources.image(key).unwrap().clone()),
        );
        assert_eq!(doc.function_data().unwrap(), copy.function_data().unwrap());
        copy
    }
    fn equivalent(&self, other: &DocumentState) {
        let frame = |doc: &DocumentState, x, y| {
            let mut f = DrawableFrame::default();
            let inputs = PreviewValues::from([
                (doc.parameter_order()[0].clone(), x),
                (doc.parameter_order()[1].clone(), y),
            ]);
            zipzi_core::evaluate_frame(doc, &inputs, &mut f)
                .into_result()
                .unwrap();
            f
        };
        for x in [-30., -20., -12., 0., 7., 20., 30.] {
            for y in [-30., -20., 0., 16., 20., 30.] {
                let a = frame(&self.doc, x, y);
                let b = frame(other, x, y);
                assert_eq!(a.bones, b.bones, "bones {x} {y}");
                assert_eq!(a.deformers, b.deformers, "warps {x} {y}");
                assert_eq!(a.drawables, b.drawables, "mesh {x} {y}");
            }
        }
    }
}
fn edit(doc: &DocumentState, edits: Vec<Edit>) -> DocumentState {
    prepare(doc, |b| b.edit_function_batch(edits))
}
fn expand(doc: &DocumentState, binding: &str, application: Option<&str>) -> DocumentState {
    let group = doc.property_table(binding).unwrap();
    let readers = doc
        .table_readers(binding, None)
        .unwrap()
        .into_iter()
        .map(|a| a.id)
        .collect::<Vec<_>>();
    edit(
        doc,
        group
            .definition
            .axes
            .iter()
            .map(|a| {
                let operation = GridOperation::InsertSample {
                    axis_id: a.id.clone(),
                    id: uuid(),
                    value: 10.,
                };
                match application {
                    Some(app) => Edit::EditColumnLayout {
                        application: app.into(),
                        operation,
                    },
                    None => Edit::EditSharedLayout {
                        binding: binding.into(),
                        applications: readers.clone(),
                        operation,
                    },
                }
            })
            .collect(),
    )
}

#[test]
fn mixed_columns_are_independent_and_rejoin_only_matching_layouts() {
    let f = Fixture::new();
    let opacity = Key::WarpAppearance {
        deformer: f.warp.clone(),
        channel: MeshAppearanceChannel::Opacity,
    };
    let x = format!("{}/{}", f.bg, B::X.port());
    let alpha = format!("{}/opacity", f.wg);
    let shared = expand(&f.doc, &f.bg, None);
    assert_eq!(shared.scene_binding(&f.bg).unwrap().track.len(), 16);
    for field in [B::X, B::Y] {
        assert_eq!(
            shared
                .scene_binding(&f.bg)
                .unwrap()
                .track
                .properties()
                .unwrap()
                .column(field.port())
                .unwrap()
                .cells(),
            16
        );
    }
    let split = edit(
        &f.doc,
        [&alpha, &x]
            .map(|app| Edit::IsolateColumn {
                application: app.clone(),
            })
            .into(),
    );
    f.equivalent(&split);
    let before = f.doc.function_data().unwrap().function_graph;
    let after = split.function_data().unwrap().function_graph;
    let previous = &before.instances[CHARACTER_INSTANCE].applications;
    assert_eq!(
        &after.instances[CHARACTER_INSTANCE].applications[..previous.len()],
        previous
    );
    let split = f.reopen(&split);
    f.equivalent(&split);
    let joined = edit(
        &split,
        [&alpha, &x]
            .map(|app| Edit::RejoinColumn {
                application: app.clone(),
                binding: None,
            })
            .into(),
    );
    f.equivalent(&f.reopen(&joined));
    assert_eq!(joined.scene_binding_ids(&f.bone), [f.bg.clone()]);
    assert_eq!(joined.scene_binding_ids(&f.warp), [f.wg.clone()]);
    let a = &split.binding_for_property(&opacity).unwrap().id;
    let b = &split.binding_for_property(&f.channel(B::X)).unwrap().id;
    let changed = expand(&split, a, Some(&alpha));
    let changed = expand(&changed, b, Some(&x));
    for id in [a, b] {
        assert_eq!(changed.scene_binding(id).unwrap().track.len(), 16);
    }
    for id in [&f.bg, &f.wg] {
        let old = f.doc.scene_binding(id).unwrap();
        let group = changed.scene_binding(id).unwrap();
        assert_eq!(group.track.len(), 9);
        assert_eq!(group.axes, old.axes);
    }
    let points = |d: &DocumentState| {
        d.warp_binding(&f.warp)
            .unwrap()
            .track
            .properties()
            .unwrap()
            .lattices()
            .unwrap()[0]
            .clone()
    };
    assert!(Arc::ptr_eq(&points(&split), &points(&changed)));
    let changed = f.reopen(&changed);
    let mut draft = changed.builder();
    let error = draft
        .edit_function(Edit::RejoinColumn {
            application: x,
            binding: Some(f.bg.clone()),
        })
        .unwrap_err();
    assert_eq!(error.code, "INCOMPATIBLE_COLUMN_LAYOUT");
    assert!(draft.freeze().is_err());
}

#[test]
fn uniform_scale_requires_all_readers_then_one_axis_can_be_isolated() {
    let f = Fixture::new();
    let output = B::ScaleX.port();
    let readers = f
        .doc
        .table_readers(&f.bg, Some(output))
        .unwrap()
        .into_iter()
        .map(|a| a.id)
        .collect::<Vec<_>>();
    assert_eq!(readers.len(), 2);
    let address = GridLayout::new(&f.doc.scene_binding(&f.bg).unwrap().axes)
        .address(3)
        .unwrap();
    let shared = |applications| Edit::SetSharedScalar {
        binding: f.bg.clone(),
        output: output.into(),
        applications,
        samples: address.clone(),
        value: -1.5,
    };
    let one = Edit::SetShapeScalar {
        binding: f.bg.clone(),
        key: f.channel(B::ScaleY),
        samples: address.clone(),
        value: 2.,
    };
    for attempt in [one, shared(readers[0..1].to_vec())] {
        assert_eq!(
            f.doc.builder().edit_function(attempt).unwrap_err().code,
            "SHARED_FUNCTION_SOURCE"
        );
    }
    let updated = edit(&f.doc, vec![shared(readers)]);
    let value = |doc: &DocumentState, channel| {
        let key = f.channel(channel);
        let binding = doc.binding_for_property(&key).unwrap();
        let samples = GridLayout::new(&binding.axes).address(3).unwrap();
        doc.shape_scalar(&binding.id, &key, &samples).unwrap()
    };
    for ch in [B::ScaleX, B::ScaleY] {
        assert_eq!(value(&updated, ch), -1.5);
    }
    let y = format!("{}/{}", f.bg, B::ScaleY.port());
    let independent = edit(
        &updated,
        vec![
            Edit::IsolateColumn {
                application: y.clone(),
            },
            Edit::SetColumnScalar {
                application: y.clone(),
                samples: address,
                value: 2.,
            },
        ],
    );
    let independent = f.reopen(&independent);
    assert_eq!(value(&independent, B::ScaleX), -1.5);
    assert_eq!(value(&independent, B::ScaleY), 2.);
    let rejoined = f.reopen(&edit(
        &independent,
        vec![Edit::RejoinColumn {
            application: y.clone(),
            binding: Some(f.bg.clone()),
        }],
    ));
    assert_eq!(value(&rejoined, B::ScaleX), -1.5);
    assert_eq!(value(&rejoined, B::ScaleY), 2.);
    let disconnected = f.reopen(&edit(
        &rejoined,
        vec![Edit::DisconnectColumn { application: y }],
    ));
    assert_eq!(value(&disconnected, B::ScaleX), -1.5);
    assert!(disconnected
        .binding_for_property(&f.channel(B::ScaleY))
        .is_none());
}

#[test]
fn last_column_leaves_a_live_domain_and_geometry_is_addressable_after_reopen() {
    let f = Fixture::new();
    let edits = f
        .doc
        .property_table(&f.wg)
        .unwrap()
        .ports
        .0
        .keys()
        .map(|port| Edit::IsolateColumn {
            application: format!("{}/{}", f.wg, port),
        })
        .collect();
    let split = f.reopen(&edit(&f.doc, edits));
    f.equivalent(&split);
    let retained = split.property_table(&f.wg).unwrap();
    assert!(retained.ports.0.is_empty());
    assert!(retained.definition.outputs.is_empty());
    let lattice = split.warp_binding(&f.warp).unwrap();
    assert_ne!(lattice.id, f.wg);
    let app = format!("{}/{}", f.wg, WARP_POINTS);
    let joined = edit(
        &split,
        vec![Edit::RejoinColumn {
            application: app.clone(),
            binding: Some(f.wg.clone()),
        }],
    );
    f.equivalent(&f.reopen(&joined));
    let disconnected = edit(&split, vec![Edit::DisconnectColumn { application: app }]);
    assert!(disconnected.warp_binding(&f.warp).is_none());
    assert_eq!(disconnected.scene_binding_ids(&f.warp).len(), 8);
    assert!(disconnected.property_table(&lattice.id).is_none());
    let definition = &split.property_table(&lattice.id).unwrap().call.function_id;
    assert!(disconnected.function_definition(definition).is_none());
    assert!(joined.function_definition(definition).is_none());
    f.reopen(&disconnected);
}

#[test]
fn selected_columns_inherit_setup_and_only_allocate_the_requested_dimensions() {
    use zipzi_core::{document::BindingGridEdit as Grid, BindingAxisEditing};
    let f = Fixture::new();
    let bone = uuid();
    let warp = uuid();
    let groups = [uuid(), uuid(), uuid(), uuid()];
    let p = [uuid(), uuid(), uuid(), uuid(), uuid()];
    let key = |channel| Key::Bone {
        bone: bone.clone(),
        channel,
    };
    let alpha = Key::WarpAppearance {
        deformer: warp.clone(),
        channel: MeshAppearanceChannel::Opacity,
    };
    let x = 0.123456789012345;
    let doc = prepare(&f.doc, |b| {
        for (i, id) in p.iter().enumerate() {
            let mut parameter = f
                .doc
                .parameter(&f.doc.parameter_order()[0])
                .unwrap()
                .clone();
            parameter.id = id.clone();
            parameter.runtime_id = format!("Input{i}");
            b.create_parameter(parameter)?;
        }
        b.create_transform(Transform {
            id: warp.clone(),
            runtime_id: "Tint".into(),
            appearance: Appearance {
                opacity: 0.32,
                ..Default::default()
            },
            ..Default::default()
        })?;
        b.create_bone(
            None,
            Bone {
                id: bone.clone(),
                runtime_id: "Arm".into(),
                setup: BoneLocal {
                    x,
                    ..Default::default()
                },
                ..Default::default()
            },
        )?;
        for (id, properties, inputs) in [
            (&groups[0], vec![key(B::X), key(B::Y)], &p[..2]),
            (&groups[1], vec![key(B::Rotation)], &p[2..4]),
            (&groups[2], vec![key(B::ScaleX), key(B::ScaleY)], &p[4..]),
            (&groups[3], vec![alpha.clone()], &p[4..]),
        ] {
            b.edit_binding_grid(
                Grid::CreateProperties {
                    id: id.clone(),
                    properties,
                },
                Default::default(),
                &Default::default(),
            )?;
            for param in inputs {
                let axis = BindingAxis::new(param, vec![-10., 0., 10.]);
                b.edit_binding_grid(
                    Grid::Edit {
                        owner: id.clone(),
                        operation: GridOperation::AddAxis { axis },
                    },
                    Default::default(),
                    &Default::default(),
                )?;
            }
        }
        Ok(())
    });
    let saved = f.reopen(&doc);
    assert_eq!(
        saved
            .bindings_for_scene(&bone)
            .map(|b| b.track.len())
            .sum::<usize>(),
        21
    );
    let v = |key: Key| {
        let group = saved.binding_for_property(&key).unwrap();
        let addr = GridLayout::new(&group.axes).address(0).unwrap();
        saved.shape_scalar(&group.id, &key, &addr).unwrap()
    };
    assert_eq!(v(key(B::X)), x);
    assert_eq!(v(alpha), f64::from(0.32f32));
    assert!(saved.warp_binding(&warp).is_none());
    assert_eq!(
        saved
            .property_table(&groups[3])
            .unwrap()
            .definition
            .outputs
            .len(),
        1
    );
    for properties in [
        vec![],
        vec![key(B::Opacity), key(B::Opacity)],
        vec![key(B::Rotation)],
        vec![key(B::Opacity), f.channel(B::X)],
    ] {
        assert!(saved
            .builder()
            .edit_binding_grid(
                Grid::CreateProperties {
                    id: uuid(),
                    properties
                },
                Default::default(),
                &Default::default()
            )
            .is_err());
    }
}

#[test]
fn isolated_scene_group_accepts_a_typed_write_in_the_same_draft() {
    let f = Fixture::new();
    let key = f.channel(B::Y);
    let application = format!("{}/{}", f.bg, B::Y.port());
    let next = prepare(&f.doc, |b| {
        b.edit_function(Edit::IsolateColumn {
            application: application.clone(),
        })?;
        let split = b.preview()?;
        let grid = split.binding_for_property(&key).unwrap();
        assert_ne!(grid.id, f.bg);
        let samples = GridLayout::new(&grid.axes).sample_ids(4).unwrap();
        b.set_scene_keyform(
            &grid.id,
            zipzi_core::SceneKeyform::Property {
                key: key.clone(),
                samples,
                value: zipzi_core::ShapeValue::Coordinate {
                    value: 0.123456789123,
                },
            },
        )
    });
    let reopened = f.reopen(&next);
    let grid = reopened.binding_for_property(&key).unwrap();
    let samples = GridLayout::new(&grid.axes).address(4).unwrap();
    assert_eq!(
        reopened.shape_scalar(&grid.id, &key, &samples).unwrap(),
        0.123456789123
    );
    assert!(reopened
        .table_readers(&grid.id, None)
        .unwrap()
        .iter()
        .any(|a| a.id == application));
    let program = reopened.function_program().unwrap();
    let sources = reopened
        .function_sources_for(&f.bone, Some(zipzi_core::skeleton::Channel::Bone(B::Y)))
        .unwrap();
    let writer = sources.iter().find(|s| s.record == application).unwrap();
    assert_eq!(writer.binding.as_deref(), Some(grid.id.as_str()));
    assert_eq!(writer.property.as_ref(), Some(&key));
    assert!(writer.definition.is_some() && writer.port.is_some() && !writer.path.is_empty());
    assert!(!program.shared_columns().contains(&key));
    for ch in [B::ScaleX, B::ScaleY] {
        assert!(program.shared_columns().contains(&f.channel(ch)));
    }
}

#[test]
fn ordinary_axis_edits_resample_a_local_uniform_output_once() {
    use zipzi_core::document::BindingGridEdit;
    let f = Fixture::new();
    let split = edit(
        &f.doc,
        vec![Edit::IsolateColumn {
            application: format!("{}/x", f.bg),
        }],
    );
    let axis_id = split.scene_binding(&f.bg).unwrap().axes[0].id.clone();
    let next = prepare(&split, |b| {
        b.edit_binding_grid(
            BindingGridEdit::Edit {
                owner: f.bg.clone(),
                operation: GridOperation::InsertSample {
                    axis_id,
                    id: uuid(),
                    value: 10.,
                },
            },
            Default::default(),
            &Default::default(),
        )
        .map(|_| ())
    });
    let next = f.reopen(&next);
    let samples = next
        .scene_binding(&f.bg)
        .unwrap()
        .track
        .properties()
        .unwrap();
    assert_eq!(samples.column(B::ScaleX.port()).unwrap().cells(), 12);
    assert_eq!(
        samples.ports[B::ScaleX.port()],
        samples.ports[B::ScaleY.port()]
    );
    assert_eq!(
        next.binding_for_property(&f.channel(B::X))
            .unwrap()
            .track
            .len(),
        9
    );
}

#[test]
fn nested_groups_keep_their_input_mapping_and_application_identity() {
    let f = Fixture::new();
    let nested = edit(
        &f.doc,
        vec![Edit::ExtractShapes {
            definition: "poses".into(),
            name: "Poses".into(),
            call: "head".into(),
            bindings: vec![f.bg.clone(), f.wg.clone()],
        }],
    );
    f.equivalent(&nested);
    let application = format!("{}/x", f.bg);
    let split = f.reopen(&edit(
        &nested,
        vec![Edit::IsolateColumn {
            application: application.clone(),
        }],
    ));
    f.equivalent(&split);
    let key = f.channel(B::X);
    let binding = split.binding_for_property(&key).unwrap();
    let sources = split.function_sources(&f.bone).unwrap();
    let x = sources.iter().find(|s| s.record == application).unwrap();
    assert_eq!(x.path.len(), 2);
    assert_eq!(x.binding.as_ref(), Some(&binding.id));
    let samples = GridLayout::new(&binding.axes).address(4).unwrap();
    let written = f.reopen(&edit(
        &split,
        vec![Edit::SetShapeScalar {
            binding: binding.id.clone(),
            key: key.clone(),
            samples: samples.clone(),
            value: 0.123456789,
        }],
    ));
    assert_eq!(
        written.shape_scalar(&binding.id, &key, &samples).unwrap(),
        0.123456789
    );
    let together = f.reopen(&edit(
        &split,
        vec![Edit::RejoinColumn {
            application: application.clone(),
            binding: Some(f.bg.clone()),
        }],
    ));
    f.equivalent(&together);
    assert_eq!(together.scene_binding_ids(&f.bone), [f.bg.clone()]);
    let mut draft = nested.builder();
    let result = draft.edit_function(Edit::SetArgument {
        owner: CHARACTER_INSTANCE.into(),
        call: "head".into(),
        argument: zipzi_core::function::FunctionArgument {
            port: f.doc.parameter_order()[0].clone(),
            value: zipzi_core::function::FunctionValue::Constant {
                value: 0.,
                unit: zipzi_core::function::Unit::Control,
            },
        },
    });
    assert_eq!(result.unwrap_err().code, "INVALID_GRID_INPUT");
    assert!(draft.freeze().is_err());
}

#[test]
fn remapping_a_nested_input_updates_both_projections_without_replacing_samples() {
    use zipzi_core::function::{FunctionArgument, FunctionValue};
    let f = Fixture::new();
    let x = &f.doc.parameter_order()[0];
    let y = &f.doc.parameter_order()[1];
    let z = uuid();
    let base = prepare(&f.doc, |b| {
        let mut p = f.doc.parameter(x).unwrap().clone();
        p.id = z.clone();
        p.runtime_id = "SecondaryDrive".into();
        b.create_parameter(p)
    });
    let nested = edit(
        &base,
        vec![Edit::ExtractShapes {
            definition: "poses".into(),
            name: "Poses".into(),
            call: "head".into(),
            bindings: vec![f.bg.clone(), f.wg.clone()],
        }],
    );
    let remap = Edit::SetArgument {
        owner: CHARACTER_INSTANCE.into(),
        call: "head".into(),
        argument: FunctionArgument {
            port: x.clone(),
            value: FunctionValue::Input { input: z.clone() },
        },
    };
    for locked in [&f.bone, &f.warp, &f.bg, &f.wg, x, &z] {
        let mut editor = nested.editor_state().clone();
        editor.objects.entry(locked.clone()).or_default().locked = true;
        let guarded = prepare(&nested, |b| b.set_editor_state(editor));
        let mut draft = guarded.builder();
        assert_eq!(
            draft.edit_function(remap.clone()).unwrap_err().code,
            "OBJECT_LOCKED",
            "{locked}"
        );
        assert!(draft.freeze().is_err());
    }
    let after = edit(&nested, vec![remap]);
    for doc in [&after, &f.reopen(&after)] {
        for id in [&f.bg, &f.wg] {
            let old = nested.scene_binding(id).unwrap();
            let changed = doc.scene_binding(id).unwrap();
            assert_eq!(changed.axes[0].parameter_id, z);
            assert_eq!(changed.axes[0].id, old.axes[0].id);
            assert_eq!(changed.axes[0].samples, old.axes[0].samples);
            assert_eq!(changed.axes[1], old.axes[1]);
            assert_eq!(changed.track, old.track);
        }
        let frame = |d: &DocumentState, a, b| {
            let mut output = DrawableFrame::default();
            let inputs = PreviewValues::from([(x.clone(), a), (y.clone(), 7.), (z.clone(), b)]);
            zipzi_core::evaluate_frame(d, &inputs, &mut output)
                .into_result()
                .unwrap();
            output
        };
        for drive in [-30., -20., -9., 0., 12., 20., 30.] {
            let expected = frame(&nested, drive, 0.);
            let actual = frame(doc, 0., drive);
            assert_eq!(actual.bones, expected.bones);
            assert_eq!(actual.deformers, expected.deformers);
        }
    }
}

#[test]
fn copy_mixed_groups_retains_connections_and_renews_every_owned_sample() {
    use zipzi_core::state::PasteDestination;
    let f = Fixture::new();
    let split = edit(
        &f.doc,
        vec![
            Edit::IsolateColumn {
                application: format!("{}/x", f.bg),
            },
            Edit::IsolateColumn {
                application: format!("{}/opacity", f.wg),
            },
        ],
    );
    let clip = split
        .capture_objects(&[f.warp.clone(), f.bone.clone()])
        .unwrap();
    let mut candidate = split.builder();
    let ids = candidate
        .paste_objects(
            &clip,
            &PasteDestination::Original,
            &Default::default(),
            "copy",
        )
        .unwrap()
        .copied_ids;
    let pasted = f.reopen(&candidate.freeze().unwrap().state);
    let bone = &ids[&f.bone];
    let warp = &ids[&f.warp];
    assert_eq!(
        pasted.bone(bone).unwrap().parent_id,
        SpaceParentId::warp(warp)
    );
    for old in [&f.bone, &f.warp] {
        let new = &ids[old];
        assert_eq!(pasted.scene_binding_ids(new).len(), 2);
        for b in split.bindings_for_scene(old) {
            let copied = pasted.scene_binding(&ids[&b.id]).unwrap();
            assert_eq!(copied.target_id(), new);
            assert_eq!(
                b.track.properties().unwrap().ports,
                copied.track.properties().unwrap().ports
            );
            assert_eq!(
                b.track.properties().unwrap().outputs,
                copied.track.properties().unwrap().outputs
            );
            for (a, c) in b.axes.iter().zip(&copied.axes) {
                assert_ne!(a.id, c.id);
                assert_eq!(a.keys, c.keys);
                assert_eq!(a.parameter_id, c.parameter_id);
                for (source, dest) in a.samples.iter().zip(&c.samples) {
                    assert_ne!(source.id, dest.id);
                }
            }
        }
    }
}

#[test]
fn removing_an_independent_table_releases_only_its_own_application() {
    let f = Fixture::new();
    let app = format!("{}/x", f.bg);
    let split = edit(
        &f.doc,
        vec![Edit::IsolateColumn {
            application: app.clone(),
        }],
    );
    let owner = split
        .binding_for_property(&f.channel(B::X))
        .unwrap()
        .id
        .clone();
    let next = prepare(&split, |b| {
        b.edit_binding_grid(
            zipzi_core::document::BindingGridEdit::Delete {
                owner: owner.clone(),
            },
            Default::default(),
            &Default::default(),
        )
        .map(|_| ())
    });
    let next = f.reopen(&next);
    assert!(next.scene_binding(&owner).is_none());
    let definition = &split.property_table(&owner).unwrap().call.function_id;
    assert!(next.function_definition(definition).is_none());
    assert!(next.binding_for_property(&f.channel(B::X)).is_none());
    assert_eq!(
        next.binding_for_property(&f.channel(B::Y)).unwrap().id,
        f.bg
    );
    assert!(!next
        .function_sources(&f.bone)
        .unwrap()
        .iter()
        .any(|s| s.record == app));
}
