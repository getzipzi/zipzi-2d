#[derive(
    Debug, Clone, Serialize, Deserialize, zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire,
)]
#[serde(rename_all = "snake_case")]
pub enum SkinMappingTarget {
    Control(String),
    Mesh(String),
}

#[derive(
    Debug, Clone, Serialize, Deserialize, zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire,
)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RigEdit {
    CreateSlot {
        id: String,
        bone: String,
        name: String,
        placeholder: String,
    },
    CreatePlaceholder {
        id: String,
        slot: String,
        name: String,
    },
    CreateSkin {
        id: String,
        name: String,
    },
    SetSlotPlaceholder {
        slot: String,
        placeholder: Option<String>,
    },
    SetSlotColor {
        slot: String,
        color: [f32; 4],
    },
    /// Set the same numeric priority used by independent Meshes in this drawing group.
    SetSlotDrawOrder {
        slot: String,
        value: i32,
    },
    /// Move a Slot among the setup priorities of the other slots.
    SetSlotOrder {
        slot: String,
        index: usize,
    },
    /// Remove a Slot after its attachments and action references are cleared.
    RemoveSlot {
        slot: String,
    },
    /// Rename a Skin while retaining mappings and activations.
    RenameSkin {
        skin: String,
        name: String,
    },
    /// Choose the default Skin used below active layers.
    SetDefaultSkin {
        skin: Option<String>,
    },
    /// Remove a Skin after clearing its default and setup roles.
    RemoveSkin {
        skin: String,
    },
    /// Replace one Slot while preserving its members and Skin mappings.
    PutSlot {
        slot: crate::skeleton::Slot,
    },
    /// Set which bones and constraints a Skin activates.
    SetSkinActivation {
        skin: String,
        bones: Vec<String>,
        constraints: Vec<String>,
    },
    /// Select the ordered Skin layers evaluated in setup.
    SetSetupSkins {
        skins: Vec<String>,
    },
    /// Create a point, path, or bounding polygon in a Slot.
    CreateControlShape {
        id: String,
        name: String,
        slot: String,
        shape: crate::skeleton::ControlShape,
        weights: Option<Vec<crate::skeleton::WeightedVertex>>,
    },
    /// Replace control geometry and its optional bone weights in place.
    PutControlShape {
        control: String,
        shape: crate::skeleton::ControlShape,
        weights: Option<Vec<crate::skeleton::WeightedVertex>>,
    },
    /// Remove a control whose Skin mappings and animated references have been cleared.
    RemoveControlShape {
        control: String,
    },
    SetSkinMapping {
        skin: String,
        slot: String,
        placeholder: String,
        target: Option<SkinMappingTarget>,
    },
    /// Release an unmapped Mesh from its Slot and retain its skinning and Mesh tracks.
    RemoveMeshFromSlot {
        mesh: String,
    },
    /// Replace one skeletal constraint in place, preserving its identity and solve order.
    PutConstraint {
        constraint: crate::skeleton::RigConstraint,
    },
    /// Add an existing Mesh as a switchable candidate, preserving its geometry space.
    AddMeshToSlot {
        mesh: String,
        slot: String,
        #[serde(default)]
        skin: Option<String>,
    },
}
