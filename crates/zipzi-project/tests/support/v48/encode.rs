use zipzi_core::types::{BlendMode, DeltaKeyforms, Status, TransformKind};

use zipzi_core::SceneTrackEvaluation;

use super::types::*;

pub(super) fn encode_wire(document: &impl super::view::EncodeModel) -> Result<ProjectWire, Status> {
    if document.id().is_empty() {
        return Err(Status::error(
            "NOT_INITIALIZED",
            "Initialize Document first",
        ));
    }

    let mut meshes_wire = Vec::with_capacity(document.mesh_order().len());
    for id in document.mesh_order() {
        let m = document.get_mesh(id).unwrap();
        let mut triangles_flat = Vec::with_capacity(m.triangles.len() * 3);
        for t in &m.triangles {
            triangles_flat.push(t[0]);
            triangles_flat.push(t[1]);
            triangles_flat.push(t[2]);
        }
        let base_positions: Vec<[f32; 2]> = m.base_positions.iter().map(|p| [p.x, p.y]).collect();
        let uvs: Vec<[f32; 2]> = m.uvs.iter().map(|p| [p.x, 1. - p.y]).collect();

        meshes_wire.push(MeshWire {
            id: m.id.clone(),
            runtime_id: m.runtime_id.clone(),
            name: m.name.clone(),
            texture_asset_id: m.texture_asset_id.clone(),
            vertex_ids: m.vertex_ids.clone(),
            base_positions,
            uvs,
            triangles: triangles_flat,
            meshing: m.meshing.clone().map(|mut topology| {
                topology.boundary[1..].reverse();
                topology
            }),
            skinning: m.skinning.clone(),
            part_id: m.part_id.clone(),
            geometry_parent: Present::from_parent(m.parent_id.as_ref()),
            legacy_parent: Present::Absent,
            appearance: AppearanceWire::from(&m.appearance),
            blend_mode: match m.blend_mode {
                BlendMode::Normal => 0,
                BlendMode::Additive => 1,
                BlendMode::Multiplicative => 2,
            },
            enabled: m.enabled,
            double_sided: m.double_sided,
            inverted_mask: m.inverted_mask,
            masks: m.masks.clone(),
            raw_blend_mode: m.raw_blend_mode,
            texture_repeat: m.texture_repeat,
            draw_order: m.draw_order,
        });
    }

    let mut parts_wire = Vec::with_capacity(document.part_order().len());
    for id in document.part_order() {
        parts_wire.push(document.get_part(id).unwrap().clone());
    }

    let mut transforms_wire = Vec::with_capacity(document.transform_order().len());
    for id in document.transform_order() {
        let t = document.get_transform(id).unwrap();
        transforms_wire.push(TransformWire {
            rotation_scale_unit: t.rotation_scale_unit,
            original_shape: t.original_shape.clone(),
            bezier: t.warp().and_then(|w| w.bezier.clone()),
            warp_authoring: t.warp_authoring.clone(),
            id: t.id.clone(),
            runtime_id: t.runtime_id.clone(),
            name: t.name.clone(),
            part_id: t.part().to_owned(),
            geometry_parent: Present::from_parent(t.parent_id.as_ref()),
            legacy_parent: Present::Absent,
            kind: match t.kind() {
                TransformKind::Rotation => 1,
                TransformKind::Warp => 0,
            },
            base_angle: t.rotation().map_or(0.0, |r| r.base_angle),
            rotation: RotationPoseWire::from(&t.rotation().map(|r| r.pose).unwrap_or_default()),
            rows: t.warp().map_or(1, |w| w.rows),
            columns: t.warp().map_or(1, |w| w.columns),
            quad: t.warp().is_none_or(|w| w.quad),
            enabled: t.enabled,
            points: t
                .warp()
                .into_iter()
                .flat_map(|w| w.points.iter())
                .map(|p| [p.x, p.y])
                .collect(),
            appearance: AppearanceWire::from(&t.appearance),
        });
    }

    let mut params_wire = Vec::with_capacity(document.parameter_order().len());
    for id in document.parameter_order() {
        params_wire.push(document.parameter_for_v48(id)?);
    }

    let mut bindings_wire = Vec::with_capacity(document.binding_order().len());
    for id in document.binding_order() {
        let b = document.get_binding(id).unwrap();
        let layout = zipzi_core::function::GridLayout::new(&b.axes);
        let keyforms_wire = (0..b.columns.len())
            .map(|i| MeshKeyformWire {
                samples: layout.sample_ids(i).unwrap(),
                positions: b
                    .columns
                    .positions(i)
                    .unwrap()
                    .iter()
                    .map(|p| [p.x, p.y])
                    .collect(),
                appearance: Some(AppearanceWire::from(
                    &b.columns.appearance(i, Default::default()),
                )),
                draw_order: b.columns.draw_order(i),
            })
            .collect();
        bindings_wire.push(MeshBindingWire {
            id: b.id.clone(),
            mesh_id: b.mesh_id.clone(),
            axes: b.axes.iter().map(BindingAxisWire::from).collect(),
            keyforms: keyforms_wire,
        });
    }

    let mut scene_bindings_wire = Vec::with_capacity(document.scene_binding_order().len());
    for id in document.scene_binding_order() {
        let sb = document.get_scene_binding(id).unwrap();
        let keyforms_wire = sb
            .track
            .samples()
            .enumerate()
            .map(|(i, f)| SceneKeyformWire {
                bone_local: match &sb.track {
                    zipzi_core::SceneTrack::Bone { keyforms, .. } => Some(keyforms[i].local),
                    _ => None,
                },
                bezier: match &sb.track {
                    zipzi_core::SceneTrack::Warp { keyforms, .. } => keyforms[i].bezier.clone(),
                    _ => None,
                },
                samples: sb.track.sample_ids(i).to_vec(),
                positions: f.positions.iter().map(|p| [p.x, p.y]).collect(),
                rotation: RotationPoseWire::from(&f.rotation),
                appearance: Some(AppearanceWire::from(&f.appearance)),
                draw_order: f.draw_order,
            })
            .collect();
        scene_bindings_wire.push(SceneBindingWire {
            id: sb.id.clone(),
            target_id: sb.target_id().to_owned(),
            axes: sb.axes.iter().map(BindingAxisWire::from).collect(),
            keyforms: keyforms_wire,
        });
    }

    let mut blend_key_tables_wire = Vec::with_capacity(document.blend_key_table_order().len());
    for id in document.blend_key_table_order() {
        let t = document.get_blend_key_table(id).unwrap();
        blend_key_tables_wire.push(BlendShapeKeyTableWire {
            id: t.id.clone(),
            parameter_id: t.parameter_id.clone(),
            samples: t.samples.clone(),
            base_sample_id: t.base_sample_id.clone(),
        });
    }

    let mut blend_constraints_wire = Vec::with_capacity(document.blend_constraint_order().len());
    for id in document.blend_constraint_order() {
        let c = document.get_blend_constraint(id).unwrap();
        blend_constraints_wire.push(BlendShapeConstraintWire {
            id: c.id.clone(),
            parameter_id: c.parameter_id.clone(),
            samples: c.samples.clone(),
        });
    }

    let mut blend_bindings_wire = Vec::with_capacity(document.blend_binding_order().len());
    for id in document.blend_binding_order() {
        let b = document.get_blend_binding(id).unwrap();
        let keyforms = match &b.keyforms {
            DeltaKeyforms::Mesh(forms) => DeltaKeyformsWire::Mesh(
                forms
                    .iter()
                    .map(|f| DeltaMeshKeyformWire {
                        sample_id: f.sample_id.clone(),
                        positions: f.positions.iter().map(|p| [p.x, p.y]).collect(),
                        opacity: f.opacity,
                        draw_order: f.draw_order,
                        multiply: f.multiply,
                        screen: f.screen,
                    })
                    .collect(),
            ),
            DeltaKeyforms::Warp(forms) => DeltaKeyformsWire::Warp(
                forms
                    .iter()
                    .map(|f| DeltaWarpKeyformWire {
                        sample_id: f.sample_id.clone(),
                        points: f.points.iter().map(|p| [p.x, p.y]).collect(),
                        opacity: f.opacity,
                        multiply: f.multiply,
                        screen: f.screen,
                    })
                    .collect(),
            ),
            DeltaKeyforms::Rotation(forms) => DeltaKeyformsWire::Rotation(
                forms
                    .iter()
                    .map(|f| DeltaRotationKeyformWire {
                        sample_id: f.sample_id.clone(),
                        origin: f.origin.map(|p| [p.x, p.y]),
                        angle: f.angle,
                        scale: f.scale,
                        opacity: f.opacity,
                        multiply: f.multiply,
                        screen: f.screen,
                    })
                    .collect(),
            ),
            DeltaKeyforms::Part(forms) => DeltaKeyformsWire::Part(
                forms
                    .iter()
                    .map(|f| DeltaPartKeyformWire {
                        sample_id: f.sample_id.clone(),
                        draw_order: f.draw_order,
                    })
                    .collect(),
            ),
            DeltaKeyforms::Glue(forms) => DeltaKeyformsWire::Glue(
                forms
                    .iter()
                    .map(|f| DeltaGlueKeyformWire {
                        sample_id: f.sample_id.clone(),
                        intensity: f.intensity,
                    })
                    .collect(),
            ),
            DeltaKeyforms::Offscreen(forms) => DeltaKeyformsWire::Offscreen(
                forms
                    .iter()
                    .map(|f| DeltaOffscreenKeyformWire {
                        sample_id: f.sample_id.clone(),
                        opacity: f.opacity,
                        multiply: f.multiply,
                        screen: f.screen,
                    })
                    .collect(),
            ),
        };
        blend_bindings_wire.push(BlendShapeBindingWire {
            id: b.id.clone(),
            target_id: b.target_id.clone(),
            key_table_id: b.key_table_id.clone(),
            constraint_ids: b.constraint_ids.clone(),
            keyforms,
        });
    }

    let mut glues_wire = Vec::with_capacity(document.glue_order().len());
    for id in document.glue_order() {
        let g = document.get_glue(id).unwrap();
        let pairs = g
            .pairs
            .iter()
            .map(|p| GlueVertexPairWire {
                id: p.id.clone(),
                vertex_a: p.vertex_a,
                vertex_b: p.vertex_b,
                weight_a: p.weight_a,
                weight_b: p.weight_b,
            })
            .collect();
        glues_wire.push(GlueWire {
            id: g.id.clone(),
            runtime_id: g.runtime_id.clone(),
            name: g.name.clone(),
            mesh_a_id: g.mesh_a_id.clone(),
            mesh_b_id: g.mesh_b_id.clone(),
            pairs,
            intensity: g.intensity,
            binding: g.binding.clone(),
            binding_id: None,
        });
    }

    let mut offscreens_wire = Vec::with_capacity(document.offscreen_order().len());
    for id in document.offscreen_order() {
        let o = document.get_offscreen(id).unwrap();
        offscreens_wire.push(OffscreenWire {
            id: o.id.clone(),
            runtime_id: o.runtime_id.clone(),
            name: o.name.clone(),
            part_id: o.part_id.clone(),
            enabled: o.enabled,
            blend_mode: o.blend_mode,
            flags: o.flags,
            masks: o.masks.clone(),
            part_keyform_indices: o.part_keyform_indices.clone(),
            keyforms: o.keyforms.iter().map(OffscreenKeyformWire::from).collect(),
        });
    }

    let mut assets_wire = Vec::with_capacity(document.asset_order().len());
    for id in document.asset_order() {
        assets_wire.push(document.get_asset(id).unwrap().clone());
    }

    let project = ProjectWire {
        format: "zipzi-project".into(),
        format_version: super::LAST_LEGACY_DOCUMENT_VERSION,
        document: DocumentWire {
            rig: Present::Absent,
            skeletal: {
                let mut rest = document.skeletal();
                let mut meshes: Vec<_> = document
                    .mesh_order()
                    .iter()
                    .map(|id| document.get_mesh(id).unwrap().clone())
                    .collect();
                for frame in meshes
                    .iter_mut()
                    .filter_map(|m| m.sequence.as_mut())
                    .flat_map(|s| &mut s.frames)
                {
                    for uv in &mut frame.uvs {
                        uv.y = 1. - uv.y;
                    }
                }
                let slots = super::sequence::encode(std::mem::take(&mut rest.slots), &mut meshes);
                super::sequence::LegacyRecords {
                    slots,
                    bones: rest.bones,
                    skins: rest.skins,
                    skeletal_constraints: rest.skeletal_constraints,
                    skin_settings: rest.skin_settings,
                }
            },
            id: document.id().to_string(),
            export_settings: document.export_settings(),
            source_canvas: document.source_canvas(),
            draw_order_groups: document.draw_order_groups().map(|g| g.to_vec()),
            assets: assets_wire,
            meshes: meshes_wire,
            parts: parts_wire,
            transforms: transforms_wire,
            parameters: params_wire,
            bindings: bindings_wire,
            scene_bindings: scene_bindings_wire,
            blend_key_tables: blend_key_tables_wire,
            blend_constraints: blend_constraints_wire,
            blend_bindings: blend_bindings_wire,
            glues: glues_wire,
            offscreens: offscreens_wire,
            display_info: Present::Present(Some(document.display_info().clone())),
            hierarchy_order: document.hierarchy_order().clone(),
            editor_state: if document.editor_state().is_empty() {
                Present::Absent
            } else {
                Present::Present(document.editor_state().clone())
            },
            expressions: document
                .expression_order()
                .iter()
                .map(|id| {
                    super::motion_tracks::encode_expression(
                        document
                            .get_expression(id)
                            .expect("ordered expression exists"),
                    )
                })
                .collect::<Result<_, _>>()?,
            motions: document
                .motion_order()
                .iter()
                .map(|id| {
                    super::motion_tracks::MotionWire::from(
                        document.get_motion(id).expect("ordered motion exists"),
                    )
                })
                .collect(),
            motion_groups: document.motion_groups().to_vec(),
            motion_roots: document.motion_roots().to_vec(),
            pose: document.pose().cloned(),
            physics: document.physics().cloned(),
            missing_attachments: document.missing_attachments().to_vec(),
            model3_settings: serde_json::to_value(document.model3_settings())
                .expect("valid model3 settings"),
            package_attachments: document.package_attachments().to_vec(),
            deformers: None,
            deformation_links: None,
            organization_links: None,
            extra: Default::default(),
        },
        extra: Default::default(),
    };

    Ok(project)
}

pub(crate) fn encode_state(
    state: &zipzi_core::state::DocumentState,
    images: Vec<zipzi_core::ImageAsset>,
) -> Result<Vec<u8>, Status> {
    let projection = super::view::StateProjection {
        state,
        images: images
            .into_iter()
            .map(|image| (image.id.clone(), image))
            .collect(),
    };
    let project = encode_wire(&projection)?;
    let mut out = serde_json::to_vec(&project)
        .map_err(|e| Status::error("INVALID_PROJECT", e.to_string()))?;
    out.push(b'\n');
    Ok(out)
}
