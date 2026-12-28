//! Released layouts used transform-only identifiers alongside an independent
//! skeleton. Validate a reference in its source namespace before changing it.
use super::types::{RotationPoseWire, SceneBindingWire, TransformWire};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use zipzi_core::{
    document::EditorState,
    skeleton::{
        Bone, BoneChannel, BoneDisplay, BoneLocal, BoneRecord, Inherit, MotionSpace, SurfaceAnchor,
    },
    state::OwnedDocument,
    Appearance, BindingAxis, DeformerOriginal, DeformerOriginalShape, DeformerOriginalSnapshot,
    DeformerOriginalSource, PartId, PartKeyform, SceneBinding, SceneTrack, ShapeSamples,
    SpaceParentId, Status, Transform, Vec2, WarpShape, WarpTransform,
};

#[derive(Serialize, Deserialize, Default)]
pub(super) struct Preferences {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rotation_bone_lengths: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rotation_bone_reference_scales: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rotation_bone_angle_offsets: BTreeMap<String, f32>,
    #[serde(flatten)]
    pub current: EditorState,
}

#[derive(Serialize, Deserialize, PartialEq)]
pub(super) struct Record {
    pub part_id: PartId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skin_required: bool,
    pub display: Option<BoneDisplay>,
    pub bone: NativeBone,
}
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct NativeBone {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub length: f32,
    pub inherit: Inherit,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_space: Option<MotionSpace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_anchor: Option<Anchor>,
    pub setup: Local,
}
#[derive(Serialize, Deserialize, PartialEq)]
pub(super) struct Anchor {
    pub transform_id: String,
    pub point: [f32; 2],
    pub orient: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Local {
    // v47/v48 native translations were f32, unlike rotation pivots. Round
    // decimal JSON to the original type before widening to current columns.
    pub x: f32,
    pub y: f32,
    pub rotation: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub shear_x: f32,
    pub shear_y: f32,
}
impl From<Local> for BoneLocal {
    fn from(p: Local) -> Self {
        Self {
            x: f64::from(p.x),
            y: f64::from(p.y),
            rotation: p.rotation,
            scale_x: p.scale_x,
            scale_y: p.scale_y,
            shear_x: p.shear_x,
            shear_y: p.shear_y,
            ..Self::default()
        }
    }
}
impl TryFrom<Record> for BoneRecord {
    type Error = Status;
    fn try_from(r: Record) -> Result<Self, Status> {
        let b = r.bone;
        if b.inherit == Inherit::Direction {
            return Err(Status::error(
                "INVALID_PROJECT",
                "Invalid legacy Bone inheritance",
            ));
        }
        Ok(Self {
            part_id: Some(r.part_id),
            skin_required: r.skin_required,
            display: r.display,
            bone: Bone {
                id: b.id,
                name: b.name,
                parent_id: b.parent_id.map(SpaceParentId::Bone),
                length: b.length,
                inherit: b.inherit,
                motion_space: b.motion_space.map(Into::into),
                surface_anchor: b.surface_anchor.map(|a| {
                    SurfaceAnchor {
                        source: SpaceParentId::Warp(a.transform_id),
                        point: a.point,
                        orient: a.orient,
                    }
                    .into()
                }),
                setup: b.setup.into(),
                ..Bone::default()
            },
        })
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Original {
    pub auto_update: bool,
    pub first_key_seen: bool,
    pub snapshot: Option<Snapshot>,
    pub capture_error: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Snapshot {
    pub source: DeformerOriginalSource,
    pub shape: Shape,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Shape {
    Warp {
        warp: WarpTransform,
        controller_canvas_exact: bool,
    },
    Rotation {
        pose: CanvasPose,
    },
}
#[derive(Serialize, Deserialize)]
pub(super) struct CanvasPose {
    pub origin: zipzi_core::PreciseVec2,
    pub angle: f32,
    pub scale: f32,
    pub reflect_x: bool,
    pub reflect_y: bool,
}
impl From<Original> for DeformerOriginal {
    fn from(o: Original) -> Self {
        Self {
            auto_update: o.auto_update,
            first_key_seen: o.first_key_seen,
            capture_error: o.capture_error,
            snapshot: o.snapshot.map(|s| DeformerOriginalSnapshot {
                source: s.source,
                shape: match s.shape {
                    Shape::Warp {
                        warp,
                        controller_canvas_exact,
                    } => DeformerOriginalShape::Warp {
                        warp,
                        controller_canvas_exact,
                    },
                    Shape::Rotation { pose: p } => DeformerOriginalShape::Bone {
                        pose: RotationPoseWire {
                            origin: [p.origin.x, p.origin.y],
                            angle: p.angle,
                            scale: p.scale,
                            reflect_x: p.reflect_x,
                            reflect_y: p.reflect_y,
                        }
                        .local(Default::default()),
                    },
                },
            }),
        }
    }
}
impl RotationPoseWire {
    pub(super) fn local(self, appearance: Appearance) -> BoneLocal {
        BoneLocal {
            x: self.origin[0],
            y: self.origin[1],
            rotation: self.angle,
            scale_x: self.scale,
            scale_y: self.scale,
            appearance,
            ..Default::default()
        }
    }
}

pub(super) struct Parents {
    native: HashSet<String>,
    rotations: HashSet<String>,
    warps: HashMap<String, (u32, u32)>,
}
fn unsupported_mirror(id: &str, location: &str) -> Status {
    Status::error(
        "UNSUPPORTED_FEATURE",
        format!("Rotation {id} uses unsupported reflection in {location}"),
    )
}

impl Parents {
    fn resolve(&self, parent: &mut SpaceParentId) -> Result<(), Status> {
        let id = parent.as_str();
        if id.is_empty()
            || matches!(parent, SpaceParentId::Bone(_)) != self.native.contains(id)
            || !self.native.contains(id)
                && !self.warps.contains_key(id)
                && !self.rotations.contains(id)
        {
            return Err(Status::error(
                "INVALID_PROJECT",
                format!("Invalid geometry parent: {id}"),
            ));
        }
        if self.rotations.contains(id) {
            *parent = SpaceParentId::Bone(id.to_owned());
        }
        Ok(())
    }

    pub(super) fn admit(
        input: &mut OwnedDocument,
        transforms: Vec<TransformWire>,
        version: u64,
        angle_offsets: &BTreeMap<String, f32>,
    ) -> Result<Self, Status> {
        let mut ids = Self {
            native: input
                .skeletal
                .bones
                .iter()
                .map(|r| r.bone.id.clone())
                .collect(),
            rotations: HashSet::new(),
            warps: HashMap::new(),
        };
        for t in &transforms {
            let unique = match t.kind {
                0 => {
                    ids.warps
                        .insert(t.id.clone(), (t.rows, t.columns))
                        .is_none()
                        && !ids.rotations.contains(&t.id)
                }
                1 => ids.rotations.insert(t.id.clone()) && !ids.warps.contains_key(&t.id),
                _ => return Err(Status::error("INVALID_PROJECT", "Unknown Transform kind")),
            };
            if !unique || ids.native.contains(&t.id) {
                return Err(Status::error("DUPLICATE_ID", &t.id));
            }
        }
        for r in &mut input.skeletal.bones {
            if let Some(parent) = &mut r.bone.parent_id {
                ids.resolve(parent)?;
            }
            if let Some(a) = &mut r.bone.surface_anchor {
                ids.resolve(&mut std::sync::Arc::make_mut(a).source)?;
            }
        }
        for m in &mut input.meshes {
            if let Some(p) = &mut m.parent_id {
                ids.resolve(p)?;
            }
        }
        for t in transforms {
            let mut parent_id = t.geometry_parent.into_parent(t.legacy_parent, version)?;
            if let Some(p) = &mut parent_id {
                ids.resolve(p)?;
            }
            let part_id = PartId::optional(t.part_id);
            if t.kind == 1 {
                if t.rotation.reflect_x || t.rotation.reflect_y {
                    return Err(unsupported_mirror(&t.id, "setup"));
                }
                if let Some(Shape::Rotation { pose }) = t
                    .original_shape
                    .as_ref()
                    .and_then(|o| o.snapshot.as_ref())
                    .map(|s| &s.shape)
                {
                    if pose.reflect_x || pose.reflect_y {
                        return Err(unsupported_mirror(&t.id, "original shape"));
                    }
                }
            }
            let original_shape = t.original_shape.map(Into::into);
            if t.kind == 1 {
                if t.warp_authoring.is_some() || t.bezier.is_some() {
                    return Err(Status::error("INVALID_PROJECT", &t.id));
                }
                input.skeletal.bones.push(BoneRecord {
                    part_id,
                    skin_required: false,
                    display: angle_offsets.get(&t.id).map(|&icon_rotation| BoneDisplay {
                        icon_rotation,
                        ..Default::default()
                    }),
                    bone: Bone {
                        id: t.id,
                        runtime_id: t.runtime_id,
                        name: t.name,
                        parent_id,
                        original_shape: original_shape.map(Into::into),
                        enabled: t.enabled,
                        part_visibility: true,
                        base_angle: t.base_angle,
                        scale_unit: t.rotation_scale_unit.unwrap_or(1.),
                        setup: t.rotation.local(t.appearance.into()),
                        inherit: Inherit::Direction,
                        length: 0.,
                        ..Bone::default()
                    },
                });
            } else {
                if t.rotation_scale_unit.is_some() {
                    return Err(Status::error(
                        "INVALID_ROTATION",
                        format!("{}.rotation_scale_unit", t.id),
                    ));
                }
                input.transforms.push(Transform {
                    id: t.id,
                    runtime_id: t.runtime_id,
                    name: t.name,
                    part_id,
                    parent_id,
                    original_shape,
                    enabled: t.enabled,
                    appearance: t.appearance.into(),
                    warp_skinning: None,
                    warp_authoring: t.warp_authoring,
                    warp: WarpTransform {
                        bezier: t.bezier,
                        rows: t.rows,
                        columns: t.columns,
                        quad: t.quad,
                        points: t.points.into_iter().map(|[x, y]| Vec2::new(x, y)).collect(),
                    },
                });
            }
        }
        Ok(ids)
    }

    pub(super) fn binding(&self, b: SceneBindingWire) -> Result<SceneBinding, Status> {
        let axes: Vec<_> = b.axes.into_iter().map(BindingAxis::from).collect();
        let native = self.native.contains(&b.target_id);
        let layout = zipzi_core::function::GridLayout::new(&axes);
        if layout.row_count()? != b.keyforms.len() {
            return Err(Status::error("INCOMPLETE_KEYFORMS", &b.id));
        }
        let mut ordered: Vec<_> = (0..b.keyforms.len()).map(|_| None).collect();
        for form in b.keyforms {
            if self.rotations.contains(&b.target_id)
                && (form.rotation.reflect_x || form.rotation.reflect_y)
            {
                return Err(unsupported_mirror(&b.target_id, "keyform"));
            }
            if form.bone_local.is_some() != native {
                return Err(Status::error(
                    "INVALID_PROJECT",
                    format!("Invalid bone keyforms for {}", b.target_id),
                ));
            }
            let slot = layout
                .column_slot(&form.samples)
                .ok_or_else(|| Status::error("INVALID_KEY_COMBINATION", &b.id))?;
            if ordered[slot].replace(form).is_some() {
                return Err(Status::error("DUPLICATE_KEYFORM", &b.id));
            }
        }
        let forms = ordered.into_iter().flatten();
        let track = if let Some(&(rows, columns)) = self.warps.get(&b.target_id) {
            SceneTrack::Properties(ShapeSamples::warp(
                b.target_id,
                rows,
                columns,
                forms.map(|f| {
                    (
                        WarpShape {
                            positions: f
                                .positions
                                .into_iter()
                                .map(|[x, y]| Vec2::new(x, y))
                                .collect(),
                            bezier: f.bezier,
                        },
                        f.appearance.map(Into::into).unwrap_or_default(),
                    )
                }),
            ))
        } else if self.rotations.contains(&b.target_id) {
            let poses: Vec<_> = forms
                .map(|f| {
                    f.rotation
                        .local(f.appearance.map(Into::into).unwrap_or_default())
                })
                .collect();
            SceneTrack::Properties(ShapeSamples::uniform_bone(b.target_id, &poses))
        } else if native {
            let poses: Vec<_> = forms.filter_map(|f| f.bone_local.map(Into::into)).collect();
            SceneTrack::Properties(ShapeSamples::bone(
                b.target_id,
                false,
                &BoneChannel::TRANSFORM,
                &poses,
            ))
        } else {
            SceneTrack::Part {
                target_id: b.target_id.into(),
                keyforms: forms
                    .map(|f| PartKeyform {
                        samples: f.samples,
                        keys: vec![],
                        draw_order: f.draw_order,
                    })
                    .collect(),
            }
        };
        Ok(SceneBinding {
            id: b.id,
            axes,
            track,
        })
    }
}
