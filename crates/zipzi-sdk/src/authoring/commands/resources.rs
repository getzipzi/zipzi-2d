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
            let mut resolved = std::borrow::Cow::Borrowed(pages);
            let mut converted = HashMap::new();
            for (name, pma) in zipzi_spine::atlas_pages(atlas)? {
                if !pma {
                    continue;
                }
                let asset = pages
                    .get(name)
                    .and_then(|id| this.builder.asset(id))
                    .ok_or_else(|| {
                        Status::error("INVALID_SPINE", format!("Unresolved atlas page {name}"))
                    })?;
                let AssetContent::Image { resource, .. } = asset.content else {
                    return Err(Status::error(
                        "INVALID_SPINE",
                        format!("Atlas page {name} requires an image"),
                    ));
                };
                let (id, _) = match converted.entry(resource) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let image = this
                            .resources
                            .image(resource)
                            .ok_or_else(|| Status::error("MISSING_RESOURCE", name))?
                            .unpremultiply()?;
                        let id = uuid::Uuid::new_v4().to_string();
                        this.builder.create_asset(AssetRecord {
                            id: id.clone(),
                            name: name.to_owned(),
                            content: AssetContent::Image {
                                resource: image.key(),
                                width: image.width(),
                                height: image.height(),
                            },
                        })?;
                        entry.insert((id, image))
                    }
                };
                resolved.to_mut().insert(name.to_owned(), id.clone());
            }
            let regions = zipzi_spine::resolve_atlas_regions(this.builder, atlas, &resolved)?;
            let clips = zipzi_spine::import_animation(this.builder, part, data, &regions)?;
            if !converted.is_empty() {
                *this.resources = this
                    .resources
                    .with_images(converted.into_values().map(|(_, image)| image));
            }
            Ok(clips)
        })
    }
    /// Compatibility entry point for callers that previously imported only FK clips.
    pub fn import_spine_fk(
        &mut self,
        part: zipzi_core::PartId,
        json: &str,
        atlas: &str,
        pages: &HashMap<String, String>,
    ) -> Result<std::collections::BTreeMap<String, zipzi_animation::skeletal::SkeletalClip>, Status>
    {
        self.import_spine(part, json, atlas, pages)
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
    pub fn create_bone(
        &mut self,
        part: zipzi_core::PartId,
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

    /// Change a native bone's parent and preserve its setup-space geometry.
    pub fn duplicate_bone_subtree(&mut self, id: &str) -> Result<String, Status> {
        self.run(|this| this.builder.duplicate_bone_subtree(id))
    }

    pub fn move_bone_subtree(
        &mut self,
        id: &str,
        part: zipzi_core::PartId,
        parent: Option<String>,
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

    pub fn reparent_bone(&mut self, id: &str, parent: Option<String>) -> Result<(), Status> {
        self.run(|this| this.builder.reparent_bone(id, parent))
    }

    pub fn set_setup_skins(&mut self, skins: Vec<String>) -> Result<(), Status> {
        self.run(|this| this.builder.set_setup_skins(skins))
    }
}
