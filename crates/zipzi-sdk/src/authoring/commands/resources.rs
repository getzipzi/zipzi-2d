use super::*;
use zipzi_core::{document::EditorState, SceneReference};
impl Commands<'_> {
    pub fn edit_resource(
        &mut self,
        edit: zipzi_core::document::ResourceEdit,
    ) -> Result<(), Status> {
        self.run(|this| this.builder.edit_resource(edit))
    }
    pub fn edit_attachment(&mut self, edit: AttachmentEdit) -> Result<(), Status> {
        self.run(|this| this.builder.edit_attachment(edit))
    }
    pub fn replace_editor_state(&mut self, state: EditorState) -> Result<(), Status> {
        self.run(|this| this.builder.replace_editor_state(state))
    }
    pub fn duplicate_asset(
        &mut self,
        source: &str,
        id: String,
        name: String,
    ) -> Result<(), Status> {
        self.run(|this| this.builder.duplicate_asset(source, id, name))
    }
    pub fn delete_asset(
        &mut self,
        id: &str,
        replacement: Option<SceneReference>,
    ) -> Result<(), Status> {
        self.run(|this| this.builder.delete_asset(id, replacement))
    }
    pub fn reorder_assets(&mut self, order: Vec<String>) -> Result<(), Status> {
        self.run(|this| this.builder.reorder_assets(order))
    }
    pub fn clear_image(&mut self, id: &str) -> Result<(), Status> {
        self.run(|this| {
            this.unlocked(id)?;
            let mut asset = this
                .builder
                .asset(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_ASSET", id))?;
            asset.content = AssetContent::Empty;
            this.builder.replace_asset(asset)
        })
    }
}

impl Commands<'_> {
    pub fn edit_document(
        &mut self,
        edit: zipzi_core::document::DocumentAuthoringEdit,
    ) -> Result<zipzi_core::state::DocumentOutcome, Status> {
        self.run(|this| this.builder.edit_document(edit))
    }
}

impl Commands<'_> {
    pub fn patch_property(
        &mut self,
        patch: zipzi_core::state::PropertyPatch,
    ) -> Result<(), Status> {
        self.run(|this| this.builder.patch_property(patch))
    }
}

impl Commands<'_> {
    /// Import a Spine JSON or binary skeleton, atlas, registered motions and their native channels.
    /// Supply each page's original pixels. PMA pages get a separate straight-alpha asset
    /// so other meshes using the supplied asset retain their original texture.
    pub fn import_spine(
        &mut self,
        part: zipzi_core::PartId,
        data: impl AsRef<[u8]>,
        atlas: &str,
        pages: &HashMap<String, String>,
    ) -> Result<std::collections::BTreeMap<String, zipzi_animation::skeletal::SkeletalClip>, Status>
    {
        self.run(|this| {
            this.unlocked(part.as_str())?;
            let data = data.as_ref();
            let textures = zipzi_project::spine::prepare_existing_atlas(
                this.builder,
                this.resources,
                data,
                atlas,
                pages,
            )?;
            let clips = zipzi_spine::import_animation(this.builder, part, data, &textures.regions)?;
            if !textures.images.is_empty() {
                this.resources.extend_images(textures.images);
            }
            Ok(clips)
        })
    }
}

impl Commands<'_> {
    /// Edit a bone's setup pose as a native, undoable document mutation.
    pub fn set_bone_setup(
        &mut self,
        id: &str,
        local: zipzi_core::skeleton::BoneLocal,
    ) -> Result<(), Status> {
        self.run(|this| {
            let mut bone = this
                .builder
                .bone(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_BONE", id))?;
            bone.setup = local;
            this.builder.replace_bone(bone, None)
        })
    }

    /// Change the authored setup while retaining identity and parent space.
    pub fn set_bone_definition(&mut self, value: zipzi_core::skeleton::Bone) -> Result<(), Status> {
        self.set_bone_properties(value, None)
    }

    /// Atomically edit a bone and, when supplied, its viewport appearance.
    pub fn set_bone_properties(
        &mut self,
        value: zipzi_core::skeleton::Bone,
        display: Option<zipzi_core::skeleton::BoneDisplay>,
    ) -> Result<(), Status> {
        self.run(|this| this.builder.replace_bone(value, display))
    }
    /// Append a bone to the part's rig, creating the rig with its first root.
    pub fn create_bone_segment(
        &mut self,
        part: zipzi_core::PartId,
        spec: zipzi_contract::kernel_commands::BoneSegmentSpec,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        self.run(|this| {
            let doc = this.read_document()?;
            let parent = spec
                .parent
                .as_ref()
                .and_then(zipzi_core::SpaceParentId::bone_id)
                .map(|id| {
                    zipzi_core::evaluation::bone_world_at(&doc, id, &spec.context.parameter_values)?
                        .ok_or_else(|| Status::error("MISSING_BONE", id))
                })
                .transpose()?;
            this.create_bone_segment_in_pose(part, spec, parent, limits, control)
        })
    }
    /// Use the parent basis captured with the displayed endpoints of an interactive gesture.
    pub fn create_bone_segment_in_pose(
        &mut self,
        part: zipzi_core::PartId,
        spec: zipzi_contract::kernel_commands::BoneSegmentSpec,
        parent: Option<zipzi_core::skeleton::BoneWorld>,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        use zipzi_core::{
            document::{ReparentEdit, ReparentStrategy, SceneEdit},
            skeleton::{Bone, BoneLocal},
        };
        self.run(|this| {
            control.check()?;
            if matches!(spec.parent, Some(zipzi_core::SpaceParentId::Bone(_))) != parent.is_some() {
                return Err(Status::error(
                    "MISSING_PARENT_POSE",
                    "Supply the basis of the selected parent",
                ));
            }
            let doc = this.read_document()?;
            for id in &spec.meshes {
                let mesh = doc
                    .mesh(id)
                    .ok_or_else(|| Status::error("MISSING_MESH", id))?;
                if mesh.skinning.is_some() || doc.slot_member(id).is_some() {
                    return Err(Status::error(
                        "BOUND_MESH",
                        "Weighted meshes and Slot members require explicit rig editing",
                    ));
                }
            }
            let local = |p| match parent {
                None => Ok(p),
                Some(world) => world.inverse_point(p).ok_or_else(|| {
                    Status::error(
                        "SINGULAR_BONE",
                        "Cannot draw in the parent bone's pose space",
                    )
                }),
            };
            let [x, y] = local(spec.endpoints[0])?;
            let [tx, ty] = local(spec.endpoints[1])?;
            let length = (tx - x).hypot(ty - y) as f32;
            let mut setup = BoneLocal {
                x,
                y,
                rotation: (ty - y).atan2(tx - x).to_degrees() as f32,
                ..Default::default()
            };
            if !(setup.is_finite() && length.is_finite()) {
                return Err(Status::error(
                    "NON_FINITE",
                    "Bone endpoints must define a finite segment",
                ));
            }
            let mut inherit = zipzi_core::skeleton::Inherit::Normal;
            if let Some(zipzi_core::SpaceParentId::Warp(w)) = &spec.parent {
                inherit = zipzi_core::skeleton::Inherit::Direction;
                let space = zipzi_core::evaluation::MeshParentSpace::new(
                    &doc,
                    w,
                    &spec.context.parameter_values,
                )?;
                let prototype = Bone {
                    id: spec.id.clone(),
                    inherit,
                    ..Default::default()
                };
                setup = space.bone_from_canvas(
                    &prototype,
                    setup,
                    BoneLocal {
                        x: 0.5,
                        y: 0.5,
                        ..Default::default()
                    },
                )?;
            }
            this.create_bone(
                Some(part),
                Bone {
                    id: spec.id.clone(),
                    name: spec.name,
                    parent_id: spec.parent,
                    length,
                    setup,
                    surface_anchor: None,
                    motion_space: None,
                    inherit,
                    ..Default::default()
                },
            )?;
            if !spec.meshes.is_empty() {
                let tolerance = zipzi_core::document::DeletionTolerance::default();
                let edit = ReparentEdit {
                    strategy: ReparentStrategy::PreserveParameterDomain,
                    context: Some(spec.context),
                    tolerance: tolerance.absolute,
                    relative_tolerance: tolerance.relative,
                    ..ReparentEdit::keep_local(spec.meshes, spec.id)
                };
                this.edit_scene(SceneEdit::Reparent { edit }, limits, control)?;
            }
            Ok(())
        })
    }
    pub fn create_bone(
        &mut self,
        part: Option<zipzi_core::PartId>,
        bone: zipzi_core::skeleton::Bone,
    ) -> Result<(), Status> {
        self.run(|this| this.builder.create_bone(part, bone))
    }

    pub fn reorder_siblings(
        &mut self,
        projection: zipzi_contract::document::HierarchyProjection,
        ids: &[String],
        anchor: &str,
        after: bool,
    ) -> Result<(), Status> {
        self.run(|this| {
            this.builder
                .reorder_siblings(projection, ids, anchor, after)
        })
    }

    /// Copy a bone and its direct bone descendants into the same Part.
    pub fn duplicate_bone_subtree(&mut self, id: &str) -> Result<String, Status> {
        self.run(|this| this.builder.duplicate_bone_subtree(id))
    }

    pub fn move_bone_subtree(
        &mut self,
        id: &str,
        part: zipzi_core::PartId,
        parent: Option<zipzi_core::SpaceParentId>,
    ) -> Result<(), Status> {
        self.run(|this| this.builder.move_bone_subtree(id, part, parent))
    }

    pub fn dissolve_bone(
        &mut self,
        id: &str,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        self.run(|this| this.builder.dissolve_bone(id, limits, control))
    }

    pub fn reparent_bone(
        &mut self,
        id: &str,
        parent: Option<zipzi_core::SpaceParentId>,
        parameter_values: zipzi_contract::evaluation::PreviewValues,
    ) -> Result<(), Status> {
        self.run(|this| this.builder.reparent_bone(id, parent, parameter_values))
    }

    pub fn set_setup_skins(&mut self, skins: Vec<String>) -> Result<(), Status> {
        self.run(|this| this.builder.set_setup_skins(skins))
    }
}
