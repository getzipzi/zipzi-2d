use super::*;
impl Model<'_> {
    pub fn scene_field(&self, id: &str, field: SceneField) -> Result<SceneFieldValue, Status> {
        use SceneField as F;
        use SceneFieldValue as V;
        let m = self.get_mesh(id);
        let t = self.get_transform(id);
        let b = self.content.bones.get(id).map(|r| &r.bone);
        let o = self.get_offscreen(id);
        let g = self.get_glue(id);
        macro_rules! common {
            ($field:ident; $($owner:ident),+) => {
                None $(.or_else(|| $owner.map(|v| &v.$field)))+
            };
        }
        let result = match field {
            F::Label => common!(name; m, t, b, o, g).cloned().map(V::Label),
            F::RuntimeId => common!(runtime_id; m, t, b, o, g)
                .cloned()
                .map(V::RuntimeId),
            F::Enabled => common!(enabled; m, t, b, o).copied().map(V::Enabled),
            F::Appearance => common!(appearance; m, t)
                .or_else(|| b.map(|v| &v.setup.appearance))
                .copied()
                .map(V::Appearance),
            F::Texture => m.map(|v| V::Texture(v.texture_asset_id.clone())),
            F::Masks => common!(masks; m, o).cloned().map(V::Masks),
            F::MeshDrawing => m.map(|v| V::MeshDrawing {
                draw_order: v.draw_order,
                blend_mode: v.blend_mode,
                raw_blend_mode: v.raw_blend_mode,
                double_sided: v.double_sided,
                inverted_mask: v.inverted_mask,
            }),
            F::Warp => t.map(|t| t.warp.clone()).map(V::Warp),
            F::GlueEndpoints => g.map(|v| V::GlueEndpoints {
                a: v.mesh_a_id.clone(),
                b: v.mesh_b_id.clone(),
            }),
            F::GlueIntensity => g.map(|v| V::GlueIntensity(v.intensity)),
            F::Offscreen => o.map(|v| V::Offscreen {
                blend_mode: v.blend_mode,
                flags: v.flags,
                keyforms: v.keyforms.clone(),
                part_keyform_indices: v.part_keyform_indices.clone(),
            }),
            F::Context => (m.is_some() || t.is_some() || b.is_some() || o.is_some() || g.is_some())
                .then(|| V::Context {
                    part_id: self.organization_owner(id).map(str::to_owned),
                    parent_id: self
                        .scene_deformer_parent(id)
                        .filter(|id| !id.is_empty())
                        .map(str::to_owned),
                }),
        };
        result.ok_or_else(|| Status::error("WRONG_SCENE_FIELD", format!("{id}: {field:?}")))
    }
    pub(super) fn validate_scene_field(
        &self,
        id: &str,
        value: &SceneFieldValue,
        clear_pairs: bool,
    ) -> Result<(), Status> {
        use SceneFieldValue as V;
        self.scene_field(id, value.field())?;
        match value {
            V::Label(_) => Ok(()),
            V::RuntimeId(runtime) => {
                if runtime.is_empty() {
                    return Err(Status::error("INVALID_ID", "Runtime ID cannot be empty"));
                }
                let order = if self.get_mesh(id).is_some() {
                    self.mesh_order()
                } else if self.get_transform(id).is_some() || self.content.bones.contains_key(id) {
                    if self.spatial_bone_ids().any(|other| {
                        other != id
                            && self.content.bones.get(other).unwrap().bone.runtime_id == *runtime
                    }) {
                        return Err(Status::error("DUPLICATE_RUNTIME_ID", runtime));
                    }
                    self.transform_order()
                } else if self.get_offscreen(id).is_some() {
                    self.offscreen_order()
                } else {
                    self.glue_order()
                };
                if order.iter().any(|other| {
                    other != id
                        && self
                            .scene_field(other, SceneField::RuntimeId)
                            .is_ok_and(|v| v == *value)
                }) {
                    Err(Status::error("DUPLICATE_RUNTIME_ID", runtime))
                } else {
                    Ok(())
                }
            }
            V::Enabled(_) => Ok(()),
            V::Appearance(appearance) => validate_appearance(appearance, id).into_result(),
            V::Texture(target) => {
                target.validate().into_result()?;
                if target
                    .resolved_id()
                    .is_some_and(|target| !self.content.assets.contains_key(target))
                {
                    Err(Status::error("MISSING_ASSET", target.as_str()))
                } else {
                    Ok(())
                }
            }
            V::Masks(masks) => {
                let mut seen = HashSet::new();
                for mask in masks {
                    if self.get_mesh(mask).is_none() {
                        return Err(Status::error("MISSING_MESH", mask));
                    }
                    if !seen.insert(mask) {
                        return Err(Status::error("INVALID_MASK", id));
                    }
                }
                Ok(())
            }
            V::MeshDrawing { draw_order, .. } => match draw_order {
                Some(value) => validate_draw_order(*value, id).into_result(),
                None => Ok(()),
            },
            V::Warp(data) => {
                let mut next = self.get_transform(id).unwrap().clone();
                if self.warp_binding(id).is_some()
                    || self.iter_blend_bindings_for_target(id).next().is_some()
                {
                    let old = &next.warp;
                    if (old.rows, old.columns) != (data.rows, data.columns) {
                        return Err(Status::error(
                            "KEYFORMS_REQUIRED",
                            "Use the Warp grid conversion with all keyforms",
                        ));
                    }
                }
                next.warp = data.clone();
                self.validate_transform(&next).into_result()
            }
            V::GlueEndpoints { a, b } => {
                let mut next = self.get_glue(id).unwrap().clone();
                next.mesh_a_id = a.clone();
                next.mesh_b_id = b.clone();
                if clear_pairs {
                    next.pairs.clear();
                }
                self.validate_glue(&next).into_result()
            }
            V::GlueIntensity(value) => {
                if value.is_finite() {
                    Ok(())
                } else {
                    Err(Status::error("INVALID_INTENSITY", id))
                }
            }
            V::Offscreen {
                blend_mode,
                flags,
                keyforms,
                part_keyform_indices,
            } => {
                let mut next = self.get_offscreen(id).unwrap().clone();
                next.blend_mode = *blend_mode;
                next.flags = *flags;
                next.keyforms = keyforms.clone();
                next.part_keyform_indices = part_keyform_indices.clone();
                self.validate_offscreen(&next).into_result()
            }
            V::Context { .. } => Err(Status::error(
                "EXPLICIT_RELATION_EDIT_REQUIRED",
                "Use organization, reparent or Offscreen transfer commands",
            )),
        }
    }
    pub(crate) fn scene_field_delta(
        &self,
        id: &str,
        value: &SceneFieldValue,
        clear_pairs: bool,
    ) -> Delta {
        if let Some(record) = self.content.bones.get(id) {
            let mut bone = record.bone.clone();
            match value {
                SceneFieldValue::Label(v) => bone.name.clone_from(v),
                SceneFieldValue::RuntimeId(v) => bone.runtime_id.clone_from(v),
                SceneFieldValue::Enabled(v) => bone.enabled = *v,
                SceneFieldValue::Appearance(v) => bone.setup.appearance = *v,
                _ => unreachable!("only validated Bone fields can be installed"),
            }
            return Delta {
                bones: vec![bone],
                ..Default::default()
            };
        }
        let mut meshes: HashMap<_, _> = self
            .get_mesh(id)
            .cloned()
            .map(|v| (v.id.clone(), v))
            .into_iter()
            .collect();
        let mut transforms: HashMap<_, _> = self
            .get_transform(id)
            .cloned()
            .map(|v| (v.id.clone(), v))
            .into_iter()
            .collect();
        let mut offscreens: HashMap<_, _> = self
            .get_offscreen(id)
            .cloned()
            .map(|v| (v.id.clone(), v))
            .into_iter()
            .collect();
        let mut glues: HashMap<_, _> = self
            .get_glue(id)
            .cloned()
            .map(|v| (v.id.clone(), v))
            .into_iter()
            .collect();
        let mut removed = vec![];
        use SceneFieldValue as V;
        macro_rules! common {
            ($field:ident, $value:expr; $first:ident $(, $rest:ident)*) => {
                if let Some(v) = $first.get_mut(id) { v.$field = $value; }
                $(else if let Some(v) = $rest.get_mut(id) { v.$field = $value; })*
            };
        }
        match value {
            V::Label(name) => {
                common!(name, name.clone(); meshes, transforms, offscreens, glues);
            }
            V::RuntimeId(runtime) => {
                common!(runtime_id, runtime.clone(); meshes, transforms, offscreens, glues);
            }
            V::Enabled(enabled) => {
                common!(enabled, *enabled; meshes, transforms, offscreens);
            }
            V::Appearance(appearance) => {
                common!(appearance, *appearance; meshes, transforms);
            }
            V::Texture(target) => meshes.get_mut(id).unwrap().texture_asset_id = target.clone(),
            V::Masks(masks) => {
                common!(masks, masks.clone(); meshes, offscreens);
            }
            V::MeshDrawing {
                draw_order,
                blend_mode,
                raw_blend_mode,
                double_sided,
                inverted_mask,
            } => {
                let m = meshes.get_mut(id).unwrap();
                m.draw_order = *draw_order;
                m.blend_mode = *blend_mode;
                m.raw_blend_mode = *raw_blend_mode;
                m.double_sided = *double_sided;
                m.inverted_mask = *inverted_mask;
            }
            V::Warp(data) => transforms.get_mut(id).unwrap().warp = data.clone(),
            V::GlueEndpoints { a, b } => {
                let g = glues.get_mut(id).unwrap();
                g.mesh_a_id = a.clone();
                g.mesh_b_id = b.clone();
                if clear_pairs {
                    for pair in &g.pairs {
                        removed.push(pair.id.clone());
                    }
                    g.pairs.clear();
                }
            }
            V::GlueIntensity(intensity) => glues.get_mut(id).unwrap().intensity = *intensity,
            V::Offscreen {
                blend_mode,
                flags,
                keyforms,
                part_keyform_indices,
            } => {
                let os = offscreens.get_mut(id).unwrap();
                os.blend_mode = *blend_mode;
                os.flags = *flags;
                os.keyforms = keyforms.clone();
                os.part_keyform_indices = part_keyform_indices.clone();
            }
            V::Context { .. } => unreachable!("Read-only context is never installed"),
        }
        Delta {
            meshes: meshes.into_values().collect(),
            transforms: transforms.into_values().collect(),
            offscreens: offscreens.into_values().collect(),
            glues: glues.into_values().collect(),
            removed,
            ..Default::default()
        }
    }
}
