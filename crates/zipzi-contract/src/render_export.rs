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
    /// Positive numerator of the frame rate.
    pub num: u32,
    /// Positive denominator of the frame rate.
    pub den: u32,
}

/// Source scene evaluated for planning, preview or final animation rendering.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderScene {
    /// Direct sampling on the editing baseline, without activation fades or physics.
    Clip {
        /// Stable ID of the motion clip to sample.
        clip: String,
    },
    /// Combined playback replayed on the canonical 60 Hz simulation grid.
    Playback {
        /// Motion clip ID and activation time in seconds; the second value is not a weight.
        #[serde(default)]
        motions: Vec<(String, f32)>,
        /// Expression ID and activation time in seconds on the preview timeline.
        #[serde(default)]
        expressions: Vec<(String, f32)>,
        /// Scheduled parameter value overrides applied during playback.
        #[serde(default)]
        inputs: Vec<ParameterActivation>,
        /// Enable real-time physics evaluation during playback.
        #[serde(default)]
        physics: bool,
        /// Stabilize physics before frame zero when physics is enabled.
        #[serde(default)]
        stabilized_start: bool,
    },
}

/// Time span of the source scene to render.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderRange {
    /// A one-shot clip includes its last pose. Looping clips use the native hold tail unless exact_loop is enabled.
    FullClip {
        /// Positive loop cycle count; one-shot clips require 1.
        cycles: u32,
    },
    /// Half-open source time interval `[start, end)` in seconds.
    Seconds {
        /// Inclusive start time in seconds (finite and nonnegative).
        start: f64,
        /// Exclusive end time in seconds (`end > start`).
        end: f64,
    },
    /// Half-open interval `[start, end)` on the clip's authored frame grid.
    AuthorFrames {
        /// Inclusive zero-based start frame on the clip's authored FPS grid.
        start: u64,
        /// Exclusive end frame (`end > start`).
        end: u64,
    },
}

/// Output pixel sizing mode for a render job.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderSize {
    /// Explicit pixel dimensions. 4:2:0 movie outputs require even width and height.
    Pixels {
        /// Positive output width in pixels.
        width: u32,
        /// Positive output height in pixels.
        height: u32,
    },
    /// Compute pixel dimensions from the framed model-space extent and scale.
    Density {
        /// Positive finite pixels per model unit; movie outputs round up to even dimensions.
        pixels_per_unit: f32,
    },
}

/// Model-space camera framing for the rendered output.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderFraming {
    /// Model-space `[min_x, min_y, max_x, max_y]` with Y increasing upwards. The Editor can pass a captured canvas view.
    FixedRoi {
        /// Nonempty Y-up model-space rectangle `[min_x, min_y, max_x, max_y]`.
        rect: [f32; 4],
    },
    /// Crop the model-space rect around its center to fill the output aspect ratio.
    CropRoi {
        /// Nonempty Y-up model-space rectangle `[min_x, min_y, max_x, max_y]`.
        rect: [f32; 4],
    },
    /// Fit a single camera to the union of the selected poses' drawable bounds.
    AutoFit {
        /// Nonnegative model-space margin added around all four sides of the union bounds.
        padding_model: f32,
    },
}

/// Preview image scaling or crop region for `Session.preview_render`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderPreviewView {
    /// Fit into the requested preview size while preserving the planned composition.
    Fit {
        /// Positive maximum preview width in pixels.
        width: u32,
        /// Positive maximum preview height in pixels.
        height: u32,
    },
    /// A rectangle in the full render's pixel coordinates at 100% scale.
    Original {
        /// Top-left pixel rectangle `[x0, y0, x1, y1]` inside the planned frame (`x0 < x1`, `y0 < y1`).
        region: [u32; 4],
    },
}

/// Output schedule, resolution, camera framing and texture policy for rendering.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderSettings {
    /// Target output frame rate.
    pub fps: RenderRate,
    /// Source time or authored frame range to render.
    pub range: RenderRange,
    /// Output pixel dimensions or model-space pixel density.
    pub size: RenderSize,
    /// Camera framing in Y-up model coordinates.
    pub framing: RenderFraming,
    /// Texture resolution and budget policy used when preparing render textures.
    #[serde(default)]
    pub textures: ObservationTexturePolicy,
    /// Use the half-open authored duration without its native hold tail, and require
    /// an exact whole-frame period. Applies to `RenderRange::FullClip` on a looping clip.
    #[serde(default)]
    pub exact_loop: bool,
}

/// Video codec for MP4 movie rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum RenderCodec {
    /// H.264 / AVC (High profile, yuv420p).
    H264,
    /// H.265 / HEVC (Main profile, yuv420p).
    Hevc,
}

/// Encoder quality tier used to select the default target bitrate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum RenderQuality {
    /// Balanced bitrate and file size.
    Standard,
    /// Higher target bitrate for finer detail preservation.
    High,
}

/// Target delivery format for animation rendering.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderOutput {
    /// A directory of straight RGBA8 PNGs. Omit the sRGB background for transparency.
    Frames {
        /// Optional opaque sRGB background `[r, g, b]` in 0–255; omit for transparent alpha.
        #[serde(default)]
        background: Option<[u8; 3]>,
    },
    /// An opaque SDR BT.709 MP4 with one constant-rate video track.
    Movie {
        /// Video codec to encode with.
        codec: RenderCodec,
        /// Quality preset used when `bitrate` is omitted.
        quality: RenderQuality,
        /// Opaque sRGB background `[r, g, b]` in 0–255 composited behind the artwork.
        background: [u8; 3],
        /// Optional positive target bitrate in bits per second; derived from resolution, fps and quality when omitted.
        #[serde(default)]
        bitrate: Option<u32>,
    },
}

/// Resolved output frame schedule computed during render planning.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderTime {
    /// Reduced rational output frame rate.
    pub fps: RenderRate,
    /// Start timestamp sampled in the source scene, in seconds.
    pub start_seconds: f64,
    /// End timestamp covered in the source scene, in seconds.
    pub source_end_seconds: f64,
    /// Total number of output frames to render.
    pub frame_count: u32,
    /// Total playback duration of the output frames, in seconds.
    pub display_seconds: f64,
}

/// Resolved pixel dimensions and visible Y-up model-space ROI for a render plan.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderView {
    /// Final rendered width in pixels.
    pub width: u32,
    /// Final rendered height in pixels.
    pub height: u32,
    /// Visible Y-up model-space bounds `[min_x, min_y, max_x, max_y]`.
    pub roi: [f32; 4],
    /// Final scale in pixels per model unit.
    pub pixels_per_unit: f32,
}

/// Blocking or advisory diagnostic reported by `Session.plan_render`.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderIssue {
    /// Stable diagnostic code (for example `ENCODER_ALIGNMENT`, `INEXACT_LOOP`, `FRAME_ROUNDING`).
    pub code: String,
    /// Human-readable explanation and suggested adjustment.
    pub message: String,
    /// True when this issue prevents rendering with the selected settings.
    pub blocking: bool,
}

/// Execution phase reported by `Job.render_progress`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum RenderPhase {
    /// Validating settings, bounds and host encoder support.
    Planning,
    /// Preparing textures, staging directory and encoder writer.
    Preparing,
    /// Evaluating poses, rasterizing frames and writing or encoding output.
    Rendering,
    /// Flushing buffered video frames from the movie encoder.
    Draining,
    /// Syncing and atomically publishing the staged output to its destination.
    Publishing,
}

/// Live frame counts and phase for an in-flight render job.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderProgress {
    /// Current execution phase of the render job.
    pub phase: RenderPhase,
    /// Number of frames rasterized so far.
    pub rendered: u32,
    /// Number of frames written or encoded so far.
    pub encoded: u32,
    /// Total planned frames for this render.
    pub total: u32,
}

/// Concrete encoder parameters selected for a supported MP4 render plan.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderMovieConfig {
    /// Selected video codec.
    pub codec: RenderCodec,
    /// Codec profile label (for example `high` for H.264 or `main` for HEVC).
    pub profile: String,
    /// Encoded pixel format (for example `yuv420p`).
    pub pixel_format: String,
    /// Color primaries, transfer and range identifier (for example `bt709_srgb_limited`).
    pub color: String,
    /// Effective target bitrate in bits per second, when known.
    pub bitrate: Option<u32>,
}

/// Host admission plan, estimates and diagnostics for a frozen render request.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderPlan {
    /// Render export schema version.
    pub version: u32,
    /// Exact frozen document source captured by the plan.
    pub source: QuerySource,
    /// Resident content identity captured by the plan.
    pub content: ContentId,
    /// Requested clip or playback scene.
    pub scene: RenderScene,
    /// Requested PNG sequence or MP4 output configuration.
    pub output: RenderOutput,
    /// Resolved output frame rate, frame count and duration.
    pub time: RenderTime,
    /// Resolved output size and camera ROI when preparation succeeded.
    pub view: Option<RenderView>,
    /// Planned render texture dimensions and memory budget report, if admitted.
    pub textures: Option<ObservationTexturePlan>,
    /// Estimated peak working memory required on the host, in bytes.
    pub estimated_workspace_bytes: u64,
    /// Estimated output file or sequence size on disk, in bytes.
    pub estimated_output_bytes: u64,
    /// True when no blocking issue prevents running this render on the host.
    pub supported: bool,
    /// Resolved movie encoder configuration for a supported MP4 plan.
    pub movie: Option<RenderMovieConfig>,
    /// Fallback outputs suggested by the host (for example PNG frames for a movie request).
    pub alternatives: Vec<RenderOutput>,
    /// Blocking and advisory issues found during planning.
    pub issues: Vec<RenderIssue>,
}

/// Publication receipt returned by `Session.render_frames` and `Session.render_movie`.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct RenderReceipt {
    /// Executed plan, including captured source, schedule and any advisory issues.
    pub plan: RenderPlan,
    /// Absolute destination path published on the host filesystem.
    pub destination: PathBuf,
    /// GPU rendering backend name used on the host.
    pub backend: String,
    /// Actual texture report captured for the rendered frames.
    pub textures: ObservationTextureReport,
    /// True when the staged output replaced or created the destination.
    pub published: bool,
    /// True when directory/file sync completed without durability warnings.
    pub durable: bool,
    /// Non-fatal post-publication warnings (for example filesystem sync notices).
    pub warnings: Vec<String>,
}
