//! Import versioned Spine skeleton data as native geometry, constraints, skins and skeletal motion channels.
mod atlas;
mod binary;
mod compat;
mod constraints;
pub mod export;
mod source;
pub use atlas::{atlas_pages, resolve_atlas_regions, UnmarkedAtlasAlpha};
pub use source::{binary_skeleton_stem, SpineSource};
mod clips;
mod merge_slots;
pub use clips::{
    import_animation, import_animation as import_fk_animation, import_animation_with_options,
    import_animation_with_region_visitor,
};
mod mesh;
mod properties;
mod regions;
pub use regions::{import_mesh_setup, import_mesh_setup as import_region_setup, ResolvedRegion};

// Spine screen blending of premultiplied colors is screen with source-over alpha.
const SCREEN_BLEND: u32 = 10;

use std::collections::HashMap;

use serde::Deserialize;
use zipzi_core::skeleton::{Bone, BoneLocal, BoneTree, Inherit};
use zipzi_core::Status;

#[derive(Deserialize)]
struct Source {
    skeleton: Header,
    bones: Vec<SourceBone>,
}

#[derive(Deserialize)]
struct Header {
    images: Option<String>,
    #[serde(rename = "referenceScale")]
    reference_scale: Option<f32>,
    spine: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SourceBone {
    name: String,
    parent: Option<String>,
    #[serde(default)]
    length: f32,
    #[serde(default)]
    x: f32,
    #[serde(default)]
    y: f32,
    #[serde(default)]
    rotation: f32,
    #[serde(default = "one")]
    scale_x: f32,
    #[serde(default = "one")]
    scale_y: f32,
    #[serde(default)]
    shear_x: f32,
    #[serde(default)]
    shear_y: f32,
    #[serde(default)]
    inherit: SourceInherit,
    #[serde(default)]
    skin: bool,
    icon_size: Option<f32>,
    icon_rotation: Option<f32>,
    #[serde(rename = "icon")]
    icon: Option<String>,
    #[serde(rename = "color")]
    color: Option<String>,
    #[serde(rename = "visible")]
    visible: Option<bool>,
}

fn one() -> f32 {
    1.
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum SourceInherit {
    #[default]
    Normal,
    OnlyTranslation,
    NoRotationOrReflection,
    NoScale,
    NoScaleOrReflection,
}

impl From<SourceInherit> for Inherit {
    fn from(source: SourceInherit) -> Self {
        match source {
            SourceInherit::Normal => Self::Normal,
            SourceInherit::OnlyTranslation => Self::OnlyTranslation,
            SourceInherit::NoRotationOrReflection => Self::NoRotationOrReflection,
            SourceInherit::NoScale => Self::NoScale,
            SourceInherit::NoScaleOrReflection => Self::NoScaleOrReflection,
        }
    }
}

/// Read the setup bones in source order, resolving parent names to stable bone IDs.
pub fn read_bone_tree(json: &str) -> Result<Vec<Bone>, Status> {
    let normalized = compat::normalize(json)?;
    let json = normalized.as_ref();
    let source: Source =
        serde_json::from_str(json).map_err(|e| Status::error("INVALID_SPINE", e.to_string()))?;
    decode_bones(source).map(|(bones, _, _)| bones)
}

type BoneDisplays = std::collections::BTreeMap<String, zipzi_core::skeleton::BoneDisplay>;
fn decode_bones(source: Source) -> Result<(Vec<Bone>, BoneTree, BoneDisplays), Status> {
    let mut version = source.skeleton.spine.split('.');
    if version.next() != Some("4") || version.next() != Some("3") {
        return Err(Status::error(
            "UNSUPPORTED_SPINE_VERSION",
            source.skeleton.spine,
        ));
    }
    let new_id = || uuid::Uuid::new_v4().to_string();
    let mut names = HashMap::with_capacity(source.bones.len());
    for (i, b) in source.bones.iter().enumerate() {
        if b.name.is_empty() || names.insert(b.name.clone(), new_id()).is_some() {
            return Err(Status::error(
                "INVALID_SPINE",
                format!("bones[{i}].name: empty or duplicate name {:?}", b.name),
            ));
        }
    }
    let mut displays = BoneDisplays::new();
    let mut bones = Vec::with_capacity(source.bones.len());
    for (i, b) in source.bones.into_iter().enumerate() {
        let parent_id = b
            .parent
            .map(|p| {
                names.get(&p).cloned().ok_or_else(|| {
                    Status::error("MISSING_PARENT_BONE", format!("bones[{i}].parent: {p}"))
                })
            })
            .transpose()?;
        let display = zipzi_core::skeleton::BoneDisplay {
            color: b
                .color
                .as_deref()
                .filter(|s| s.len() == 8)
                .and_then(|s| u32::from_str_radix(s, 16).ok()),
            icon: b.icon.unwrap_or_default(),
            icon_size: b.icon_size.unwrap_or(1.),
            icon_rotation: b.icon_rotation.unwrap_or(0.),
            hidden: b.visible == Some(false),
        };
        if display != Default::default() {
            displays.insert(names[&b.name].clone(), display);
        }
        bones.push(Bone {
            id: names[&b.name].clone(),
            name: b.name,
            parent_id: parent_id.map(zipzi_core::SpaceParentId::Bone),
            length: b.length,
            surface_anchor: None,
            motion_space: None,
            inherit: b.inherit.into(),
            setup: BoneLocal {
                x: b.x.into(),
                y: b.y.into(),
                rotation: b.rotation,
                scale_x: b.scale_x,
                scale_y: b.scale_y,
                shear_x: b.shear_x,
                shear_y: b.shear_y,
                ..Default::default()
            },
            ..Default::default()
        });
    }
    if bones.iter().filter(|bone| bone.parent_id.is_none()).count() != 1 {
        return Err(Status::error(
            "INVALID_BONE_ROOT",
            "A Spine skeleton requires exactly one root bone",
        ));
    }
    let tree = BoneTree::prepare(&bones)?;
    Ok((bones, tree, displays))
}

/// Attach the source's setup bones to an existing Part of an in-memory draft.
/// For a setup with mesh attachments and skins, use [`import_mesh_setup`].
pub fn import_setup_bones(
    builder: &mut zipzi_core::state::DocumentBuilder,
    part_id: zipzi_core::PartId,
    json: &str,
) -> Result<(), Status> {
    if builder
        .rig()
        .is_some_and(|skeleton| !skeleton.bones.is_empty())
    {
        return Err(Status::error(
            "RIG_ALREADY_EXISTS",
            "Document already has a skeletal rig",
        ));
    }
    if builder.part(part_id.as_str()).is_none() {
        return Err(Status::error("MISSING_PART", part_id.as_str()));
    }
    let normalized = compat::normalize(json)?;
    let json = normalized.as_ref();
    let source: Source =
        serde_json::from_str(json).map_err(|e| Status::error("INVALID_SPINE", e.to_string()))?;
    let required: Vec<_> = source.bones.iter().map(|b| b.skin).collect();
    let (bones, _, display) = decode_bones(source)?;
    let mut rig = zipzi_core::skeleton::Skeleton {
        bones,
        ..Default::default()
    };
    rig.bone_display = display;
    rig.skin_required = rig
        .bones
        .iter()
        .zip(required)
        .filter(|(_, required)| *required)
        .map(|(b, _)| b.id.clone())
        .collect();
    builder.admit_imported_skeleton(part_id, rig)
}
