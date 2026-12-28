//! Immutable model tables and per-actor skeletal playback. No file or document handles.
use super::*;
use crate::{
    constraints::{self, ConstraintWrites},
    deformation::{BoundDeform, BoundSource},
    skin::SkinLayout,
    skinning::PreparedSkinning,
};
use std::{collections::HashSet, sync::Arc};
use zipzi_contract::SharedVec;
use zipzi_contract::{
    document::{MotionEvent, MotionRegistration},
    model::{Mesh, SpaceParentId},
};
mod batch;
pub(crate) mod calls;
mod catalog;
mod controls;
pub use batch::{advance_batch, CompositeDraw, DrawBatch, FrameBuffers, Material};
pub use catalog::*;
pub use controls::ControlInput;
mod discrete;
pub use discrete::{mesh_orders, sample_discrete, DrawPriority};
mod geometry_tracks;
pub use geometry_tracks::{CallTarget, GeometryTargets, GeometryTracks};
mod instance;
mod prepare;
mod scalars;
mod solver;
mod spatial;
pub use scalars::ScalarPlan;
pub use spatial::{Bounds, HitShape, PoseSnapshot, Socket};
mod topology;
pub use crate::executor::ExpressionTransition;
pub use instance::{
    Activation, Interruption, Layer, LifecycleEvent, LifecycleKind, LoopMode, PlaybackEvent,
    PlaybackPhase, PlaybackState, Timeline, TimelineSnapshot,
};
pub use topology::PreparedSkeleton;
pub use zipzi_contract::function::MixMode;
mod output;
pub use instance::{EditingSession, Instance, InstanceSnapshot};
pub use output::{Draw, RenderFrameView, RetainedFrame};

#[derive(Clone)]
pub struct ModelInput {
    pub metadata: Metadata,
    pub controls: ControlInput,
    pub namespace: String,
    pub rig: Skeleton,
    pub meshes: Vec<MeshInput>,
    pub textures: Vec<String>,
    pub groups: Vec<Vec<DrawingItem>>,
    pub motions: Vec<MotionInput>,
    pub registrations: Vec<(Option<String>, MotionRegistration)>,
}

#[derive(Clone, PartialEq)]
pub struct MeshInput {
    pub mesh: Mesh,
    pub indices: Vec<u32>,
    pub order: i32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Member {
    Mesh(usize),
    Slot(usize),
    Group(usize),
}
#[derive(Clone, PartialEq)]
pub struct DrawingItem {
    pub member: Member,
    pub order: i32,
    pub tie: usize,
    pub alternatives: Vec<(usize, usize)>,
}

#[derive(Clone, PartialEq)]
pub struct MotionInput {
    pub id: String,
    pub mode: MixMode,
    pub name: String,
    pub duration: f32,
    pub fps: f32,
    pub looping: bool,
    pub fade_in: Option<f32>,
    pub fade_out: Option<f32>,
    pub bone_fades: crate::mixing::BoneFades,
    pub scalar_tracks: Vec<zipzi_contract::document::MotionTrack>,
    pub restricted: bool,
    pub events: Vec<MotionEvent>,
    pub channels: Arc<SkeletalChannels>,
}
fn invalid(msg: impl AsRef<str>) -> Status {
    Status::error("INVALID_PLAYBACK_MODEL", msg.as_ref())
}
pub fn unsupported(msg: impl AsRef<str>) -> Status {
    Status::error("UNSUPPORTED_PLAYBACK_MODEL", msg.as_ref())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionHandle {
    generation: u64,
    namespace: u64,
    index: usize,
    mode: MixMode,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkinHandle {
    generation: u64,
    namespace: u64,
    index: usize,
}

#[derive(Clone)]
pub struct CompiledModel(Arc<Program>);
struct Program {
    metadata: Metadata,
    hit_targets: Vec<Option<usize>>,
    hit_meshes: HashSet<usize>,
    namespace_key: u64,
    mask_sources: HashSet<usize>,
    controls: Option<Box<controls::ControlPlan>>,
    generation: u64,
    namespace: String,
    textures: Vec<String>,
    registrations: Vec<(Option<String>, MotionRegistration)>,
    rig: Skeleton,
    topology: Arc<Topology>,
    steps: Vec<Step>,
    terminal: Option<usize>,
    physics: bool,
    sliders: bool,
    groups: Vec<Vec<DrawingItem>>,
    meshes: Arc<[Geometry]>,
    motions: Vec<Arc<MotionPlan>>,
    rest: MotionPlan,
}
// Mesh order determines attachment indices. Motion content, including
// Slider outputs and ordered function bindings, stays outside this block.
#[derive(Clone, Debug)]
pub struct Topology {
    constraint_indices: Arc<HashMap<String, usize>>,
    pub constraints: Arc<[constraints::Binding]>,
    pub slot_indices: Arc<HashMap<String, usize>>,
    pub mesh_members: Arc<[Option<(usize, usize)>]>,
    pub bind_worlds: Vec<BoneWorld>,
    skin_bind: Vec<BoneWorld>,
    pub tree: BoneTree,
    pub lengths: Vec<f32>,
    pub slots: Vec<SlotBinding>,
    pub skin: Arc<SkinLayout>,
    setup: Vec<usize>,
    colors: Vec<[f32; 7]>,
}
struct Step {
    solver: Option<Box<solver::Rotations>>,
    slider: Option<(usize, Option<Box<[bool]>>)>,
    binding: constraints::Binding,
}
#[derive(Clone, Debug)]
pub struct SlotBinding {
    pub bone: usize,
    pub setup: Option<usize>,
    pub choices: Arc<HashMap<String, usize>>,
    pub members: Arc<[Attachment]>,
}
#[derive(Debug)]
pub enum Attachment {
    Mesh(usize),
    Control {
        skin: Option<PreparedSkinning>,
        end: Option<usize>,
    },
}
struct Geometry {
    data: Box<MeshInput>,
    base: Vec<Vec2>,
    sequence: bool,
    dependency: bool,
    appearance: zipzi_contract::model::Appearance,
    slot: Option<usize>,
    images: Vec<usize>,
    parent: Option<usize>,
    skin: Option<Arc<PreparedSkinning>>,
}
#[derive(Debug)]
struct Track {
    source: std::sync::Weak<Vec<zipzi_contract::document::MotionSegment>>,
    before_first: zipzi_contract::function::BeforeFirst,
    bytes: usize,
    target: usize,
    channel: Channel,
    curve: crate::motion::CompiledCurve,
}
pub struct MotionPlan {
    cost: usize,
    curves: Vec<controls::Curve>,
    input: MotionInput,
    tracks: ScalarPlan,
    discrete: Vec<Discrete>,
    sequences: HashMap<usize, (usize, SharedVec<SequenceKey>)>,
    mesh_deforms: HashMap<usize, Deforms>,
    controls: HashMap<(usize, usize), (usize, BoundSource)>,
}
#[derive(Default)]
struct Deforms {
    source: Option<(usize, BoundSource)>,
    native: Option<(Arc<BoundDeform>, SharedVec<DeformKey>)>,
}
struct Discrete {
    time: f32,
    written: Vec<usize>,
    order_written: bool,
    choices: Vec<Option<usize>>,
    orders: Vec<DrawPriority>,
    layout: Layout,
}
#[derive(Default, Clone)]
struct Layout {
    priorities: Vec<DrawPriority>,
    selected: Vec<Option<usize>>,
    fixed: Option<Arc<[output::Command]>>,
    tinted: Vec<usize>,
    sequences: Vec<usize>,
    meshes: Vec<usize>,
    clips: Vec<(usize, std::ops::Range<usize>)>,
}
impl MotionPlan {
    pub fn id(&self) -> &str {
        &self.input.id
    }
    pub fn name(&self) -> &str {
        &self.input.name
    }
    pub fn duration(&self) -> f32 {
        self.input.duration
    }
    pub fn looping(&self) -> bool {
        self.input.looping
    }
    pub fn playback_period(&self) -> f32 {
        self.period(self.looping())
    }
    fn period(&self, looping: bool) -> f32 {
        self.duration() + if looping { 1. / self.input.fps } else { 0. }
    }
    pub fn events_between(&self, previous: Option<f32>, through: f32) -> &[MotionEvent] {
        let events = &self.input.events;
        let start = previous.map_or(0, |t| events.partition_point(|e| e.time <= t));
        let end = events.partition_point(|e| e.time <= through);
        &events[start.min(end)..end]
    }
    pub fn has_setup_draws(&self) -> bool {
        self.discrete.iter().any(|d| !d.layout.meshes.is_empty())
    }
}
#[derive(Debug, Clone, Default)]
pub struct WeakModel(std::sync::Weak<Program>);
impl WeakModel {
    pub fn upgrade(&self) -> Option<CompiledModel> {
        self.0.upgrade().map(CompiledModel)
    }
}
impl CompiledModel {
    pub fn downgrade(&self) -> WeakModel {
        WeakModel(Arc::downgrade(&self.0))
    }
    pub fn shares_topology(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0.topology, &other.0.topology)
    }
    pub fn shares_geometry(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0.meshes, &other.0.meshes)
    }
    /// Compare linked motion inputs across a publication. This describes
    /// immutable port reuse only. Checkpoints still belong to one generation.
    pub fn motion_port_changes<'a>(
        &'a self,
        prior: &'a Self,
        id: &str,
    ) -> crate::function::PortChanges<'a> {
        let calls = |model: &'a Self| model.0.controls.as_ref()?.motion_calls(id);
        crate::function::Plan::changes(calls(prior), calls(self))
    }
    /// Number of identical per-occurrence reads retained across an expression edit.
    pub fn shared_expression_ports(&self, other: &Self, id: &str) -> usize {
        fn plan<'a>(model: &'a CompiledModel, id: &str) -> Option<&'a crate::function::Plan> {
            model.0.controls.as_ref()?.expression_plan(id)
        }
        match (plan(self, id), plan(other, id)) {
            (Some(a), Some(b)) => a.shared_reads(b),
            _ => 0,
        }
    }
    pub fn shares_motion(&self, other: &Self, id: &str) -> bool {
        let find = |p: &Program| p.motions.iter().position(|m| m.id() == id);
        matches!((find(&self.0),find(&other.0)),(Some(a),Some(b)) if Arc::ptr_eq(&self.0.motions[a],&other.0.motions[b]))
    }
    pub fn namespace(&self) -> &str {
        &self.0.namespace
    }
    pub fn texture_ids(&self) -> &[String] {
        &self.0.textures
    }
    pub fn mesh_ids(&self) -> impl ExactSizeIterator<Item = &str> {
        self.0.meshes.iter().map(|m| m.data.mesh.id.as_str())
    }
    pub fn bones(&self) -> &[Bone] {
        &self.0.rig.bones
    }
    pub fn slots(&self) -> &[Slot] {
        &self.0.rig.slots
    }
    pub fn registrations(&self) -> &[(Option<String>, MotionRegistration)] {
        &self.0.registrations
    }
    fn motion_handle(&self, index: usize) -> MotionHandle {
        MotionHandle {
            generation: self.0.generation,
            namespace: self.0.namespace_key,
            index,
            mode: self.0.motions[index].input.mode,
        }
    }
    pub fn motions(&self) -> impl ExactSizeIterator<Item = (MotionHandle, &MotionPlan)> {
        self.0
            .motions
            .iter()
            .enumerate()
            .map(|(index, m)| (self.motion_handle(index), m.as_ref()))
    }
    pub fn skins(&self) -> impl ExactSizeIterator<Item = (SkinHandle, &Skin)> {
        self.0.rig.skins.iter().enumerate().map(|(index, s)| {
            (
                SkinHandle {
                    generation: self.0.generation,
                    namespace: self.0.namespace_key,
                    index,
                },
                s,
            )
        })
    }
    pub fn motion(&self, id: &str) -> Result<MotionHandle, Status> {
        self.motions()
            .find(|(_, m)| m.id() == id)
            .map(|p| p.0)
            .ok_or_else(|| Status::error("MISSING_MOTION", id))
    }
    pub fn motion_by_name(&self, name: &str) -> Result<MotionHandle, Status> {
        if name.is_empty() {
            return Err(Status::error("EMPTY_LOOKUP", "motion name"));
        }
        let mut matches = self.motions().filter(|(_, m)| m.name() == name);
        let first = matches
            .next()
            .ok_or_else(|| Status::error("MISSING_MOTION", name))?;
        if matches.next().is_some() {
            return Err(Status::error("AMBIGUOUS_MOTION", name));
        }
        Ok(first.0)
    }
    pub fn skin(&self, id: &str) -> Result<SkinHandle, Status> {
        self.skins()
            .find(|(_, s)| s.id == id)
            .map(|p| p.0)
            .ok_or_else(|| Status::error("MISSING_RIG_SKIN", id))
    }
    /// Inspect parameter and effect bindings on demand. Virtual targets
    /// remain in their original track order even when they have no output.
    pub fn motion_issues(
        &self,
        handle: MotionHandle,
    ) -> Result<impl Iterator<Item = zipzi_contract::animation::AnimationIssue> + '_, Status> {
        let input = &self.plan(handle)?.input;
        let controls = self.0.controls.as_ref().map(|p| &p.input);
        Ok(input.scalar_tracks.iter().filter_map(move |track| {
            crate::motion::diagnostics::motion_issue(
                &input.id,
                track,
                |effect| {
                    controls.is_some_and(|c| match effect {
                        "EyeBlink" => !c.blink.is_empty(),
                        "LipSync" => !c.lip.is_empty(),
                        _ => false,
                    })
                },
                controls.is_some_and(|c| !c.pose.is_empty()),
                |part| controls.is_some_and(|c| c.part_parameters.contains_key(part)),
            )
        }))
    }
    pub fn plan(&self, handle: MotionHandle) -> Result<&MotionPlan, Status> {
        self.0.check_handle(handle.generation, handle.namespace)?;
        Ok(&self.0.motions[handle.index])
    }
    pub fn instance(&self) -> Instance {
        Instance::new(self.clone())
    }
}

impl std::fmt::Debug for CompiledModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompiledModel")
            .field("namespace", &self.namespace())
            .field("generation", &self.0.generation)
            .finish_non_exhaustive()
    }
}
