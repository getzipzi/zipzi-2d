//! Timeline projections and session state. Persistent edits belong to the SDK.
mod projection;
pub use projection::*;
mod editing;
pub use editing::*;
mod curve_settings;
mod mesh_deform;
pub use curve_settings::*;
mod curve_geometry;
mod identity;
pub(crate) use identity::TimelinePanels;
pub use identity::*;
mod clipboard;
pub use clipboard::TimelinePasteTarget;
mod loop_range;
pub use loop_range::*;
mod retiming;
pub use retiming::*;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TimelineChannelId {
    Parameter(String),
    Model(String),
    PartOpacity(String),
    Bone {
        bone_id: String,
        channel: zipzi_core::skeleton::BoneChannel,
    },
    Constraint {
        id: String,
        channel: zipzi_core::skeleton::ConstraintChannel,
    },
    PhysicsReset(String),
    MeshDeform(String),
    Skeletal(String),
    ObjectTrack {
        owner: crate::ObjectRef,
        track_id: String,
    },
    Unresolved {
        category: String,
        runtime_id: String,
    },
}

impl TimelineChannelId {
    pub(crate) fn visible_in(&self, mode: TimelineDisplayMode) -> bool {
        mode == TimelineDisplayMode::Overview || self.has_scalar_value()
    }

    pub fn object(&self) -> Option<crate::ObjectRef> {
        use crate::ObjectKind as K;
        let (kind, id) = match self {
            Self::ObjectTrack { owner, .. } => return Some(owner.clone()),
            Self::Bone { bone_id, .. } => (K::Bone, bone_id),
            Self::Constraint { id, .. } | Self::PhysicsReset(id) => (K::RigConstraint, id),
            Self::MeshDeform(id) => (K::Mesh, id),
            Self::PartOpacity(id) => (K::Part, id),
            Self::Parameter(id) => (K::Parameter, id),
            _ => return None,
        };
        Some(crate::ObjectRef::new(kind, id))
    }

    pub fn has_scalar_value(&self) -> bool {
        !matches!(
            self,
            Self::Skeletal(_)
                | Self::ObjectTrack { .. }
                | Self::MeshDeform(_)
                | Self::PhysicsReset(_)
        )
    }

    pub fn target(&self) -> Option<zipzi_core::document::MotionTrackTarget> {
        use zipzi_core::document::MotionTrackTarget as T;
        Some(match self {
            Self::Parameter(id) => T::Parameter {
                parameter_id: id.clone(),
            },
            Self::Model(id) => T::Model {
                runtime_id: id.clone(),
            },
            Self::PartOpacity(id) => T::PartOpacity {
                part_id: id.clone(),
            },
            Self::Bone { .. }
            | Self::ObjectTrack { .. }
            | Self::Skeletal(_)
            | Self::MeshDeform(_)
            | Self::Constraint { .. }
            | Self::PhysicsReset(_) => return None,
            Self::Unresolved {
                category,
                runtime_id,
            } => T::Unresolved {
                category: category.clone(),
                runtime_id: runtime_id.clone(),
            },
        })
    }
    pub fn from_target(target: &zipzi_core::document::MotionTrackTarget) -> Self {
        use zipzi_core::document::MotionTrackTarget as T;
        match target {
            T::Unspecified => Self::Unresolved {
                category: "NeedsConfiguration".into(),
                runtime_id: String::new(),
            },
            T::Parameter { parameter_id } => Self::Parameter(parameter_id.clone()),
            T::Model { runtime_id } => Self::Model(runtime_id.clone()),
            T::PartOpacity { part_id } => Self::PartOpacity(part_id.clone()),
            T::Unresolved {
                category,
                runtime_id,
            } => Self::Unresolved {
                category: category.clone(),
                runtime_id: runtime_id.clone(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TimelineCategory {
    Model,
    Parts,
    Unresolved,
    Skeletal,
    MeshDeforms,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TimelineRowId {
    Parameters,
    Object(crate::ObjectRef),
    Group(Option<String>),
    Category(TimelineCategory),
    Channel(TimelineChannelId),
    Track(String),
    Events,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimelineKeyRef {
    pub clip_id: String,
    pub track_id: String,
    pub key_id: String,
}
impl TimelineKeyRef {
    pub fn sdk(&self) -> zipzi_sdk::MotionKeyRef {
        zipzi_sdk::MotionKeyRef {
            track_id: self.track_id.clone(),
            key_id: self.key_id.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TimelineDisplayMode {
    #[default]
    Overview,
    Curves,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TimelineFilter {
    #[default]
    Animated,
    All,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum AnimationPreviewMode {
    Editing,
    #[default]
    Result,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimelineViewState {
    loop_range: Option<TimelineLoopRange>,
    pub collapsed: HashSet<TimelineRowId>,
    pub search: String,
    pub filter: TimelineFilter,
    pub mode: TimelineDisplayMode,
    pub time_range: (f64, f64),
    pub scroll: f64,
    pub normalized: bool,
    pub snap: bool,
    pub aligned_handles: bool,
    pub channels: BTreeSet<TimelineRowId>,
    /// The channel whose units the curve ruler displays, without hiding peers.
    pub curve_focus: Option<TimelineChannelId>,
    pub keys: BTreeSet<TimelineKeyRef>,
    pub events: BTreeSet<String>,
    pub reveal_row: Option<TimelineRowId>,
    pub(crate) mesh_vertex_selections:
        HashMap<String, std::collections::BTreeMap<zipzi_core::VertexId, f32>>,
    pub(crate) mesh_deform_vertices: HashMap<String, zipzi_core::VertexId>,
    pub(crate) mesh_deform_influences: HashMap<(String, zipzi_core::VertexId), u32>,
}
impl Default for TimelineViewState {
    fn default() -> Self {
        Self {
            loop_range: None,
            collapsed: HashSet::new(),
            search: String::new(),
            filter: TimelineFilter::Animated,
            mode: TimelineDisplayMode::Overview,
            time_range: (0., 2.),
            scroll: 0.,
            normalized: true,
            snap: true,
            aligned_handles: false,
            channels: BTreeSet::new(),
            curve_focus: None,
            keys: BTreeSet::new(),
            events: BTreeSet::new(),
            reveal_row: None,
            mesh_vertex_selections: HashMap::default(),
            mesh_deform_vertices: HashMap::default(),
            mesh_deform_influences: HashMap::default(),
        }
    }
}

impl TimelineViewState {
    pub fn loop_range(&self) -> Option<TimelineLoopRange> {
        self.loop_range
    }

    /// Keep the current zoom while bringing an explicitly located time into view.
    pub fn reveal_time(&mut self, time: f64) {
        let (left, right) = self.time_range;
        let width = right - left;
        let margin = width * 0.05;
        if time < left + margin || time > right - margin {
            let left = (time - width / 2.).max(0.);
            self.time_range = (left, left + width);
        }
    }
}

pub(crate) struct TimelineClipState {
    pub view: TimelineViewState,
    pub projection: Arc<TimelineProjection>,
    pub visible: Arc<[TimelineRow]>,
    pub generation: u64,
}
impl TimelineClipState {
    fn reveal(&mut self, keys: &[TimelineKeyRef]) {
        let tracks: HashSet<_> = keys.iter().map(|key| &key.track_id).collect();
        let mut ancestors: Vec<&TimelineRow> = Vec::new();
        let mut channels = BTreeSet::new();
        for row in self.projection.rows.iter() {
            while ancestors
                .last()
                .is_some_and(|parent| parent.depth >= row.depth)
            {
                ancestors.pop();
            }
            if row.track_id.as_ref().is_some_and(|id| tracks.contains(id)) {
                if row
                    .channel
                    .as_ref()
                    .is_some_and(|c| !c.visible_in(self.view.mode))
                {
                    self.view.mode = TimelineDisplayMode::Overview;
                }
                channels.insert(row.id.clone());
                for parent in &ancestors {
                    self.view.collapsed.remove(&parent.id);
                }
                self.view.reveal_row = Some(row.id.clone());
            }
            ancestors.push(row);
        }
        self.view.keys = keys.iter().cloned().collect();
        self.view.events.clear();
        self.view.channels = channels;
        if !self.view.search.is_empty()
            && self
                .projection
                .visible_rows(&self.view)
                .iter()
                .filter(|row| self.view.channels.contains(&row.id))
                .count()
                < self.view.channels.len()
        {
            self.view.search.clear();
        }
        if let Some(key) = keys.first().and_then(|key| self.projection.key(key)) {
            self.view.reveal_time(key.time);
        }
        self.refresh_visible();
    }
    fn refresh_visible(&mut self) {
        self.visible = self.projection.visible_rows(&self.view).into();
        self.retain_selection();
    }
    fn retain_selection(&mut self) {
        let visible_tracks: HashSet<_> = self
            .visible
            .iter()
            .flat_map(|row| {
                row.track_id.iter().chain(
                    row.summary
                        .iter()
                        .flat_map(|s| s.keys.iter().map(|k| &k.track_id)),
                )
            })
            .collect();
        self.view.keys.retain(|key| {
            self.projection.key(key).is_some()
                && (visible_tracks.contains(&key.track_id)
                    || (self.view.search.trim().is_empty()
                        && self.view.collapsed.contains(&TimelineRowId::Parameters)
                        && self
                            .projection
                            .tracks
                            .get(&key.track_id)
                            .is_some_and(|t| matches!(t.channel, TimelineChannelId::Parameter(_)))))
        });
        self.view
            .events
            .retain(|id| self.projection.events.iter().any(|event| &event.id == id));
        let ids: HashSet<_> = self.visible.iter().map(|row| &row.id).collect();
        self.view.channels.retain(|row| ids.contains(row));
        if self.view.curve_focus.as_ref().is_some_and(|channel| {
            !self.visible.iter().any(|row| {
                self.view.channels.contains(&row.id) && row.channel.as_ref() == Some(channel)
            })
        }) {
            self.view.curve_focus = None;
        }
    }
}

#[derive(Default)]
pub(crate) struct TimelineSession {
    pub clips: HashMap<String, TimelineClipState>,
    pub active: Option<String>,
    pub edit: Option<TimelineEdit>,
    pub clipboard: Option<clipboard::TimelineClipboard>,
    pub next_edit: u64,
    pub binding_generation: u64,
}
impl TimelineSession {
    pub fn reconcile(&mut self, document: &crate::Document, active: Option<&str>) {
        self.clips.retain(|id, state| {
            let Some(clip) = document.motion_definition(id) else {
                return false;
            };
            state.view.loop_range = state
                .view
                .loop_range
                .and_then(|range| range.intersect_duration(f64::from(clip.duration)));
            true
        });
        let active = active
            .filter(|id| document.motion_definition(id).is_some())
            .map(str::to_owned);
        if self.active != active {
            self.binding_generation += 1;
        }
        self.active = active;
        let Some(id) = &self.active else {
            return;
        };
        let generation = document.model_generation();
        let state = self.clips.entry(id.clone()).or_insert_with(|| {
            let projection =
                Arc::new(TimelineProjection::new(document, id).expect("valid active clip"));
            let view = TimelineViewState {
                time_range: (0., projection.display_end),
                ..Default::default()
            };
            let visible = projection.visible_rows(&view).into();
            TimelineClipState {
                view,
                projection,
                visible,
                generation,
            }
        });
        if state.generation != generation {
            state.projection =
                Arc::new(TimelineProjection::new(document, id).expect("valid active clip"));
            state.generation = generation;
            state.refresh_visible();
        }
    }
    pub fn current(&self) -> Option<&TimelineClipState> {
        self.clips.get(self.active.as_ref()?)
    }
    pub fn current_mut(&mut self) -> Option<&mut TimelineClipState> {
        self.clips.get_mut(self.active.as_ref()?)
    }
}

/// Recognize exact grid times and their stored f32 representation.
pub(crate) fn represented_timeline_frame(time: f64, fps: f32) -> Option<f64> {
    let fps = f64::from(fps);
    let frame = (time * fps).round();
    let grid_time = frame / fps;
    (time == grid_time || time == f64::from(grid_time as f32)).then_some(frame)
}

/// Frame snapping is a command decision. Imported times are never quantized by projection.
pub fn timeline_time(time: f64, fps: f32, snap: bool) -> anyhow::Result<f32> {
    anyhow::ensure!(
        time.is_finite() && fps.is_finite() && fps > 0.,
        "Invalid timeline time or FPS"
    );
    let time = if snap {
        (time * f64::from(fps)).round() / f64::from(fps)
    } else {
        time
    };
    let time = time as f32;
    anyhow::ensure!(time.is_finite(), "Time is outside f32 precision");
    Ok(time)
}
