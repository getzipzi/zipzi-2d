use zipzi_core::types::{BlendMode, DeltaKeyforms, Status};

use super::legacy_geometry as old;
use zipzi_core::{
    skeleton::{BoneLocal, Inherit},
    DeformerOriginalShape, SceneTrack, SpaceParentId,
};

impl From<BoneLocal> for RotationPoseWire {
    fn from(p: BoneLocal) -> Self {
        Self {
            origin: [p.x, p.y],
            angle: p.rotation,
            scale: p.scale_x,
            reflect_x: p.reflect_x,
            reflect_y: p.reflect_y,
        }
    }
}
impl From<BoneLocal> for old::Local {
    fn from(p: BoneLocal) -> Self {
        Self {
            x: p.x as f32,
            y: p.y as f32,
            rotation: p.rotation,
            scale_x: p.scale_x,
            scale_y: p.scale_y,
            shear_x: p.shear_x,
            shear_y: p.shear_y,
        }
    }
}
impl From<zipzi_core::DeformerOriginal> for old::Original {
    fn from(o: zipzi_core::DeformerOriginal) -> Self {
        Self {
            auto_update: o.auto_update,
            first_key_seen: o.first_key_seen,
            capture_error: o.capture_error,
            snapshot: o.snapshot.map(|s| old::Snapshot {
                source: s.source,
                shape: match s.shape {
                    DeformerOriginalShape::Warp {
                        warp,
                        controller_canvas_exact,
                    } => old::Shape::Warp {
                        warp,
                        controller_canvas_exact,
                    },
                    DeformerOriginalShape::Bone { pose: p } => old::Shape::Rotation {
                        pose: old::CanvasPose {
                            origin: zipzi_core::PreciseVec2::new(p.x, p.y),
                            angle: p.rotation,
                            scale: p.scale_x,
                            reflect_x: p.reflect_x,
                            reflect_y: p.reflect_y,
                        },
                    },
                },
            }),
        }
    }
}

use super::types::*;

pub(super) fn encode_wire(document: &impl super::view::EncodeModel) -> Result<ProjectWire, Status> {
    if document.id().is_empty() {
        return Err(Status::error(
            "NOT_INITIALIZED",
            "Initialize Document first",
        ));
    }

    let mut rest = document.skeletal();
    let mut rotations = std::collections::BTreeMap::new();
    let mut native = Vec::new();
    for r in std::mem::take(&mut rest.bones) {
        let b = r.bone;
        if b.inherit == Inherit::Direction {
            rotations.insert(b.id.clone(), (r.part_id, b));
            continue;
        }
        native.push(old::Record {
            part_id: r.part_id.expect("v48 requires a Part"),
            skin_required: r.skin_required,
            display: r.display,
            bone: old::NativeBone {
                id: b.id,
                name: b.name,
                parent_id: b.parent_id.map(|p| p.as_str().to_owned()),
                length: b.length,
                inherit: b.inherit,
                motion_space: b.motion_space.as_deref().cloned(),
                surface_anchor: b.surface_anchor.map(|a| old::Anchor {
                    transform_id: a.source.as_str().to_owned(),
                    point: a.point,
                    orient: a.orient,
                }),
                setup: b.setup.into(),
            },
        });
    }
    let parent = |p: Option<&SpaceParentId>| match p {
        Some(SpaceParentId::Bone(id)) if rotations.contains_key(id) => {
            Present::Present(GeometryParentWire::Reference {
                kind: "transform".into(),
                id: id.clone(),
            })
        }
        _ => Present::from_parent(p),
    };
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
            geometry_parent: parent(m.parent_id.as_ref()),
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
            rotation_scale_unit: None,
            original_shape: t.original_shape.clone().map(Into::into),
            bezier: t.warp.bezier.clone(),
            warp_authoring: t.warp_authoring.clone(),
            id: t.id.clone(),
            runtime_id: t.runtime_id.clone(),
            name: t.name.clone(),
            part_id: t.part().to_owned(),
            geometry_parent: parent(t.parent_id.as_ref()),
            legacy_parent: Present::Absent,
            kind: 0,
            base_angle: 0.,
            rotation: BoneLocal::default().into(),
            rows: t.warp.rows,
            columns: t.warp.columns,
            quad: t.warp.quad,
            enabled: t.enabled,
            points: t.warp.points.iter().map(|p| [p.x, p.y]).collect(),
            appearance: AppearanceWire::from(&t.appearance),
        });
    }
    for (part, b) in rotations.values() {
        transforms_wire.push(TransformWire {
            rotation_scale_unit: (b.scale_unit != 1.).then_some(b.scale_unit),
            original_shape: b.original_shape.as_deref().cloned().map(Into::into),
            bezier: None,
            warp_authoring: None,
            id: b.id.clone(),
            runtime_id: b.runtime_id.clone(),
            name: b.name.clone(),
            part_id: part.as_ref().map_or("", |p| p.as_str()).to_string(),
            geometry_parent: parent(b.parent_id.as_ref()),
            legacy_parent: Present::Absent,
            kind: 1,
            base_angle: b.base_angle,
            rotation: b.setup.into(),
            rows: 1,
            columns: 1,
            quad: true,
            enabled: b.enabled,
            points: vec![],
            appearance: AppearanceWire::from(&b.setup.appearance),
        });
    }

    let ranks: std::collections::HashMap<_, _> = document
        .spatial_order()?
        .into_iter()
        .enumerate()
        .map(|(i, id)| (id, i))
        .collect();
    transforms_wire.sort_by_key(|t| ranks[&t.id]);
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
        let layout = zipzi_core::function::GridLayout::new(&sb.axes);
        let mut keyforms_wire = Vec::new();
        for i in 0..sb.track.len() {
            let mut f = SceneKeyformWire {
                samples: layout.sample_ids(i).unwrap(),
                bone_local: None,
                bezier: None,
                positions: vec![],
                rotation: BoneLocal::default().into(),
                appearance: Some(AppearanceWire::from(&Default::default())),
                draw_order: 0.,
            };
            match &sb.track {
                SceneTrack::Part { keyforms, .. } => {
                    f.samples = keyforms[i].samples.clone();
                    f.draw_order = keyforms[i].draw_order;
                }
                SceneTrack::Properties(table) => {
                    f.appearance = Some(AppearanceWire::from(
                        &table.appearance(i, Default::default()),
                    ));
                    match &table.target {
                        SpaceParentId::Bone(id) => {
                            let p = table.bone_local(i, Default::default())?;
                            if rotations.contains_key(id) {
                                f.rotation = p.into();
                            } else {
                                f.bone_local = Some(p.into());
                            }
                        }
                        SpaceParentId::Warp(_) => {
                            let w = &table.lattices().unwrap()[i];
                            f.bezier = w.bezier.clone();
                            f.positions = w.positions.iter().map(|p| [p.x, p.y]).collect();
                        }
                    }
                }
            }
            keyforms_wire.push(f);
        }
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
            DeltaKeyforms::Bone(forms) => DeltaKeyformsWire::Rotation(
                forms
                    .iter()
                    .map(|f| DeltaBoneKeyformWire {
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
        format_version: 48,
        document: DocumentWire {
            skeletal: {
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
                    bones: native,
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
                Present::Present(old::Preferences {
                    current: document.editor_state().clone(),
                    ..Default::default()
                })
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
