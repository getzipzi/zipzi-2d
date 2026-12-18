#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::BinaryWire, zipzi_api_derive::ApiShape)]
/// Input for creating a document parameter; the host validates its range and supplies omitted defaults.
pub struct ParameterCreateSpec {
    /// Human-readable display name; use the stable ID for identity because names can change.
    pub name: String,
    /// Lower endpoint of the parameter domain, in model-defined parameter units.
    pub minimum: f32,
    /// Upper endpoint of the parameter domain, in the same units as minimum.
    pub maximum: f32,
    /// Default parameter value in its declared domain; native validation checks it against
    /// minimum and maximum.
    pub default_value: f32,
    /// Optional new parameter UUID; None allocates a fresh UUID when the create operation executes.
    pub id: Option<String>,
    /// Optional external runtime identifier; None or an empty string uses the parameter's
    /// stable ID when creation executes.
    pub runtime_id: Option<String>,
    /// Optional parameter kind; None uses Normal.
    pub kind: Option<ParameterKind>,
    /// Optional decimal precision for runtime parameter handling; None uses the native default
    /// of 6.
    pub decimal_places: Option<i32>,
    /// Optional range-repeat flag; None uses the native default false.
    pub repeat: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::BinaryWire, zipzi_api_derive::ApiShape)]
/// Partial replacement of a parameter's authored fields.
/// Omitted or None fields preserve their current values; supplied values are validated as replacements.
pub struct ParameterPatch {
    /// Human-readable display name; use the stable ID for identity because names can change.
    /// None preserves the current value; it does not reset the field to its default.
    pub name: Option<String>,
    /// Lower endpoint of the parameter domain, in model-defined parameter units. None preserves
    /// the current value; it does not reset the field to its default.
    pub minimum: Option<f32>,
    /// Upper endpoint of the parameter domain, in the same units as minimum. None preserves the
    /// current value; it does not reset the field to its default.
    pub maximum: Option<f32>,
    /// Default parameter value in its declared domain; native validation checks it against
    /// minimum and maximum. None preserves the current value; it does not reset the field to
    /// its default.
    pub default_value: Option<f32>,
    /// Replacement external runtime identifier; an empty string is rejected by native validation.
    /// None preserves the current value; it does not reset the field to its default.
    pub runtime_id: Option<String>,
    /// Replacement parameter kind. None preserves the current value; it does not reset the
    /// field to its default.
    pub kind: Option<ParameterKind>,
    /// Replacement decimal precision for runtime parameter handling. None preserves the current
    /// value; it does not reset the field to its default.
    pub decimal_places: Option<i32>,
    /// Replacement repeat flag; false explicitly disables repeating. None preserves the current
    /// value; it does not reset the field to its default.
    pub repeat: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::BinaryWire, zipzi_api_derive::ApiShape)]
/// One driving parameter and its ordered sample coordinates for a new ordinary mesh binding.
pub struct MeshBindingAxisSpec {
    /// Stable document parameter ID, not its exported runtime identifier.
    pub parameter_id: String,
    /// Strictly increasing finite parameter sample values for this axis, in parameter units;
    /// not sample indices.
    pub keys: Vec<f32>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::BinaryWire, zipzi_api_derive::ApiShape)]
/// A write to one member column at stable active-axis sample IDs.
pub struct MeshCellEdit {
    pub samples: Vec<String>,
    pub value: crate::model::MeshCellValue,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::BinaryWire, zipzi_api_derive::ApiShape)]
/// Input for an ordinary mesh binding, including its target, axes and shape samples.
pub struct MeshBindingCreateSpec {
    /// Stable ID of the target mesh in this document.
    pub mesh_id: String,
    /// Ordered distinct Normal-parameter axes; a driven binding supports at most 16 axes. Each has finite,
    /// increasing keys within its parameter range. Keyform coordinates follow this order.
    pub axes: Vec<MeshBindingAxisSpec>,
    /// Supply columns in first-axis-fastest order. Each present column covers the full grid.
    pub columns: crate::model::MeshSamples,
    /// Optional new binding UUID; None allocates a fresh UUID when the create operation executes.
    pub id: Option<String>,
}
