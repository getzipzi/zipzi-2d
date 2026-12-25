/// Selects a mesh or a non-drawing control for a skin mapping.
#[derive(
    Debug, Clone, Serialize, Deserialize, zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire,
)]
#[serde(rename_all = "snake_case")]
pub enum SkinMappingTarget {
    /// Select a control owned by the target slot.
    Control(
        /// Stable ID of the control member.
        String,
    ),
    /// Select a mesh in the same Part as the slot bone.
    Mesh(
        /// Stable ID of the drawable mesh.
        String,
    ),
}

/// Edit slot membership, skin selection, control geometry or a skeletal constraint.
#[derive(
    Debug, Clone, Serialize, Deserialize, zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire,
)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RigEdit {
    /// Create a slot with named choices and an optional setup selection.
    CreateSlot {
        /// Stable ID to assign to the new record.
        id: String,
        /// ID of the bone that owns the new slot.
        bone: String,
        /// Display name for this record.
        name: String,
        /// Named choices available to skins and animation.
        placeholders: Vec<crate::skeleton::Placeholder>,
        /// Select one of the supplied IDs, or None to start hidden.
        setup_placeholder_id: Option<String>,
    },
    /// Add a named choice to an existing slot.
    CreatePlaceholder {
        /// Stable ID to assign to the new record.
        id: String,
        /// ID of the slot to edit.
        slot: String,
        /// Display name for this record.
        name: String,
    },
    /// Create an empty skin that can map placeholders and activate bones and constraints.
    CreateSkin {
        /// Stable ID to assign to the new record.
        id: String,
        /// Display name for this record.
        name: String,
    },
    /// Select the placeholder evaluated in the setup pose.
    SetSlotPlaceholder {
        /// ID of the slot to edit.
        slot: String,
        /// Setup placeholder ID, or absent to leave the slot empty.
        placeholder: Option<String>,
    },
    /// Set the tint applied by a slot in the setup pose.
    SetSlotColor {
        /// ID of the slot to edit.
        slot: String,
        /// Red, green, blue and alpha multipliers.
        color: [f32; 4],
    },
    /// Set or clear the dark tint applied by a slot in the setup pose (Spine Tint Black).
    SetSlotDarkColor {
        /// ID of the slot to edit.
        slot: String,
        /// Red, green and blue dark tint multipliers, or absent to disable dark tinting.
        color: Option<[f32; 3]>,
    },
    /// Set the same numeric priority used by independent Meshes in this drawing group.
    SetSlotDrawOrder {
        /// ID of the slot to edit.
        slot: String,
        /// Setup draw priority in the owning Part’s drawing group.
        value: i32,
    },
    /// Place a slot or independent mesh immediately before or after another
    /// slot or independent mesh in the same setup drawing group.
    MoveDrawing {
        /// Slot or independent mesh ID to move.
        id: String,
        /// Slot or independent mesh ID used as the reference.
        anchor: String,
        /// True draws above the anchor, false below it.
        after: bool,
    },
    /// Move a Slot among the setup priorities of the other slots.
    SetSlotOrder {
        /// ID of the slot to edit.
        slot: String,
        /// Zero-based position among slots ordered by setup draw priority.
        index: usize,
    },
    /// Remove a Slot after its attachments and action references are cleared.
    RemoveSlot {
        /// ID of the slot to edit.
        slot: String,
    },
    /// Rename a Skin while retaining mappings and activations.
    RenameSkin {
        /// ID of the skin to edit.
        skin: String,
        /// Display name for this record.
        name: String,
    },
    /// Choose the default Skin used below active layers.
    SetDefaultSkin {
        /// Fallback skin ID, or absent to clear the default.
        skin: Option<String>,
    },
    /// Remove a Skin after clearing its default and setup roles.
    RemoveSkin {
        /// ID of the skin to edit.
        skin: String,
    },
    /// Replace one Slot while preserving its members and Skin mappings.
    PutSlot {
        /// Replacement slot with the existing ID. An empty member list preserves its members.
        slot: crate::skeleton::Slot,
    },
    /// Set which bones and constraints a Skin activates.
    SetSkinActivation {
        /// ID of the skin to edit.
        skin: String,
        /// IDs of bones this skin activates.
        bones: Vec<String>,
        /// IDs of skeletal constraints this skin activates.
        constraints: Vec<String>,
    },
    /// Select the ordered Skin layers evaluated in setup.
    SetSetupSkins {
        /// Skin IDs in layer order. Later layers take precedence for a matching placeholder.
        skins: Vec<String>,
    },
    /// Create a point, path, or bounding polygon in a Slot.
    CreateControlShape {
        /// Stable ID to assign to the new record.
        id: String,
        /// Display name for this record.
        name: String,
        /// ID of the slot to edit.
        slot: String,
        /// Geometry and optional skinning of the control.
        shape: crate::skeleton::ControlShape,
        /// Per-vertex weights to assign when the supplied shape has no skinning. Omit to use the shape as supplied.
        weights: Option<Vec<crate::skeleton::WeightedVertex>>,
    },
    /// Replace control geometry and its optional bone weights in place.
    PutControlShape {
        /// ID of the control member to edit.
        control: String,
        /// Geometry and optional skinning of the control.
        shape: crate::skeleton::ControlShape,
        /// Per-vertex weights to assign when the supplied shape has no skinning. Omit to use the shape as supplied.
        weights: Option<Vec<crate::skeleton::WeightedVertex>>,
    },
    /// Remove a control whose Skin mappings and animated references have been cleared.
    RemoveControlShape {
        /// ID of the control member to edit.
        control: String,
    },
    /// Map a slot placeholder to a member in one skin, or clear that mapping.
    SetSkinMapping {
        /// ID of the skin to edit.
        skin: String,
        /// ID of the slot to edit.
        slot: String,
        /// ID of the placeholder in this slot.
        placeholder: String,
        /// Mesh or control to select. An absent target removes the entry for this slot and placeholder.
        target: Option<SkinMappingTarget>,
        /// Enable the selected mesh so its visibility can be controlled by the Slot.
        #[serde(default)]
        enable_mesh: bool,
    },
    /// Release an unmapped Mesh from its Slot and retain its skinning and Mesh tracks.
    RemoveMeshFromSlot {
        /// ID of the drawable mesh.
        mesh: String,
    },
    /// Replace one skeletal constraint in place, preserving its identity and solve order.
    PutConstraint {
        /// Replacement constraint with the existing ID.
        constraint: crate::skeleton::RigConstraint,
    },
    /// Add an existing Mesh as a switchable candidate, preserving its geometry space.
    AddMeshToSlot {
        /// ID of the drawable mesh.
        mesh: String,
        /// ID of the slot to edit.
        slot: String,
        /// Skin that receives the new mapping. Omit to use the default skin.
        #[serde(default)]
        skin: Option<String>,
    },
    /// Append a new constraint after the existing solvers.
    CreateConstraint {
        /// Complete setup and new stable identity of the constraint.
        constraint: crate::skeleton::RigConstraint,
    },
    /// Move an existing constraint to its final zero-based solve index.
    MoveConstraint {
        /// Stable constraint ID.
        id: String,
        /// Destination index in the complete constraint list.
        index: u32,
    },
    /// Remove a constraint and optionally its skin memberships and motion tracks.
    RemoveConstraint {
        /// Stable constraint ID.
        id: String,
        /// Allow removal of references. False rejects a referenced constraint.
        remove_references: bool,
    },
}

impl RigEdit {
    /// Create a slot with one same-named, selected placeholder.
    pub fn single_slot(id: String, bone: String, name: String, placeholder: String) -> Self {
        Self::CreateSlot {
            id,
            bone,
            placeholders: vec![crate::skeleton::Placeholder {
                id: placeholder.clone(),
                name: name.clone(),
            }],
            name,
            setup_placeholder_id: Some(placeholder),
        }
    }
}
