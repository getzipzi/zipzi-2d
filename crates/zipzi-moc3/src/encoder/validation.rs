use std::collections::HashMap;

use zipzi_core::evaluation::{evaluate_frame, DrawableFrame};
use zipzi_core::state::DocumentState;
use zipzi_core::types::{BlendShapeTargetKind, Status};

use super::helpers::is_representable;
use super::Moc3ExportVersion;

/// Inspect native model dependencies without evaluating the model or reading images.
pub fn check_native_model(doc: &DocumentState) -> Result<(), Status> {
    let issues = model_issues(doc);
    let Some(first) = issues.first() else {
        return Ok(());
    };
    let code = if first.native {
        "SKELETAL_MODEL_NOT_REPRESENTABLE"
    } else {
        first.code
    };
    let messages = issues
        .iter()
        .take_while(|i| i.native || i.code == "TEXTURE_SAMPLING_NOT_REPRESENTABLE")
        .map(|i| i.message.as_str())
        .collect::<Vec<_>>();
    Err(Status::error(
        code,
        if messages.is_empty() {
            first.message.clone()
        } else {
            messages.join("\n")
        },
    ))
}

pub struct ModelIssue {
    pub object: String,
    pub code: &'static str,
    pub message: String,
    pub related: Vec<String>,
    native: bool,
}

pub fn model_issues(doc: &DocumentState) -> Vec<ModelIssue> {
    let mut issues: Vec<_> = zipzi_core::cubism::model_blockers(doc)
        .into_iter()
        .map(|i| ModelIssue {
            object: i.object.into(),
            code: i.code,
            message: format!("MOC3 {}: {}", i.object, i.detail),
            related: vec![],
            native: true,
        })
        .collect();
    let mut add = |id: &str, code, message, related| {
        issues.push(ModelIssue {
            object: id.into(),
            code,
            message,
            related,
            native: false,
        })
    };
    for id in doc.mesh_order() {
        if doc.mesh(id).unwrap().texture_repeat.is_some() {
            add(
                id,
                "TEXTURE_SAMPLING_NOT_REPRESENTABLE",
                format!("MOC3 cannot store the texture addressing override on mesh {id}"),
                vec![],
            );
        }
    }
    for o in doc.scene_export_omissions() {
        add(
            &o.id,
            "SCENE_NEEDS_CONFIGURATION",
            format!("{}: {:?}; {:?}", o.id, o.reason, o.chain),
            o.chain,
        );
    }
    for o in doc.binding_export_omissions() {
        add(
            &o.object_id,
            if o.code == "ZERO_AXIS_BINDING" {
                "ZERO_AXIS_BINDING_NOT_REPRESENTABLE"
            } else {
                "NEEDS_CONFIGURATION"
            },
            format!("{}: {}", o.object_id, o.code),
            o.dependency.into_iter().collect(),
        );
    }
    if doc.mesh_order().is_empty() {
        add(
            "model",
            "EMPTY_MODEL",
            "At least one mesh is required".into(),
            vec![],
        );
    }
    for id in doc.mesh_order() {
        if doc.mesh(id).unwrap().vertex_ids.len() > 65536 {
            add(
                id,
                "CAPACITY",
                format!("{id}.vertex_ids: at most 65536 vertices"),
                vec![],
            );
        }
    }
    let mut check = |id: &str, runtime_id: &str| {
        if !is_representable(runtime_id) {
            add(
                id,
                "UNREPRESENTABLE_ID",
                format!("{id}.runtime_id: requires 1..63 printable ASCII bytes"),
                vec![],
            );
        }
    };
    for id in doc.mesh_order() {
        check(id, &doc.mesh(id).unwrap().runtime_id);
    }
    for id in doc.parameter_order() {
        check(id, &doc.parameter(id).unwrap().runtime_id);
    }
    for id in doc.part_order() {
        check(id, &doc.part(id).unwrap().runtime_id);
    }
    for id in doc.transform_order() {
        check(id, &doc.transform(id).unwrap().runtime_id);
    }
    for id in doc.bone_order() {
        check(id, &doc.bone(id).unwrap().runtime_id);
    }
    for id in doc.glue_order() {
        check(id, &doc.glue(id).unwrap().runtime_id);
    }
    for id in doc.offscreen_order() {
        check(id, &doc.offscreen(id).unwrap().runtime_id);
    }
    issues
}

pub fn requires_v53(doc: &DocumentState) -> bool {
    doc.offscreen_order().len() > 0
        || doc
            .mesh_order()
            .iter()
            .any(|id| doc.mesh(id).and_then(|m| m.raw_blend_mode).is_some())
        || doc.blend_binding_order().iter().any(|id| {
            doc.blend_binding(id)
                .map(|b| b.target_kind == BlendShapeTargetKind::Offscreen)
                .unwrap_or(false)
        })
}

pub(super) fn validate_preflight(
    doc: &DocumentState,
    target_version: Moc3ExportVersion,
) -> Result<(u8, DrawableFrame), Status> {
    check_native_model(doc)?;
    let has_v53_features = requires_v53(doc);
    let export_version = match target_version {
        Moc3ExportVersion::V50 => {
            if has_v53_features {
                return Err(Status::error(
                    "INCOMPATIBLE_EXPORT_VERSION",
                    "Cannot export to MOC3 5.0: document contains Cubism 5.3 features (offscreens or extended blend modes)",
                ));
            }
            5
        }
        Moc3ExportVersion::V53 => 6,
        Moc3ExportVersion::Auto => {
            if has_v53_features {
                6
            } else {
                5
            }
        }
    };

    let mut frame = DrawableFrame::default();
    let s = evaluate_frame(doc, &HashMap::new(), &mut frame);
    if !s.is_ok() {
        return Err(s);
    }

    if frame.drawables.is_empty() {
        return Err(Status::error(
            "EMPTY_MODEL",
            "At least one mesh is required",
        ));
    }
    Ok((export_version, frame))
}

#[cfg(test)]
mod authoring_tests {
    use super::*;
    #[test]
    fn zero_axis_binding_is_rejected_before_runtime_encoding() {
        use zipzi_core::{Canvas, Mesh, MeshBinding};
        let id = |n: u32| format!("00000000-0000-4000-8000-{n:012x}");
        let mut d = DocumentState::new(id(1), Canvas::default().into())
            .unwrap()
            .builder();
        d.create_asset(zipzi_core::state::AssetRecord {
            id: id(2),
            name: String::new(),
            content: zipzi_core::state::AssetContent::Image {
                resource: zipzi_core::state::ResourceKey::new(),
                width: 1,
                height: 1,
            },
        })
        .unwrap();
        assert!(d
            .create_mesh(Mesh {
                id: id(3),
                runtime_id: id(3),
                texture_asset_id: (id(2)).into(),
                ..Default::default()
            })
            .is_ok());
        assert!(d
            .create_binding(MeshBinding {
                id: id(4),
                mesh_id: id(3),
                ..Default::default()
            })
            .is_ok());
        let d = d.freeze().unwrap().state;
        let error = validate_preflight(&d, Moc3ExportVersion::Auto).unwrap_err();
        assert_eq!(error.code, "ZERO_AXIS_BINDING_NOT_REPRESENTABLE");
    }
}
