//! Commands use definition IDs for owners and locally stable IDs for calls.
//! All coordinates are in the declared units. Only the UI converts frames.
use super::{Argument, ControlDomain, Input, ScalarOp, StepTarget, StepValue, Unit};
use serde::{Deserialize, Serialize};
use zipzi_api_derive::ApiShape;

/// Authoring inputs are independent of the native Function definition layout.
pub mod input {
    use super::super::{GridAxis, ScalarCell, Unit};

    /// A bounded scalar lookup. The first active Control axis varies fastest.
    #[derive(
        Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, zipzi_api_derive::ApiShape,
    )]
    #[serde(deny_unknown_fields)]
    pub struct ScalarGrid {
        pub unit: Unit,
        pub axes: Vec<GridAxis>,
        pub cells: Vec<ScalarCell>,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FunctionValue {
    Input { input: String },
    Constant { unit: Unit, value: f32 },
    Output { call: String, output: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct FunctionArgument {
    pub port: String,
    pub value: FunctionValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum ExtractionScope {
    Selected,
    Upstream,
}

/// A confirmed local producer. A raw input or literal must be adapted first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct FunctionOutput {
    pub call: String,
    pub output: String,
}

/// An address is resolved against the current document. Omit application
/// when adding a new contribution to a parameter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PropertyAddress {
    Argument {
        owner: String,
        call: String,
        port: String,
    },
    ApplicationWeight {
        application: String,
    },
    State {
        key: super::PropertyKey,
        application: Option<String>,
        /// Only parameter applications choose a blend explicitly.
        blend: Option<crate::document::ExpressionBlend>,
    },
}

/// Arguments are read once per activation from the pre-expression snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExpressionInput {
    Parameter {
        parameter: String,
    },
    Elapsed,
    Constant {
        unit: Unit,
        value: f32,
    },
    Curve {
        unit: Unit,
        fps: f32,
        initial: f32,
        segments: Vec<crate::document::MotionSegment>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct ExpressionCall {
    pub id: String,
    pub function: String,
    /// Function port to activation-local driver.
    pub arguments: std::collections::BTreeMap<String, ExpressionInput>,
    /// Existing expression entry ID to library output ID.
    pub outputs: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FunctionEdit {
    /// Move one absolute mesh, bone or warp contribution to a private table, preserving its application.
    IsolateColumn {
        application: String,
    },
    /// Move a column into a group with an equivalent layout and input mapping.
    RejoinColumn {
        application: String,
        /// Destination binding. Omit only when the destination is unambiguous.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        binding: Option<String>,
    },
    /// Remove one absolute application. Other readers and the group domain survive.
    DisconnectColumn {
        application: String,
    },
    /// Reconfigure a private column's existing layout. An ordinary group requires a group edit.
    EditColumnLayout {
        application: String,
        operation: crate::document::GridOperation,
    },
    /// Edit a shared scalar source after reviewing every reading application.
    SetSharedScalar {
        binding: String,
        output: String,
        applications: Vec<String>,
        samples: std::collections::BTreeMap<String, String>,
        value: f64,
    },
    /// Resample an existing shared layout with an explicit set of readers.
    EditSharedLayout {
        binding: String,
        applications: Vec<String>,
        operation: crate::document::GridOperation,
    },
    /// Change one existing field of a scene shape without inserting samples.
    SetShapeScalar {
        binding: String,
        key: super::PropertyKey,
        samples: std::collections::BTreeMap<String, String>,
        value: f64,
    },
    /// Write a scalar column at stable sample IDs without copying unrelated buffers.
    SetColumnScalar {
        application: String,
        samples: std::collections::BTreeMap<String, String>,
        value: f64,
    },
    /// Create an independent neutral deformation table with one or more parameter axes.
    AddDeformGrid {
        id: String,
        mesh: String,
        axes: Vec<crate::model::BindingAxis>,
    },
    EditDeformGrid {
        id: String,
        operation: crate::document::GridOperation,
    },
    SetDeformCell {
        id: String,
        samples: std::collections::BTreeMap<String, String>,
        offsets: Vec<crate::skeleton::MeshVertexOffset>,
    },
    RemoveDeformGrid {
        id: String,
    },
    /// Connect a source or explicitly disconnect according to the resolved property.
    SetProperty {
        address: PropertyAddress,
        source: Option<FunctionValue>,
    },
    /// Insert a Remap with explicit input and output intervals before connecting.
    MapProperty {
        address: PropertyAddress,
        source: FunctionValue,
        input: Unit,
        from: [f32; 2],
        to: [f32; 2],
    },
    /// Move selected pure calls, optionally including upstream calls, into
    /// a named definition. Preserve the original public inputs and outputs.
    ExtractPure {
        owner: String,
        definition: String,
        name: String,
        call: String,
        calls: Vec<String>,
        scope: ExtractionScope,
    },
    /// Create a named, single-axis control function. The input ID is x.
    Create {
        id: String,
        name: String,
        domain: ControlDomain,
        unit: Unit,
    },
    /// Create a reusable composite with ordered, stable input IDs.
    CreateComposite {
        id: String,
        name: String,
        inputs: Vec<Input>,
    },
    /// Replace the signature. Update every affected caller in the same batch.
    EditInputs {
        owner: String,
        inputs: Vec<Input>,
    },
    /// Declare a unit-specialized scalar operation and one local call to it.
    /// Reuse the definition in another occurrence with AddCall.
    AddScalarOp {
        owner: String,
        id: String,
        function: String,
        operation: ScalarOp,
        arguments: Vec<FunctionArgument>,
    },
    /// Add one scalar table and bind its assigned axes to Control sources.
    AddScalarGrid {
        owner: String,
        id: String,
        function: String,
        grid: input::ScalarGrid,
        arguments: Vec<FunctionArgument>,
    },
    /// Set a cell by axis ID to sample ID. Addresses survive insertion.
    SetScalarCell {
        output: String,
        function: String,
        samples: std::collections::BTreeMap<String, String>,
        value: f32,
    },
    /// Insert an interior sample and interpolate the entire new slice.
    InsertScalarSample {
        function: String,
        axis: String,
        sample: crate::model::BindingSample,
    },
    /// Reorder every declared axis, including pending axes, by stable ID.
    ReorderScalarAxes {
        function: String,
        axis_ids: Vec<String>,
    },
    /// Move a sample and its entire slice without resampling.
    MoveScalarSample {
        function: String,
        sample_id: String,
        value: f32,
    },
    /// Remove a slice, leaving at least one sample on the active axis.
    DeleteScalarSample {
        function: String,
        sample_id: String,
    },
    /// Replace all arguments, including added or removed input ports.
    SetArguments {
        owner: String,
        call: String,
        arguments: Vec<FunctionArgument>,
    },
    /// Set an export label without changing its ID. None restores the ID.
    RenameOutput {
        owner: String,
        id: String,
        name: Option<String>,
    },
    /// Change the producer for an existing export while preserving its ID.
    ReplaceOutput {
        owner: String,
        id: String,
        call: String,
        output: String,
    },
    /// Remove an export. References must be resolved in the same batch.
    RemoveOutput {
        owner: String,
        id: String,
    },
    /// Insert an occurrence with explicit arguments. Exports and targets are separate edits.
    AddCall {
        owner: String,
        id: String,
        function: String,
        arguments: Vec<FunctionArgument>,
    },
    /// Select stateless default applications by preset ID, in selection order.
    /// Omit presets for all. Supply source_instance when copying from an instance.
    ApplyPreset {
        owner: String,
        call: String,
        source_instance: Option<String>,
        presets: Option<Vec<String>>,
    },
    SetArgument {
        owner: String,
        call: String,
        argument: FunctionArgument,
    },
    /// Make a new local curve only when explicitly requested. An existing
    /// connection may be edited only by naming its actual source curve.
    ArgumentKey {
        owner: String,
        call: String,
        port: String,
        axis: String,
        curve: String,
        create: bool,
        coordinate: f32,
        value: f32,
    },
    /// Key a named scalar output on a reusable definition or a local character curve.
    ScalarKey {
        owner: String,
        call: String,
        axis: String,
        unit: Unit,
        coordinate: f32,
        value: f32,
    },
    /// Re-export a child output from a reusable composite, without binding a scene target.
    ExportOutput {
        owner: String,
        id: String,
        call: String,
        output: String,
    },
    /// Insert or replace a single parameter selection, retaining an existing key ID.
    SetStep {
        id: String,
        property: StepTarget,
        axis: String,
        coordinate: f32,
        value: StepValue,
    },
    /// Remove one key. Disconnect the application explicitly to remove the last key.
    RemoveStep {
        id: String,
        key: String,
    },
    /// One component of the slot multiplier before motion and ordered sliders.
    SetSceneScalar {
        key: super::PropertyKey,
        source: Option<FunctionOutput>,
    },
    SetSlotColor {
        slot: String,
        channel: crate::skeleton::SlotColorChannel,
        source: Option<FunctionOutput>,
    },
    /// Connect a pure scalar output to one constraint setup channel.
    /// A missing source disconnects it, revealing the unchanged setup value.
    SetConstraintInput {
        constraint: String,
        channel: crate::skeleton::ConstraintChannel,
        source: Option<FunctionOutput>,
    },
    /// Create or retarget one application of a character call's scalar result.
    ApplyControl {
        id: String,
        call: String,
        output: String,
        parameter: String,
        blend: crate::document::ExpressionBlend,
        weight: FunctionValue,
    },
    /// Apply a scalar to a bone component relative to its incoming local pose.
    ApplyBone {
        channel: crate::skeleton::BoneChannel,
        id: String,
        call: String,
        output: String,
        bone: String,
        weight: FunctionValue,
    },
    /// Apply a signed local appearance offset before blend shapes.
    ApplyMeshAppearance {
        id: String,
        mesh: String,
        channel: crate::document::MeshAppearanceChannel,
        call: String,
        output: String,
    },
    RemoveMeshAppearance {
        id: String,
    },
    /// Disconnect one Character sequence or slot application. Keep its motion call.
    RemoveDiscrete {
        id: String,
    },
    /// Remove one character bone contribution and its unshared export.
    RemoveBone {
        id: String,
    },
    /// Reorder contributions to the same parameter. None places the entry last.
    MoveControl {
        id: String,
        before: Option<String>,
    },
    /// Disconnect one application without deleting its reusable source.
    RemoveControl {
        id: String,
    },
    /// Create or update one independently sampled bone channel.
    BoneKey {
        channel: crate::skeleton::BoneChannel,
        owner: String,
        bone: String,
        coordinate: f32,
        value: f32,
    },
    /// Update a numeric key by stable identity, including a change of coordinate.
    MoveKey {
        definition: String,
        key: String,
        coordinate: f32,
        value: f32,
    },
    /// Move selected direct Mesh, Bone or Warp tables into a named composite. Character
    /// ports, object IDs, axis IDs and sample identities are preserved.
    ExtractShapes {
        definition: String,
        name: String,
        call: String,
        bindings: Vec<String>,
    },
    /// Detach a single occurrence and edit a source key as one publication.
    /// Path starts at the root instance and ends at the numeric leaf.
    IndependentKey {
        instance: String,
        path: Vec<String>,
        definition: String,
        key: String,
        coordinate: f32,
        value: f32,
    },
    RemoveCall {
        owner: String,
        call: String,
    },
    /// Adopt another group's input configuration and particle chain. Both
    /// groups retain their own drivers, output mappings and playback state.
    SharePhysics {
        group: String,
        source: String,
    },
    /// Fork just this use. Apply local property changes in the same transaction.
    IndependentPhysics {
        group: String,
        changes: Vec<crate::physics_document::PhysicsProperty>,
    },
    /// Replace one expression-local call and its complete entry mapping.
    BindExpression {
        expression: String,
        call: ExpressionCall,
    },
    /// Restore just one entry to its original constant or activation curve.
    DisconnectExpression {
        entry: String,
    },
    /// Replace the tail after the current expression entry's time-zero value.
    /// An empty tail returns to a constant. Time is local to each activation.
    ExpressionCurve {
        entry: String,
        fps: f32,
        segments: Vec<crate::document::MotionSegment>,
    },
}

impl From<&Argument> for FunctionValue {
    fn from(arg: &Argument) -> Self {
        match arg {
            Argument::Input(input) => Self::Input {
                input: input.clone(),
            },
            Argument::Output { call_id, output_id } => Self::Output {
                call: call_id.clone(),
                output: output_id.clone(),
            },
            Argument::Constant { unit, value } => Self::Constant {
                unit: *unit,
                value: *value,
            },
        }
    }
}
