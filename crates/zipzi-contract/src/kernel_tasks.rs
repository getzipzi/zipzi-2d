//! Frozen source tasks. Scheduling values contain no mutable preview handles.
use serde::{Deserialize, Serialize};
use zipzi_api_derive::ApiShape;

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct ParameterActivation {
    pub id: String,
    pub time: f32,
    pub value: f32,
}

/// Choose direct tracks or independent nested writes on the editing baseline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct ClipSelection {
    pub mode: ClipSelectionMode,
    pub items: Vec<ClipSelectionItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum ClipSelectionMode {
    Only,
    Exclude,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ClipSelectionItem {
    Track { track: String },
    Call { instance: String, path: Vec<String> },
}

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SampleInput {
    /// Sample one authored clip on its editing baseline without playback activation or fades.
    /// Fractional frames are supported. Looping clips wrap at duration + 1/fps and
    /// hold their last pose during the tail. One-shot clips hold their final pose.
    Clip {
        clip: String,
        /// Optional input filter. Requires clip_selection_v1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selection: Option<ClipSelection>,
        unit: MotionTimeUnit,
        times: Vec<f32>,
    },
    Parameters {
        values: Vec<crate::evaluation::PreviewValues>,
    },
    /// Combined playback sampled by canonical 60 Hz replay, including scheduled activations,
    /// fades and optional physics. This is not stateless raw-clip curve sampling.
    Animation {
        /// Ordered requested times in seconds on the preview timeline. Seeks to times at least
        /// 1/60 second replay from that first update; sampling zero does not seed later replay.
        times: Vec<f32>,
        #[serde(default)]
        /// Motion clip ID and activation time in seconds; the second value is not a weight.
        /// A clip starts on the first replay update at or after activation. A clip activated at
        /// zero therefore has local time max(0, requested_time - 1/60) in its first cycle.
        /// Inspect each result's motion_positions.local_time for the evaluated curve coordinate.
        motions: Vec<(String, f32)>,
        #[serde(default)]
        /// Expression ID and activation time in seconds on the same preview timeline.
        expressions: Vec<(String, f32)>,
        #[serde(default)]
        inputs: Vec<ParameterActivation>,
        #[serde(default)]
        physics: bool,
        #[serde(default)]
        stabilized_start: bool,
    },
}

/// Coordinate unit for `SampleInputClip.times`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum MotionTimeUnit {
    /// Clip-local elapsed time in seconds.
    Seconds,
    /// Zero-based frames on the clip's authored FPS grid; fractional values sample between keys.
    Frames,
}
/// Read full authored influences and evaluated positions of selected vertices in request order.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct SampleSkinWeights {
    pub mesh_id: String,
    /// Stable authoring vertex IDs, not array offsets.
    pub vertex_ids: Vec<u32>,
    /// Capture intermediate positions and active keyform samples for these vertices.
    #[serde(default)]
    pub trace: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct SampleRequest {
    pub input: SampleInput,
    /// Include the ordered writes affecting this object on the final replay
    /// step of each Animation frame or the direct Clip solve (clip_trace_v1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function_target: Option<String>,
    #[serde(default)]
    pub queries: Vec<crate::spatial::SpatialQuery>,
    #[serde(default)]
    pub quality: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_weights: Option<SampleSkinWeights>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bones: Option<crate::observation::BoneSelection>,
}
/// Destination package format accepted by `Session.export`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    /// Live2D Cubism runtime package (`.moc3`, `.model3.json` and textures).
    Runtime,
    /// Live2D Cubism authoring files (`.cmo3` / `.can3`).
    Cubism,
    /// Spine 4.3 output directory with `skeleton.json`, atlas and texture images.
    Spine,
}

/// Compatibility of an exact frozen source with the editable Spine exporter.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
pub struct ExportPreflightReport {
    pub schema_version: u32,
    pub rules_version: u32,
    pub format: ExportFormat,
    pub target_version: String,
    pub source: crate::kernel::QuerySource,
    pub content: crate::kernel::ContentId,
    pub decision: String,
    pub mesh_count: usize,
    pub clip_count: usize,
    pub blocker_count: usize,
    pub total_issues: usize,
    pub returned_count: usize,
    pub truncated: bool,
    pub stages: Vec<ExportPreflightStage>,
    pub issues: Vec<ExportPreflightIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
pub struct ExportPreflightStage {
    pub stage: String,
    pub status: String,
    pub prerequisite: Option<String>,
    pub blocker_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
pub struct ExportPreflightIssue {
    pub code: String,
    pub stage: String,
    pub severity: String,
    pub object_id: String,
    pub object_kind: Option<String>,
    pub object_name: Option<String>,
    pub clip_id: Option<String>,
    pub related_ids: Vec<String>,
    pub message: String,
    pub suggestion: String,
    pub details: std::collections::BTreeMap<String, usize>,
}

#[cfg(test)]
mod clip_tests {
    use super::*;
    #[test]
    fn full_clip_wire_stays_sparse_and_selection_paths_are_structured() {
        let full = serde_json::json!({"kind":"clip","clip":"a","times":[1.0],"unit":"frames"});
        let input: SampleInput = serde_json::from_value(full.clone()).unwrap();
        assert_eq!(serde_json::to_value(input).unwrap(), full);
        let mut selected = full;
        selected["selection"] = serde_json::json!({"mode":"only","items":[{"kind":"call","instance":"a","path":["a/b","c"]},{"kind":"track","track":"turn"}]});
        let input: SampleInput = serde_json::from_value(selected.clone()).unwrap();
        assert_eq!(serde_json::to_value(input).unwrap(), selected);
    }
}
