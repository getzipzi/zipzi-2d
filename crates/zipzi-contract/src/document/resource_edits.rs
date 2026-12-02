#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
/// Document image-resource metadata and ordering edits; pixel preparation is separate.
pub enum ResourceEdit {
    /// Create an image asset without loaded content.
    Create {
        /// New stable UUID for this object; it must not conflict with an existing identity.
        id: String,
        /// Human-readable display name; use the stable ID for identity because names can change.
        name: String,
        /// Optional sibling ID before which to insert; None appends. The anchor must belong to
        /// the selected destination.
        before: Option<String>,
    },
    /// Rename an image only if its existing name matches the precondition.
    PatchName {
        /// Stable document object ID used by references; it is distinct from the exported
        /// runtime_id.
        id: String,
        /// Exact current field value used as an optimistic precondition; stale values reject
        /// the edit.
        expected: String,
        /// Human-readable display name; use the stable ID for identity because names can change.
        name: String,
    },
    /// Reorder selected image assets relative to an optional sibling anchor.
    Reorder {
        /// Ordered stable object IDs selected for this operation; visible names and row numbers
        /// are not identities.
        ids: Vec<String>,
        /// Optional sibling ID before which to insert; None appends. The anchor must belong to
        /// the selected destination.
        before: Option<String>,
    },
    /// Duplicate an existing image asset under a fresh identity.
    Duplicate {
        /// Stable ID of the existing source object to duplicate, not a filesystem path.
        source: String,
        /// New stable UUID for this object; it must not conflict with an existing identity.
        id: String,
        /// Human-readable display name; use the stable ID for identity because names can change.
        name: String,
        /// Optional sibling ID before which to insert; None appends. The anchor must belong to
        /// the selected destination.
        before: Option<String>,
    },
    /// None rejects deletion while referenced; a replacement redirects or detaches every user.
    Delete {
        /// Stable document object ID used by references; it is distinct from the exported
        /// runtime_id.
        id: String,
        /// None rejects deletion while referenced; a supplied reference redirects users to a
        /// resolved target or an unresolved/detached reference.
        replacement: Option<SceneReference>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
/// Optional resolved or unresolved document target in model3 metadata.
pub enum ModelTargetRef {
    /// No target is specified.
    Unspecified,
    /// Reference a stable document object ID.
    Resolved {
        /// Stable document ID of the object described or selected by this value.
        object_id: String,
    },
    /// Preserve an external runtime ID without inventing a document identity.
    Unresolved {
        /// External format/runtime identifier retained for import/export; not the document
        /// object ID.
        runtime_id: String,
    },
}
impl ModelTargetRef {
    pub fn object_id(&self) -> Option<&str> {
        match self {
            Self::Resolved { object_id } => Some(object_id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryOutput)]
/// Model3 parameter group and its ordered reference entries.
pub struct ModelParameterGroup {
    /// Stable document object ID used by references; it is distinct from the exported runtime_id.
    pub id: String,
    /// Human-readable display name; use the stable ID for identity because names can change.
    pub name: String,
    /// Ordered stable reference-entry records selecting model parameters; entry IDs are
    /// distinct from parameter IDs.
    pub parameters: Vec<ReferenceEntry<ModelTargetRef>>,
    #[serde(default)]
    /// Preserved opaque import/export extension fields; retain unknown keys when editing known
    /// fields.
    pub extensions: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryOutput)]
/// Model3 hit-area metadata and its mesh target.
pub struct ModelHitArea {
    /// Stable document object ID used by references; it is distinct from the exported runtime_id.
    pub id: String,
    /// Human-readable display name; use the stable ID for identity because names can change.
    pub name: String,
    /// Resolved mesh target or preserved unresolved mesh runtime identifier.
    pub mesh: ModelTargetRef,
    #[serde(default)]
    /// Preserved opaque import/export extension fields; retain unknown keys when editing known
    /// fields.
    pub extensions: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryOutput)]
/// Optional model3 export metadata, reference registrations and preserved extensions.
pub struct Model3Settings {
    /// Optional ordered model3 parameter groups; None preserves omission rather than an empty list.
    pub groups: Option<Vec<ModelParameterGroup>>,
    /// Optional model3 numeric layout map; None preserves omission and an empty map is
    /// explicitly empty.
    pub layout: Option<BTreeMap<String, f64>>,
    /// Optional ordered named hit-area records with stable mesh references; None preserves
    /// omission.
    pub hit_areas: Option<Vec<ModelHitArea>>,
    /// Optional model3 user-data attachment reference; None means the field was omitted.
    pub user_data: Option<AttachmentRef>,
    /// Preserved opaque import/export extension fields; retain unknown keys when editing known
    /// fields.
    pub extensions: BTreeMap<String, Value>,
    /// Provenance is needed only for opaque metadata and unmanaged IDs inside UserData.
    pub source_runtime_ids: Option<BTreeMap<String, String>>,
    /// Preserved opaque imported model3 source metadata; None means none was retained.
    pub source_content: Option<String>,
    /// Optional model3 MotionSync settings attachment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_sync: Option<AttachmentRef>,
}
impl Model3Settings {
    /// Model-level references named as they appear in FileReferences.
    pub fn runtime_attachment_refs(&self) -> impl Iterator<Item = (&'static str, &AttachmentRef)> {
        [
            ("UserData", &self.user_data),
            ("MotionSync", &self.motion_sync),
        ]
        .into_iter()
        .filter_map(|(key, value)| value.as_ref().map(|value| (key, value)))
    }

    pub fn parameter_group_named(&self, name: &str) -> Option<&ModelParameterGroup> {
        self.groups
            .iter()
            .flatten()
            .find(|group| group.name == name)
    }

    pub fn motion_effect_parameters(&self, name: &str) -> impl Iterator<Item = &str> + '_ {
        self.parameter_group_named(name)
            .into_iter()
            .flat_map(|group| group.parameters.iter())
            // Cubism Native tracks the first 64 entries in each effect group.
            .take(64)
            .filter_map(|entry| entry.target.object_id())
    }

    pub fn references_to(&self, id: &str) -> bool {
        self.groups
            .iter()
            .flatten()
            .flat_map(|group| group.parameters.iter().map(|p| &p.target))
            .chain(self.hit_areas.iter().flatten().map(|area| &area.mesh))
            .any(|target| target.object_id() == Some(id))
    }
    pub fn has_extensions(&self) -> bool {
        !self.extensions.is_empty()
            || self
                .groups
                .iter()
                .flatten()
                .any(|g| !g.extensions.is_empty())
            || self
                .hit_areas
                .iter()
                .flatten()
                .any(|a| !a.extensions.is_empty())
    }
}
