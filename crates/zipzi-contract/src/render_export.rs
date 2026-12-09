//! Frozen animation render requests and host render results.
use crate::{
    kernel::{ContentId, QuerySource},
    kernel_tasks::ParameterActivation,
    observation::{ObservationTexturePlan, ObservationTexturePolicy, ObservationTextureReport},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use zipzi_api_derive::ApiShape;

pub const RENDER_EXPORT_VERSION: u32 = 1;

/// Rational output frames per second. The host reduces it before planning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderRate {
    pub num: u32,
    pub den: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderScene {
    /// Direct sampling on the editing baseline, without activation fades or physics.
    Clip { clip: String },
    /// Combined playback replayed on the canonical 60 Hz simulation grid.
    Playback {
        #[serde(default)]
        motions: Vec<(String, f32)>,
        #[serde(default)]
        expressions: Vec<(String, f32)>,
        #[serde(default)]
        inputs: Vec<ParameterActivation>,
        #[serde(default)]
        physics: bool,
        #[serde(default)]
        stabilized_start: bool,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderRange {
    /// A one-shot clip includes its last pose. A looping clip uses its native hold tail.
    FullClip { cycles: u32 },
    /// Half-open source time interval.
    Seconds { start: f64, end: f64 },
    /// Half-open interval on the clip's authored frame grid.
    AuthorFrames { start: u64, end: u64 },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderSize {
    Pixels { width: u32, height: u32 },
    Density { pixels_per_unit: f32 },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderFraming {
    /// Model-space x min, y min, x max, y max. The Editor can pass a captured canvas view.
    FixedRoi { rect: [f32; 4] },
    /// Crop the model-space rect around its center to fill the output aspect ratio.
    CropRoi { rect: [f32; 4] },
    /// Fit a single camera to the union of the selected poses' drawable bounds.
    AutoFit { padding_model: f32 },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderPreviewView {
    /// Fit into the requested preview size while preserving the planned composition.
    Fit { width: u32, height: u32 },
    /// A rectangle in the full render's pixel coordinates at 100% scale.
    Original { region: [u32; 4] },
}

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderSettings {
    pub fps: RenderRate,
    pub range: RenderRange,
    pub size: RenderSize,
    pub framing: RenderFraming,
    #[serde(default)]
    pub textures: ObservationTexturePolicy,
    #[serde(default)]
    pub exact_loop: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum RenderCodec {
    H264,
    Hevc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum RenderQuality {
    Standard,
    High,
}

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderOutput {
    /// A directory of straight RGBA8 PNGs. Omit the sRGB background for transparency.
    Frames {
        #[serde(default)]
        background: Option<[u8; 3]>,
    },
    /// An opaque SDR BT.709 MP4 with one constant-rate video track.
    Movie {
        codec: RenderCodec,
        quality: RenderQuality,
        background: [u8; 3],
        #[serde(default)]
        bitrate: Option<u32>,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderTime {
    pub fps: RenderRate,
    pub start_seconds: f64,
    pub source_end_seconds: f64,
    pub frame_count: u32,
    pub display_seconds: f64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderView {
    pub width: u32,
    pub height: u32,
    pub roi: [f32; 4],
    pub pixels_per_unit: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderIssue {
    pub code: String,
    pub message: String,
    pub blocking: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum RenderPhase {
    Planning,
    Preparing,
    Rendering,
    Draining,
    Publishing,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderProgress {
    pub phase: RenderPhase,
    pub rendered: u32,
    pub encoded: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderMovieConfig {
    pub codec: RenderCodec,
    pub profile: String,
    pub pixel_format: String,
    pub color: String,
    pub bitrate: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderPlan {
    pub version: u32,
    pub source: QuerySource,
    pub content: ContentId,
    pub scene: RenderScene,
    pub output: RenderOutput,
    pub time: RenderTime,
    pub view: Option<RenderView>,
    pub textures: Option<ObservationTexturePlan>,
    pub estimated_workspace_bytes: u64,
    pub estimated_output_bytes: u64,
    pub supported: bool,
    pub movie: Option<RenderMovieConfig>,
    pub alternatives: Vec<RenderOutput>,
    pub issues: Vec<RenderIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderReceipt {
    pub plan: RenderPlan,
    pub destination: PathBuf,
    pub backend: String,
    pub textures: ObservationTextureReport,
    pub published: bool,
    pub durable: bool,
    pub warnings: Vec<String>,
}
