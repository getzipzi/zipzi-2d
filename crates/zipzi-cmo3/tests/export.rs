mod common;
use common::*;
use zipzi_cmo3::*;
use zipzi_core::{state::*, types::*};

fn encode(doc: &DocumentState, png: &[u8], key: i32) -> Cmo3Artifact {
    encode_cmo3(
        doc,
        &|_: &AssetRecord| Ok(png.to_vec()),
        &Cmo3Options {
            obfuscation_key: key,
            model_name: "模型".repeat(100),
            ..Default::default()
        },
    )
    .unwrap()
}
fn field<'a, 'input>(node: roxmltree::Node<'a, 'input>, name: &str) -> roxmltree::Node<'a, 'input> {
    node.children()
        .find(|n| n.attribute("xs.n") == Some(name))
        .unwrap()
}

#[test]
fn combined_parameter_pairs_roundtrip_in_palette_order() {
    use zipzi_core::document::{
        CdiCombinedSet, CdiParameterEntry, CdiParameterRef, DisplayInfo, ReferenceEntry,
        ReferenceEntryAllocation,
    };
    let (doc, png) = fixture();
    let x = "00000000-0000-4000-8000-000000000006";
    let y = "00000000-0000-4000-8000-000000000007";
    let pair = |ids: [&str; 2]| CdiCombinedSet {
        id: uuid::Uuid::new_v4().to_string(),
        members: ids
            .into_iter()
            .map(|id| {
                ReferenceEntry::new(CdiParameterRef::Resolved {
                    parameter_id: id.into(),
                })
            })
            .collect(),
    };
    let linked = prepare(&doc, |builder| {
        for (id, name) in [(x, "ParamPairX"), (y, "ParamPairY")] {
            builder.create_parameter(Parameter {
                id: id.into(),
                runtime_id: name.into(),
                name: name.into(),
                ..Default::default()
            })?;
        }
        builder.replace_display_info(DisplayInfo {
            parameters: Some(
                [y, x, PARAM]
                    .into_iter()
                    .map(|id| CdiParameterEntry::Resolved {
                        parameter_id: id.into(),
                        group_id: None,
                        extensions: Default::default(),
                    })
                    .collect(),
            ),
            combined_parameters: Some(vec![pair([y, x])]),
            ..Default::default()
        })
    });
    let artifact = encode(&linked, &png, 0);
    assert!(!artifact.report.has_loss(), "{:?}", artifact.report);
    let reopened = import_model(&artifact.bytes).unwrap().document;
    let pairs = reopened
        .display_info()
        .combined_parameters
        .as_ref()
        .unwrap();
    assert_eq!(pairs.len(), 1);
    let ids: Vec<_> = pairs[0]
        .members
        .iter()
        .map(|entry| match &entry.target {
            CdiParameterRef::Resolved { parameter_id } => parameter_id.as_str(),
            _ => panic!("expected a resolved palette link"),
        })
        .collect();
    assert_eq!(ids, [y, x]);

    let mut display = linked.display_info().clone();
    display.combined_parameters = Some(vec![pair([y, PARAM])]);
    let invalid = prepare(&linked, |builder| builder.replace_display_info(display));
    assert!(inspect_export(&invalid)
        .unwrap()
        .diagnostics
        .iter()
        .any(|issue| { issue.code == "CDI_COMBINED_PARAMETERS" }));
}

#[test]
fn strict_export_reports_a_skin_with_no_bones() {
    let doc = DocumentState::new(uuid::Uuid::new_v4().to_string(), Default::default()).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let doc = prepare(&doc, |builder| {
        builder.create_skin(zipzi_core::skeleton::Skin {
            id: id.clone(),
            name: "Wardrobe".into(),
            entries: vec![],
        })
    });
    let report = inspect_export(&doc).unwrap();
    assert!(report
        .diagnostics
        .iter()
        .any(|item| item.code == "SKELETAL_SKIN_NOT_REPRESENTABLE" && item.object_id == id));
    assert!(matches!(
        encode_cmo3(
            &doc,
            &|_: &AssetRecord| unreachable!(),
            &Cmo3Options::default()
        ),
        Err(Cmo3Error::Unsupported(_))
    ));
}

#[test]
fn cursor_preview_roundtrips_native_entries_and_explicit_clear() {
    use zipzi_core::document::{CursorPreviewAxis as Axis, CursorPreviewBinding};
    let (doc, png) = fixture();
    let default_parameter = "00000000-0000-4000-8000-000000000006";
    let doc = prepare(&doc, |builder| {
        builder.create_parameter(Parameter {
            id: default_parameter.into(),
            runtime_id: "ParamAngleX".into(),
            name: "Head X".into(),
            ..Default::default()
        })
    });
    assert!(import_model(&encode(&doc, &png, 0).bytes)
        .unwrap()
        .document
        .editor_state()
        .cursor_preview_bindings
        .is_none());
    let mappings: [std::collections::BTreeMap<String, CursorPreviewBinding>; 2] = [
        Default::default(),
        [
            (
                PARAM.into(),
                CursorPreviewBinding {
                    axis: Axis::RightY,
                    influence_percent: 57.125,
                    reversed: true,
                },
            ),
            (
                default_parameter.into(),
                CursorPreviewBinding {
                    axis: Axis::Disabled,
                    influence_percent: 65.,
                    reversed: true,
                },
            ),
        ]
        .into(),
    ];
    for bindings in mappings {
        let mut state = doc.editor_state().clone();
        state.cursor_preview_bindings = Some(bindings.clone());
        let customized = prepare(&doc, |builder| builder.replace_editor_state(state));
        let artifact = encode(&customized, &png, 0);
        assert!(!artifact.report.has_loss());
        let imported = import_model(&artifact.bytes).unwrap();
        assert_eq!(
            imported.document.editor_state().cursor_preview_bindings,
            Some(bindings)
        );
    }
    let mut state = doc.editor_state().clone();
    state.cursor_preview_bindings = Some(
        [(
            PARAM.into(),
            CursorPreviewBinding {
                axis: Axis::RightX,
                influence_percent: 57.12500001,
                reversed: false,
            },
        )]
        .into(),
    );
    let precise = prepare(&doc, |builder| builder.replace_editor_state(state));
    let report = inspect_export(&precise).unwrap();
    assert!(report
        .diagnostics
        .iter()
        .any(|item| item.code == "CURSOR_PREVIEW_PRECISION"));
    assert!(matches!(
        encode_cmo3(
            &precise,
            &|_: &AssetRecord| panic!("loss must be reported before texture reads"),
            &Cmo3Options::default(),
        ),
        Err(Cmo3Error::Unsupported(_))
    ));
    let rounded = encode_cmo3(
        &precise,
        &|_: &AssetRecord| Ok(png.clone()),
        &Cmo3Options {
            loss_policy: LossPolicy::Allow,
            ..Default::default()
        },
    )
    .unwrap();
    let imported = import_model(&rounded.bytes).unwrap();
    assert_eq!(
        imported
            .document
            .editor_state()
            .cursor_preview_bindings
            .as_ref()
            .unwrap()[PARAM]
            .influence_percent,
        57.125
    );
}

#[test]
fn runtime_model_name_maps_to_native_label_but_unknown_metadata_stays_strict() {
    let (mut doc, png) = fixture();
    let mut settings = doc.model3_settings().clone();
    settings
        .extensions
        .insert("Name".into(), serde_json::json!("Original label"));
    doc = prepare(&doc, |builder| {
        builder.set_model3_settings(settings.clone())
    });
    for explicit in [None, Some("Chosen label")] {
        let mut options = Cmo3Options::default();
        if let Some(name) = explicit {
            options.model_name = name.into();
        }
        let artifact = encode_cmo3(&doc, &|_: &AssetRecord| Ok(png.clone()), &options).unwrap();
        assert!(!artifact.report.has_loss());
        let imported = import_model(&artifact.bytes).unwrap();
        let expected = serde_json::json!(explicit.unwrap_or("Original label"));
        assert_eq!(
            imported.document.model3_settings().extensions.get("Name"),
            Some(&expected)
        );
        let resolved = resolve_images(&imported);
        let reexported = encode_cmo3(
            &resolved,
            &|asset: &AssetRecord| {
                let AssetContent::Unresolved { source } =
                    &imported.document.asset(&asset.id).unwrap().content
                else {
                    panic!("imported image source missing")
                };
                Ok(imported.images[source].clone())
            },
            &Cmo3Options::default(),
        )
        .unwrap();
        let reopened = import_model(&reexported.bytes).unwrap();
        assert_eq!(
            reopened.document.model3_settings().extensions.get("Name"),
            Some(&expected)
        );
        let entries = archive(&artifact.bytes);
        let xml = String::from_utf8(
            entries
                .iter()
                .find(|e| e.0 == "main.xml")
                .unwrap()
                .3
                .clone(),
        )
        .unwrap();
        let parsed = roxmltree::Document::parse(&xml).unwrap();
        let model = parsed
            .descendants()
            .find(|n| n.has_tag_name("CModelSource") && n.attribute("xs.ref").is_none())
            .unwrap();
        assert_eq!(
            field(model, "name").text(),
            Some(explicit.unwrap_or("Original label"))
        );
    }
    settings
        .extensions
        .insert("Unknown".into(), serde_json::json!(true));
    doc = prepare(&doc, |builder| builder.set_model3_settings(settings));
    assert!(matches!(
        encode_cmo3(
            &doc,
            &|_: &AssetRecord| panic!("metadata rejection must precede image I/O"),
            &Cmo3Options::default()
        ),
        Err(Cmo3Error::Unsupported(_))
    ));
}

fn exported_origin(xml: &roxmltree::Document<'_>) -> Vec2 {
    let info = xml
        .descendants()
        .find(|n| n.tag_name().name() == "CModelInfo")
        .unwrap();
    let origin = field(info, "originInPixels");
    Vec2::new(
        field(origin, "x").text().unwrap().parse().unwrap(),
        field(origin, "y").text().unwrap().parse().unwrap(),
    )
}

fn assert_translated_positions(
    xml: &roxmltree::Document<'_>,
    node: roxmltree::Node<'_, '_>,
    expected: &[f32],
) {
    let origin = exported_origin(xml);
    let actual: Vec<f32> = node
        .text()
        .unwrap()
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    assert_eq!(actual.len(), expected.len());
    for (i, (&actual, &source)) in actual.iter().zip(expected).enumerate() {
        let expected = if i % 2 == 0 {
            origin.x + source
        } else {
            origin.y - source
        };
        assert!((actual - expected).abs() < 0.0001, "{actual} vs {expected}");
    }
}

#[test]
fn self_contained_graph_and_signed_xor_keys() {
    let (d, png) = fixture();
    let original = d.clone();
    let revision = d.content_id();
    for key in [0, 0x4b617361, -1, i32::MIN + 91] {
        let artifact = encode(&d, &png, key);
        assert!(!artifact.report.has_loss());
        let entries = archive(&artifact.bytes);
        let (_, tag, compression, xml) = entries.last().unwrap();
        assert_eq!(tag, "main_xml");
        assert_eq!(*compression, 33);
        assert!(entries
            .iter()
            .take(entries.len() - 1)
            .all(|e| e.2 == 16 && e.1.is_empty()));
        assert!(entries.iter().any(|e| e.3 == png));
        let text = std::str::from_utf8(xml).unwrap();
        let xml = roxmltree::Document::parse(text).unwrap();
        assert_eq!(
            xml.root_element().attribute("fileFormatVersion"),
            Some("503000000")
        );
        let ids: std::collections::HashMap<_, _> = xml
            .descendants()
            .filter_map(|n| n.attribute("xs.id").map(|id| (id, n)))
            .collect();
        for node in xml.descendants() {
            if let Some(id) = node.attribute("xs.ref") {
                assert_eq!(ids[id].tag_name(), node.tag_name());
            }
            if let Some(count) = node.attribute("count") {
                let expected = count.parse::<usize>().unwrap();
                let actual = if node.tag_name().name().ends_with("-array") {
                    node.text().unwrap_or("").split_whitespace().count()
                } else {
                    node.children().filter(|n| n.is_element()).count()
                };
                assert_eq!(expected, actual);
            }
            if node.tag_name().name() == "file" {
                if let Some(path) = node.attribute("path") {
                    assert!(entries.iter().any(|e| e.0 == path));
                }
            }
        }
        let mesh = xml
            .descendants()
            .find(|n| n.tag_name().name() == "CArtMeshSource" && n.has_attribute("xs.id"))
            .unwrap();
        assert_eq!(field(mesh, "indices").text(), Some("0 2 1"));
        assert_eq!(
            field(mesh, "uvs").text(),
            Some("0 0.03125 0.03125 0.03125 0 0")
        );
        let name = xml.descendants().find(|n| {
            n.attribute("xs.n") == Some("localName")
                && n.text() == Some(d.mesh(MESH).unwrap().name.as_str())
        });
        assert!(name.is_some());
        let forms: Vec<_> = xml
            .descendants()
            .filter(|n| n.tag_name().name() == "CArtMeshForm" && n.has_attribute("xs.id"))
            .collect();
        assert_eq!(forms.len(), 3);
        assert_translated_positions(
            &xml,
            field(forms[0], "positions"),
            &[4., 12., 100., 12., 4., 60.],
        );
        assert_eq!(
            xml.descendants()
                .filter(
                    |n| n.tag_name().name() == "KeyformBindingSource" && n.has_attribute("xs.id")
                )
                .count(),
            1
        );
    }
    assert_eq!(d.content_id(), revision);
    assert_eq!(original.content_id(), d.content_id());
}

#[test]
fn reproducible_and_resource_errors() {
    let (d, png) = fixture();
    assert_eq!(encode(&d, &png, 1).bytes, encode(&d, &png, 1).bytes);
    let error = encode_cmo3(
        &d,
        &|_: &AssetRecord| Ok(b"invalid PNG".to_vec()),
        &Default::default(),
    )
    .unwrap_err();
    assert!(matches!(error, Cmo3Error::Asset { .. }));
    let error = encode_cmo3(
        &d,
        &|_: &AssetRecord| {
            Err(Cmo3Error::Asset {
                asset_id: ASSET.into(),
                message: "missing".into(),
            })
        },
        &Default::default(),
    )
    .unwrap_err();
    assert!(matches!(error, Cmo3Error::Asset { .. }));
    // Invalid document identities are rejected before an exportable state exists.
    assert!(DocumentState::new("", ModelSetup::default()).is_err());
}

#[test]
fn loss_is_rejected_before_reading_assets() {
    let (mut d, png) = fixture();
    let mut m = d.mesh(MESH).unwrap().clone();
    m.draw_order = Some(12.25);
    d = prepare(&d, |builder| builder.replace_mesh(m));
    let error = encode_cmo3(
        &d,
        &|_: &AssetRecord| panic!("Must inspect losses before resource IO"),
        &Default::default(),
    )
    .unwrap_err();
    let Cmo3Error::Unsupported(report) = error else {
        panic!("Unexpected error")
    };
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.code == "FRACTIONAL_DRAW_ORDER"));
    let artifact = encode_cmo3(
        &d,
        &|_: &AssetRecord| Ok(png.clone()),
        &Cmo3Options {
            loss_policy: LossPolicy::Allow,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(artifact.report.has_loss());
}

#[test]
fn morph_forms_use_the_ordinary_default_pose_and_keep_constraints() {
    let (mut d, png) = fixture();
    let driver = "00000000-0000-4000-8000-000000000010";
    let table = "00000000-0000-4000-8000-000000000011";
    let constraint = "00000000-0000-4000-8000-000000000012";
    d = prepare(&d, |builder| {
        builder.create_parameter(Parameter {
            id: driver.into(),
            runtime_id: "Blend".into(),
            kind: ParameterKind::BlendShape,
            minimum: 0.,
            maximum: 1.,
            default_value: 0.,
            ..Default::default()
        })
    });
    d = prepare(&d, |builder| {
        builder.create_blend_key_table(BlendShapeKeyTable {
            samples: Default::default(),
            base_sample_id: Default::default(),
            id: table.into(),
            parameter_id: driver.into(),
            keys: vec![0., 1.],
            base_key_idx: 0,
        })
    });
    d = prepare(&d, |builder| {
        builder.create_blend_constraint(BlendShapeConstraint {
            samples: Default::default(),
            id: constraint.into(),
            parameter_id: PARAM.into(),
            keys: vec![-1., 1.],
            weights: vec![0., 1.],
        })
    });
    d = prepare(&d, |builder| {
        builder.create_blend_binding(BlendShapeBinding {
            constraint_mix: Default::default(),
            id: "00000000-0000-4000-8000-000000000013".into(),
            target_id: MESH.into(),
            target_kind: BlendShapeTargetKind::Mesh,
            key_table_id: table.into(),
            constraint_ids: vec![constraint.into()],
            keyforms: DeltaKeyforms::Mesh(vec![
                DeltaMeshKeyform {
                    positions: vec![Vec2::default(); 3],
                    ..Default::default()
                },
                DeltaMeshKeyform {
                    positions: vec![Vec2::new(2., 3.); 3],
                    opacity: Some(-0.25),
                    draw_order: Some(10.),
                    ..Default::default()
                },
            ]),
        })
    });
    let artifact = encode(&d, &png, 1);
    write_probe_artifact("advanced-morph", &artifact);
    let entries = archive(&artifact.bytes);
    let text = std::str::from_utf8(&entries.last().unwrap().3).unwrap();
    let xml = roxmltree::Document::parse(text).unwrap();
    let morph = xml
        .descendants()
        .find(|n| n.tag_name().name() == "KeyFormMorphTarget")
        .unwrap();
    let uuid = field(morph, "keyformGuid").attribute("uuid").unwrap();
    let form = xml
        .descendants()
        .find(|n| {
            n.tag_name().name() == "CArtMeshForm"
                && n.has_attribute("xs.id")
                && field(field(field(*n, "super"), "super"), "guid").attribute("uuid") == Some(uuid)
        })
        .unwrap();
    assert_translated_positions(
        &xml,
        field(form, "positions"),
        &[10., 15., 106., 15., 10., 63.],
    );
    assert_eq!(field(field(form, "super"), "opacity").text(), Some("0.75"));
    assert_eq!(field(field(form, "super"), "drawOrder").text(), Some("10"));
    assert_eq!(
        xml.descendants()
            .filter(|n| n.tag_name().name() == "MorphTargetBlendWeightConstraint")
            .count(),
        2
    );
    assert!(text.contains("<?version KeyFormMorphTarget:2?>"));

    let mut canvas = d.setup().source_canvas.unwrap();
    canvas.flag = 0;
    d = prepare(&d, |builder| builder.set_setup((canvas).into()));
    let reversed = encode(&d, &png, 1);
    write_probe_artifact("reversed-morph", &reversed);
    let entries = archive(&reversed.bytes);
    let xml = roxmltree::Document::parse(std::str::from_utf8(&entries.last().unwrap().3).unwrap())
        .unwrap();
    let morph = xml
        .descendants()
        .find(|n| n.tag_name().name() == "KeyFormMorphTarget")
        .unwrap();
    let uuid = field(morph, "keyformGuid").attribute("uuid").unwrap();
    let form = xml
        .descendants()
        .find(|n| {
            n.tag_name().name() == "CArtMeshForm"
                && n.has_attribute("xs.id")
                && field(field(field(*n, "super"), "super"), "guid").attribute("uuid") == Some(uuid)
        })
        .unwrap();
    assert_translated_positions(
        &xml,
        field(form, "positions"),
        &[10., 15., 106., 15., 10., 63.],
    );
}

#[test]
fn offscreen_material_and_keyed_glue_remain_editable() {
    let (mut d, png) = fixture();
    let part = "00000000-0000-4000-8000-000000000020";
    let other = "00000000-0000-4000-8000-000000000021";
    let offscreen_id = "00000000-0000-4000-8000-000000000023";
    d = prepare(&d, |builder| {
        builder.create_part(Part {
            id: part.into(),
            runtime_id: "Part".into(),
            name: "Part".into(),
            draw_order: 500.,
            ..Default::default()
        })
    });
    let mut mesh = d.mesh(MESH).unwrap().clone();
    mesh.part_id = part.into();
    mesh.raw_blend_mode = Some(3 | (1 << 8));
    d = prepare(&d, |builder| builder.replace_mesh(mesh.clone()));
    mesh.id = other.into();
    mesh.runtime_id = "Other".into();
    d = prepare(&d, |builder| builder.create_mesh(mesh));
    d = prepare(&d, |builder| {
        builder.create_glue(Glue {
            id: "00000000-0000-4000-8000-000000000022".into(),
            runtime_id: "Glue".into(),
            name: "Glue".into(),
            mesh_a_id: MESH.into(),
            mesh_b_id: other.into(),
            pairs: vec![GlueVertexPair {
                vertex_a: Some(100),
                vertex_b: Some(7),
                weight_a: 0.25,
                weight_b: 0.75,
                ..Default::default()
            }],
            intensity: 1.,
            binding: Some(GlueBinding {
                axes: vec![BindingAxis {
                    id: Default::default(),
                    samples: Default::default(),
                    parameter_id: PARAM.into(),
                    keys: vec![-1., 1.],
                }],
                keyforms: vec![
                    GlueKeyform {
                        samples: Default::default(),
                        intensity: 0.,
                    },
                    GlueKeyform {
                        samples: Default::default(),
                        intensity: 1.,
                    },
                ],
            }),
        })
    });
    d = prepare(&d, |builder| {
        builder.create_offscreen(Offscreen {
            id: offscreen_id.into(),
            runtime_id: "Offscreen".into(),
            name: "Offscreen".into(),
            part_id: part.into(),
            blend_mode: 10 | (4 << 8),
            flags: 12,
            masks: vec![other.into()],
            keyforms: vec![OffscreenKeyform {
                opacity: 0.6,
                multiply: Some([0.5, 0.75, 1.]),
                screen: None,
            }],
            ..Default::default()
        })
    });
    let driver = "00000000-0000-4000-8000-000000000024";
    let table = "00000000-0000-4000-8000-000000000025";
    d = prepare(&d, |builder| {
        builder.create_parameter(Parameter {
            id: driver.into(),
            name: "Offscreen morph".into(),
            runtime_id: "ParamOffscreen".into(),
            kind: ParameterKind::BlendShape,
            maximum: 1.,
            ..Default::default()
        })?;
        builder.create_blend_key_table(BlendShapeKeyTable {
            samples: Default::default(),
            base_sample_id: Default::default(),
            id: table.into(),
            parameter_id: driver.into(),
            keys: vec![0., 1.],
            base_key_idx: 0,
        })?;
        builder.create_blend_binding(BlendShapeBinding {
            constraint_mix: Default::default(),
            id: "00000000-0000-4000-8000-000000000026".into(),
            target_id: offscreen_id.into(),
            target_kind: BlendShapeTargetKind::Offscreen,
            key_table_id: table.into(),
            constraint_ids: vec![],
            keyforms: DeltaKeyforms::Offscreen(vec![
                DeltaOffscreenKeyform::default(),
                DeltaOffscreenKeyform {
                    opacity: -0.25,
                    multiply: Some([0.75, 1., 1.]),
                    screen: Some([0., 0.25, 0.]),
                    ..Default::default()
                },
            ]),
        })?;
        builder.create_blend_binding(BlendShapeBinding {
            constraint_mix: Default::default(),
            id: "00000000-0000-4000-8000-000000000027".into(),
            target_id: part.into(),
            target_kind: BlendShapeTargetKind::Part,
            key_table_id: table.into(),
            constraint_ids: vec![],
            keyforms: DeltaKeyforms::Part(vec![
                DeltaPartKeyform::default(),
                DeltaPartKeyform {
                    draw_order: 50.,
                    ..Default::default()
                },
            ]),
        })
    });
    let artifact = encode(&d, &png, 1);
    write_probe_artifact("advanced-offscreen-glue", &artifact);
    let entries = archive(&artifact.bytes);
    let text = std::str::from_utf8(&entries.last().unwrap().3).unwrap();
    let xml = roxmltree::Document::parse(text).unwrap();
    let part_node = xml
        .descendants()
        .find(|n| {
            n.tag_name().name() == "CPartSource"
                && n.has_attribute("xs.id")
                && field(*n, "id").attribute("idstr") == Some("Part")
        })
        .unwrap();
    assert_eq!(field(part_node, "useOffscreen").text(), Some("true"));
    assert_eq!(field(part_node, "invertClippingMask").text(), Some("true"));
    assert_eq!(
        field(part_node, "colorComposition").attribute("v"),
        Some("SCREEN")
    );
    assert_eq!(
        field(part_node, "alphaComposition").attribute("v"),
        Some("DISJOINT")
    );
    let mesh_source = xml
        .descendants()
        .find(|n| {
            n.tag_name().name() == "CArtMeshSource"
                && n.has_attribute("xs.id")
                && field(field(*n, "super"), "id").attribute("idstr") == Some("ArtMesh")
        })
        .unwrap();
    // Editable source geometry must not have Glue applied twice.
    assert_translated_positions(
        &xml,
        field(mesh_source, "positions"),
        &[8., 12., 104., 12., 8., 60.],
    );
    let glue = xml
        .descendants()
        .find(|n| n.tag_name().name() == "CGlueSource" && n.has_attribute("xs.id"))
        .unwrap();
    assert_eq!(
        field(glue, "bindVertexUids").tag_name().name(),
        "long-array"
    );
    assert_eq!(field(glue, "bindVertexUids").text(), Some("0 1"));
    assert_eq!(
        xml.descendants()
            .filter(|n| n.tag_name().name() == "CGlueForm" && n.has_attribute("xs.id"))
            .count(),
        2
    );
    let reopened = zipzi_cmo3::import_model(&artifact.bytes).unwrap().document;
    let offscreen = reopened.offscreen_for_part(part).unwrap();
    assert_eq!(offscreen.blend_mode, 10 | (4 << 8));
    assert_eq!(offscreen.flags, 12);
    assert_eq!(offscreen.masks, [other]);
    assert_eq!(offscreen.keyforms[0].opacity, 0.6);
    assert_eq!(offscreen.keyforms[0].multiply, Some([0.5, 0.75, 1.]));
    assert_eq!(reopened.blend_binding_order().len(), 2);
    let find = |target: &str| {
        reopened
            .blend_binding_order()
            .iter()
            .map(|id| reopened.blend_binding(id).unwrap())
            .find(|binding| binding.target_id == target)
            .unwrap()
    };
    let DeltaKeyforms::Part(order) = &find(part).keyforms else {
        panic!("Expected Part morph")
    };
    assert_eq!(order[1].draw_order, 50.);
    let morph = find(&offscreen.id);
    assert_eq!(morph.target_id, offscreen.id);
    let DeltaKeyforms::Offscreen(forms) = &morph.keyforms else {
        panic!("Expected editable Offscreen morph");
    };
    assert_eq!(forms[1].opacity, -0.25);
    assert_eq!(forms[1].multiply, Some([0.75, 1., 1.]));
    assert_eq!(forms[1].screen, Some([0., 0.25, 0.]));

    // Different weight functions cannot share one CPartForm.
    let mut part_binding = d
        .blend_binding("00000000-0000-4000-8000-000000000027")
        .unwrap()
        .clone();
    let mut offscreen_binding = d
        .blend_binding("00000000-0000-4000-8000-000000000026")
        .unwrap()
        .clone();
    let constraint = "00000000-0000-4000-8000-000000000028";
    part_binding.constraint_ids.push(constraint.into());
    let incompatible = prepare(&d, |builder| {
        builder.create_blend_constraint(BlendShapeConstraint {
            id: constraint.into(),
            parameter_id: PARAM.into(),
            keys: vec![-1., 1.],
            weights: vec![0., 1.],
            samples: Default::default(),
        })?;
        builder.replace_blend_binding(part_binding)
    });
    assert!(inspect_export(&incompatible)
        .unwrap()
        .diagnostics
        .iter()
        .any(|issue| issue.code == "DUPLICATE_BLEND_DRIVER"));
    offscreen_binding.constraint_ids.push(constraint.into());
    let compatible = prepare(&incompatible, |builder| {
        builder.replace_blend_binding(offscreen_binding)
    });
    let encoded = encode(&compatible, &png, 1);
    let weighted = zipzi_cmo3::import_model(&encoded.bytes).unwrap().document;
    assert_eq!(weighted.blend_constraint_order().len(), 1);
    assert!(weighted.blend_binding_order().iter().all(|id| weighted
        .blend_binding(id)
        .unwrap()
        .constraint_ids
        == weighted.blend_constraint_order()));
}

#[test]
fn invalid_xml_text_is_reported() {
    let (d, png) = fixture();
    let error = encode_cmo3(
        &d,
        &|_: &AssetRecord| Ok(png.clone()),
        &Cmo3Options {
            model_name: "bad\0name".into(),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(matches!(error, Cmo3Error::InvalidDocument(_)));
}

fn write_probe_artifact(name: &str, artifact: &Cmo3Artifact) {
    let target =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/cmo3-acceptance");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join(format!("{name}.cmo3")), &artifact.bytes).unwrap();
}

#[test]
fn parts_panel_reverses_nested_render_ties_without_reversing_draw_order_values() {
    use zipzi_core::draw_order::DrawOrderGroup;
    let (mut d, png) = fixture();
    let mut parameter = d.parameter(PARAM).unwrap().clone();
    parameter.repeat = false;
    d = prepare(&d, |builder| builder.replace_parameter(parameter));
    let group = "00000000-0000-4000-8000-000000000030";
    let folder = "00000000-0000-4000-8000-000000000031";
    let other = "00000000-0000-4000-8000-000000000032";
    let outer = "00000000-0000-4000-8000-000000000033";
    let floor = "00000000-0000-4000-8000-000000000034";
    for (id, parent) in [(group, ""), (folder, group)] {
        d = prepare(&d, |builder| {
            builder.create_part(Part {
                id: id.into(),
                runtime_id: id.into(),
                parent_id: parent.into(),
                draw_order: 5.,
                ..Default::default()
            })
        });
    }
    let mut mesh = d.mesh(MESH).unwrap().clone();
    mesh.part_id = folder.into();
    mesh.draw_order = Some(5.);
    d = prepare(&d, |builder| builder.replace_mesh(mesh.clone()));
    for (id, part, order) in [(other, folder, 5.), (outer, group, 20.), (floor, "", 5.)] {
        mesh.id = id.into();
        mesh.runtime_id = id.into();
        mesh.part_id = part.into();
        mesh.draw_order = Some(order);
        d = prepare(&d, |builder| builder.create_mesh(mesh.clone()));
    }
    let mut binding = d.binding_for_mesh(MESH).unwrap().clone();
    for (form, order) in std::sync::Arc::make_mut(binding.columns.order.as_mut().unwrap())
        .iter_mut()
        .zip([0., 5., 10.])
    {
        *form = Some(order);
    }
    d = prepare(&d, |builder| builder.replace_binding(binding));
    d = prepare(&d, |builder| {
        builder.set_draw_order_groups(Some(vec![
            DrawOrderGroup {
                owner: "".into(),
                items: vec![floor.into(), group.into()],
                min_order: 0,
                max_order: 1000,
            },
            DrawOrderGroup {
                owner: group.into(),
                items: vec![MESH.into(), other.into(), outer.into()],
                min_order: 0,
                max_order: 1000,
            },
        ]))
    });
    let artifact = encode(&d, &png, 1);
    write_probe_artifact("nested-draw-order", &artifact);
    let entries = archive(&artifact.bytes);
    let text = std::str::from_utf8(&entries.last().unwrap().3).unwrap();
    let xml = roxmltree::Document::parse(text).unwrap();
    for (id, expected) in [
        ("__RootPart__", vec![group, floor]),
        (group, vec![outer, folder]),
        (folder, vec![other, MESH]),
    ] {
        let part = xml
            .descendants()
            .find(|n| {
                n.tag_name().name() == "CPartSource"
                    && n.has_attribute("xs.id")
                    && field(*n, "id").attribute("idstr") == Some(id)
            })
            .unwrap();
        let actual: Vec<_> = field(part, "_childGuids")
            .children()
            .filter_map(|n| n.attribute("uuid"))
            .collect();
        assert_eq!(actual, expected);
    }
    let orders: Vec<_> = xml
        .descendants()
        .filter(|n| n.tag_name().name() == "CArtMeshForm" && n.has_attribute("xs.id"))
        .map(|n| field(n, "super"))
        .map(|n| field(n, "drawOrder").text().unwrap())
        .collect();
    assert_eq!(&orders[..3], &["0", "5", "10"]);

    // The optional native probe also checks animated numeric order against the
    // tree tie order, including a non-group folder inside a drawing group.
    let mut cases = Vec::new();
    for value in [-1., 0., 1.] {
        let mut frame = zipzi_core::DrawableFrame::default();
        let pose = std::collections::HashMap::from([(PARAM.into(), value)]);
        assert!(
            zipzi_core::evaluation::evaluate_frame_including_hidden(&d, &pose, &mut frame).is_ok()
        );
        let canvas = Canvas {
            origin: exported_origin(&xml),
            ..d.setup().source_canvas.unwrap()
        };
        let positions: std::collections::BTreeMap<_, Vec<_>> = frame
            .drawables
            .iter()
            .map(|mesh| {
                (
                    mesh.runtime_id.clone(),
                    mesh.positions
                        .iter()
                        .map(|p| [p.x + canvas.origin.x, canvas.origin.y - p.y])
                        .collect(),
                )
            })
            .collect();
        frame.drawables.sort_by_key(|mesh| mesh.render_order);
        let render_order: Vec<_> = frame
            .drawables
            .iter()
            .map(|mesh| &mesh.runtime_id)
            .collect();
        cases.push(serde_json::json!({"parameters":{"ParamX":value},"positions":positions,"render_order":render_order}));
    }
    let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/cmo3-acceptance/nested-draw-order.json");
    std::fs::write(target, serde_json::to_vec(&cases).unwrap()).unwrap();
}

#[test]
fn canvas_reversal_matches_runtime_geometry_texture_uvs_and_triangle_orientation() {
    let (mut doc, png) = fixture();
    let mut canvas = doc.setup().source_canvas.unwrap();
    canvas.flag = 0;
    doc = prepare(&doc, |builder| builder.set_setup((canvas).into()));
    let before = doc.clone();
    let artifact = encode(&doc, &png, 1);
    let entries = archive(&artifact.bytes);
    let xml = roxmltree::Document::parse(std::str::from_utf8(&entries.last().unwrap().3).unwrap())
        .unwrap();
    let mesh = xml
        .descendants()
        .find(|n| n.tag_name().name() == "CArtMeshSource" && n.has_attribute("xs.id"))
        .unwrap();
    assert_eq!(field(mesh, "indices").text(), Some("0 2 1"));
    let mut frame = zipzi_core::DrawableFrame::default();
    assert!(zipzi_core::evaluation::evaluate_frame(&doc, &Default::default(), &mut frame).is_ok());
    let canvas = Canvas {
        origin: exported_origin(&xml),
        ..canvas
    };
    let drawable = &frame.drawables[0];
    let expected: Vec<_> = drawable
        .positions
        .iter()
        .flat_map(|p| [p.x + canvas.origin.x, canvas.origin.y - p.y])
        .collect();
    let actual: Vec<f32> = field(mesh, "positions")
        .text()
        .unwrap()
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    for (a, b) in actual.iter().zip(expected) {
        assert!((a - b).abs() < 0.0001);
    }
    let expected: Vec<_> = drawable
        .uvs
        .iter()
        .flat_map(|uv| [uv.x / 32., (1. - uv.y) / 32.])
        .collect();
    let actual: Vec<f32> = field(mesh, "uvs")
        .text()
        .unwrap()
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(doc.content_id(), before.content_id());
}

#[test]
fn an_unused_empty_image_is_reported_by_identity_before_reading_pixels() {
    let (mut document, png) = fixture();
    let id = "00000000-0000-4000-8000-000000000099";
    document = prepare(&document, |builder| {
        builder.create_asset(AssetRecord {
            id: id.into(),
            name: "Draft".into(),
            content: AssetContent::Empty,
        })
    });
    let error = encode_cmo3(
        &document,
        &|_: &AssetRecord| Ok(png.clone()),
        &Cmo3Options::default(),
    )
    .unwrap_err();
    assert!(matches!(error,Cmo3Error::Asset{asset_id,..} if asset_id==id));
}

#[test]
fn texture_coordinates_survive_cubism_padding_and_original_shape_uv_rebuild() {
    for (width, height) in [(2, 2), (64, 128), (67, 129)] {
        let (mut doc, _) = fixture();
        let mut asset = doc.asset(ASSET).unwrap().clone();
        asset.content = AssetContent::Image {
            resource: ResourceKey::new(),
            width,
            height,
        };
        doc = prepare(&doc, |builder| builder.replace_asset(asset));
        let mut mesh = doc.mesh(MESH).unwrap().clone();
        mesh.id = "00000000-0000-4000-8000-000000000080".into();
        mesh.runtime_id = "NonAffine".into();
        mesh.vertex_ids = vec![0, 1, 2, 3];
        mesh.base_positions = vec![
            Vec2::new(8., 12.),
            Vec2::new(104., 12.),
            Vec2::new(74., 40.),
            Vec2::new(8., 60.),
        ];
        mesh.uvs = vec![
            Vec2::new(0., 0.),
            Vec2::new(1., 0.),
            Vec2::new(1., 1.),
            Vec2::new(0., 1.),
        ];
        mesh.triangles = vec![[0, 1, 2], [0, 2, 3]];
        doc = prepare(&doc, |builder| builder.create_mesh(mesh.clone()));
        mesh.id = "00000000-0000-4000-8000-000000000081".into();
        mesh.runtime_id = "Collapsed".into();
        mesh.base_positions.fill(Vec2::new(10., 20.));
        doc = prepare(&doc, |builder| builder.create_mesh(mesh));
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&vec![255; (width * height * 4) as usize])
            .unwrap();
        let artifact = encode(&doc, &png, 1);
        write_probe_artifact(&format!("texture-padding-{width}-{height}"), &artifact);
        let imported = import_model(&artifact.bytes).unwrap();
        for original in doc.mesh_order().iter().map(|id| doc.mesh(id).unwrap()) {
            let actual = imported
                .document
                .mesh_order()
                .iter()
                .map(|id| imported.document.mesh(id).unwrap())
                .find(|m| m.runtime_id == original.runtime_id)
                .unwrap();
            for (a, b) in actual.uvs.iter().zip(&original.uvs) {
                assert!((a.x - b.x).abs() < 0.00001 && (a.y - b.y).abs() < 0.00001);
            }
            for (a, b) in actual.base_positions.iter().zip(&original.base_positions) {
                assert!((a.x - b.x).abs() < 0.0001 && (a.y - b.y).abs() < 0.0001);
            }
        }
        let entries = archive(&artifact.bytes);
        let xml =
            roxmltree::Document::parse(std::str::from_utf8(&entries.last().unwrap().3).unwrap())
                .unwrap();
        let floats = |node: roxmltree::Node<'_, '_>| -> Vec<f64> {
            node.text()
                .unwrap()
                .split_whitespace()
                .map(|v| v.parse().unwrap())
                .collect()
        };
        for source in xml
            .descendants()
            .filter(|n| n.has_tag_name("CArtMeshSource") && n.has_attribute("xs.id"))
        {
            let id = field(field(source, "super"), "id")
                .attribute("idstr")
                .unwrap();
            let original = doc
                .mesh_order()
                .iter()
                .map(|id| doc.mesh(id).unwrap())
                .find(|m| m.runtime_id == id)
                .unwrap();
            let positions = floats(field(source, "positions"));
            let uvs = floats(field(source, "uvs"));
            let owner_ref = source.attribute("xs.id").unwrap();
            let input = xml
                .descendants()
                .find(|n| {
                    n.has_tag_name("CTextureInputExtension")
                        && n.has_attribute("xs.id")
                        && field(field(*n, "super"), "_owner").attribute("xs.ref")
                            == Some(owner_ref)
                })
                .unwrap();
            let region_ref = field(input, "currentTextureInputData")
                .attribute("xs.ref")
                .unwrap();
            let region = xml
                .descendants()
                .find(|n| n.attribute("xs.id") == Some(region_ref))
                .unwrap();
            let transform = field(region, "inputImageLocalToCanvasTransform");
            let [a, b, tx, c, d, ty] = ["m00", "m01", "m02", "m10", "m11", "m12"]
                .map(|key| transform.attribute(key).unwrap().parse::<f64>().unwrap());
            let det = a * d - b * c;
            assert!(det.abs() > 1e-12);
            let padded_width = width.div_ceil(64) * 64;
            let padded_height = height.div_ceil(64) * 64;
            for ((p, uv), expected) in positions
                .chunks_exact(2)
                .zip(uvs.chunks_exact(2))
                .zip(&original.uvs)
            {
                let x = p[0] - tx;
                let y = p[1] - ty;
                // Cubism reconstructs physical GPU UVs from the original shape.
                let rebuilt = [
                    (d * x - b * y) / det / padded_width as f64,
                    (-c * x + a * y) / det / padded_height as f64,
                ];
                assert!((rebuilt[0] - uv[0]).abs() < 0.00001);
                assert!((rebuilt[1] - uv[1]).abs() < 0.00001);
                assert!(
                    (uv[0] * padded_width as f64 - expected.x as f64 * width as f64).abs() < 0.0001
                );
                assert!(
                    (uv[1] * padded_height as f64 - (1. - expected.y as f64) * height as f64).abs()
                        < 0.0001
                );
            }
        }
    }
}
