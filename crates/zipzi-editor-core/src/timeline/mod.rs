//! Timeline projections and session state. Persistent edits belong to the SDK.
mod input_sources;
pub(crate) use input_sources::trace_inputs;
mod onion;
pub use onion::*;
use zipzi_core::function::PropertyKey as StateProperty;
mod calls;
mod tabs;
pub use tabs::{DefinitionView, EditTarget, FunctionTab, SourceRoute};
pub(crate) use tabs::{FunctionTabs, TargetMode};
mod remap;
pub use remap::*;
mod editor;
pub use editor::*;
mod parameter_preview;
mod parameter_properties;
pub use parameter_preview::{ParameterGroup, ParameterPreview};
mod shared;
mod steps;
pub use parameter_properties::*;
pub use shared::{SampleAction, SampleState, SharedSampleRow};
pub(crate) use steps::step_label;
mod function_view;
pub use function_view::*;
mod projection;
pub use projection::*;
mod editing;
pub use editing::*;
mod curve_settings;
mod mesh_deform;
pub use curve_settings::*;
mod curve_geometry;
pub use curve_geometry::curve_path;
mod identity;
pub(crate) use identity::TimelinePanels;
pub use identity::*;
mod clipboard;
pub use clipboard::TimelinePasteTarget;
mod loop_range;
pub use loop_range::*;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TimelineChannelId {
    Property(StateProperty),
    Model(String),
    PhysicsReset(String),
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

impl From<zipzi_core::function::PropertyKey> for TimelineChannelId {
    fn from(key: zipzi_core::function::PropertyKey) -> Self {
        Self::Property(key)
    }
}

impl TimelineChannelId {
    pub(crate) fn visible_in(&self, mode: TimelineDisplayMode) -> bool {
        mode == TimelineDisplayMode::Overview || self.has_scalar_value()
    }

    pub fn object(&self) -> Option<crate::ObjectRef> {
        use crate::ObjectKind as K;
        let (kind, id) = match self {
            Self::ObjectTrack { owner, .. } => return Some(owner.clone()),
            Self::Property(StateProperty::Selection { member: t }) => {
                return Some(steps::object(t));
            }
            Self::Property(StateProperty::SlotColor { slot, .. }) => (K::Slot, slot),
            Self::Property(StateProperty::Bone { bone: bone_id, .. }) => (K::Bone, bone_id),
            Self::Property(StateProperty::Constraint { constraint: id, .. })
            | Self::PhysicsReset(id) => (K::RigConstraint, id),
            Self::Property(StateProperty::MeshOrder { mesh: id })
            | Self::Property(StateProperty::MeshAppearance { mesh: id, .. })
            | Self::Property(StateProperty::MeshGeometry { mesh: id }) => (K::Mesh, id),
            Self::Property(
                StateProperty::PartOrder { part: id } | StateProperty::PartOpacity { part: id },
            ) => (K::Part, id),
            Self::Property(StateProperty::GlueIntensity { glue }) => (K::Glue, glue),
            Self::Property(
                StateProperty::Rotation { deformer, .. }
                | StateProperty::DeformerAppearance { deformer, .. }
                | StateProperty::WarpPoints { deformer },
            ) => (K::Deformer, deformer),
            Self::Property(StateProperty::Parameter { parameter: id }) => (K::Parameter, id),
            // Parameter projections also resolve their targets here. Keep
            // this exhaustive so each new property has an explicit owner.
            Self::Property(StateProperty::ModelOpacity)
            | Self::Model(_)
            | Self::Skeletal(_)
            | Self::Unresolved { .. } => return None,
        };
        Some(crate::ObjectRef::new(kind, id))
    }

    pub fn has_scalar_value(&self) -> bool {
        !matches!(
            self,
            Self::Property(StateProperty::Selection { .. })
                | Self::Skeletal(_)
                | Self::ObjectTrack { .. }
                | Self::Property(StateProperty::WarpPoints { .. })
                | Self::Property(StateProperty::MeshGeometry { .. })
                | Self::PhysicsReset(_)
        )
    }

    pub fn target(&self) -> Option<zipzi_core::document::MotionTrackTarget> {
        use zipzi_core::document::MotionTrackTarget as T;
        Some(match self {
            Self::Property(key) if key.motion_contribution().is_some() => {
                T::Property { key: key.clone() }
            }
            Self::Model(id) => T::Model {
                runtime_id: id.clone(),
            },
            Self::Property(_)
            | Self::ObjectTrack { .. }
            | Self::Skeletal(_)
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
            T::Property { key } => Self::Property(key.clone()),
            T::Model { runtime_id } => Self::Model(runtime_id.clone()),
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
impl TimelineRowId {
    pub fn property_group(target: &crate::ObjectRef) -> Self {
        match target.kind {
            crate::ObjectKind::Parameter => Self::Parameters,
            crate::ObjectKind::Document => Self::Category(TimelineCategory::Model),
            _ => Self::Object(target.clone()),
        }
    }

    fn for_object(object: &crate::ObjectRef) -> Self {
        if object.kind == crate::ObjectKind::Parameter {
            Self::Channel(TimelineChannelId::Property(StateProperty::Parameter {
                parameter: object.id.clone(),
            }))
        } else {
            Self::Object(object.clone())
        }
    }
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
    pub mode: TimelineDisplayMode,
    /// Connection view, independent of the stored axis and selection.
    pub connections: bool,
    /// Disclosure in Connections is independent of track and key selection.
    pub connection_branches: Option<HashSet<String>>,
    pub time_range: (f64, f64),
    pub scroll: f64,
    pub normalized: bool,
    pub snap: bool,
    pub aligned_handles: bool,
    pub channels: BTreeSet<TimelineRowId>,
    /// The channel whose units the curve ruler displays, without hiding peers.
    pub curve_focus: Option<TimelineChannelId>,
    selection_revision: u64,
    pub keys: BTreeSet<TimelineKeyRef>,
    /// Call argument selected by name, including an unkeyed argument.
    pub focused_call: Option<String>,
    function_keys: Option<CallKeySelection>,
    pub events: BTreeSet<String>,
    pub reveal_row: Option<TimelineRowId>,
    pub(crate) mesh_deform_vertices: HashMap<String, zipzi_core::VertexId>,
    pub(crate) mesh_deform_influences: HashMap<(String, zipzi_core::VertexId), u32>,
}
impl Default for TimelineViewState {
    fn default() -> Self {
        Self {
            loop_range: None,
            collapsed: HashSet::new(),
            search: String::new(),
            mode: TimelineDisplayMode::Overview,
            connections: false,
            connection_branches: None,
            time_range: (0., 2.),
            scroll: 0.,
            normalized: true,
            snap: true,
            aligned_handles: false,
            channels: BTreeSet::new(),
            curve_focus: None,
            selection_revision: 0,
            keys: BTreeSet::new(),
            focused_call: None,
            function_keys: None,
            events: BTreeSet::new(),
            reveal_row: None,
            mesh_deform_vertices: HashMap::default(),
            mesh_deform_influences: HashMap::default(),
        }
    }
}

/// The same visibility rules govern row rendering, multi-row K and slider highlights.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParameterRowFilter {
    search: String,
    collapsed: HashSet<TimelineRowId>,
}

impl ParameterRowFilter {
    pub fn active(&self) -> bool {
        !self.search.is_empty() || !self.collapsed.is_empty()
    }

    pub fn visible(&self, target: &crate::ObjectRef, name: &str) -> bool {
        if self.search.is_empty() {
            self.collapsed.is_empty()
                || !self
                    .collapsed
                    .contains(&TimelineRowId::property_group(target))
        } else {
            name.to_lowercase().contains(&self.search)
        }
    }
}

impl TimelineViewState {
    pub fn parameter_filter(&self) -> ParameterRowFilter {
        let search = self.search.trim().to_lowercase();
        // Search opens all matching groups without changing their saved folds.
        ParameterRowFilter {
            collapsed: if search.is_empty() {
                self.collapsed.clone()
            } else {
                HashSet::new()
            },
            search,
        }
    }
}

impl TimelineViewState {
    pub fn selection_revision(&self) -> u64 {
        self.selection_revision
    }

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
    timeline_input_id: Option<zipzi_core::state::ContentId>,
    clip: Arc<zipzi_core::document::MotionClipView>,
    unkeyed_object: Option<(crate::ObjectRef, String)>,
}
impl TimelineClipState {
    fn record_published_input(&mut self, model: &zipzi_core::state::DocumentState) {
        self.timeline_input_id = Some(model.timeline_input_id());
        self.clip = model
            .motion_handle(&self.projection.clip_id)
            .expect("published active clip");
    }

    pub(crate) fn set_located_object(
        &mut self,
        object: Option<(crate::ObjectRef, String)>,
        reveal: bool,
    ) {
        let id = object
            .as_ref()
            .map(|(object, _)| TimelineRowId::for_object(object));
        let unkeyed = object.filter(|_| {
            !self
                .projection
                .rows
                .iter()
                .any(|row| Some(&row.id) == id.as_ref())
        });
        let expand_parameters = reveal
            && matches!(
                id,
                Some(TimelineRowId::Channel(TimelineChannelId::Property(
                    StateProperty::Parameter { .. }
                )))
            )
            && self.view.search.trim().is_empty()
            && self.view.collapsed.remove(&TimelineRowId::Parameters);
        if self.unkeyed_object != unkeyed || expand_parameters {
            self.unkeyed_object = unkeyed;
            self.refresh_visible();
        }
        let row = id.filter(|id| self.visible.iter().any(|row| row.id == *id));
        if reveal {
            self.view.reveal_row = row;
        } else if matches!(self.view.reveal_row, Some(TimelineRowId::Object(_)))
            && self.view.reveal_row != row
        {
            self.view.reveal_row = None;
        }
    }

    fn follow_first_key(&mut self, baseline: &TimelineProjection) {
        let Some((object, _)) = &self.unkeyed_object else {
            return;
        };
        let id = TimelineRowId::for_object(object);
        if baseline.rows.iter().any(|row| row.id == id) {
            return;
        }
        let Some(start) = self.projection.rows.iter().position(|row| row.id == id) else {
            return;
        };
        let row = &self.projection.rows[start];
        let keys: Vec<_> = std::iter::once(row)
            .chain(
                self.projection.rows[start + 1..]
                    .iter()
                    .take_while(|child| child.depth > row.depth),
            )
            .flat_map(|row| row.keys.iter().cloned())
            .collect();
        if !keys.is_empty() {
            self.reveal(&keys);
        }
    }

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
        self.view.selection_revision += 1;
        self.view.focused_call = None;
        self.view.function_keys = None;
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
        let mut rows = self.projection.visible_rows(&self.view);
        self.append_unkeyed_row(&mut rows);
        self.visible = rows.into();
        self.retain_selection();
    }

    fn append_unkeyed_row(&self, rows: &mut Vec<TimelineRow>) {
        let Some((object, name)) = &self.unkeyed_object else {
            return;
        };
        let id = TimelineRowId::for_object(object);
        if !self.view.search.trim().is_empty()
            || self.projection.rows.iter().any(|row| row.id == id)
        {
            return;
        }
        if let TimelineRowId::Channel(channel) = &id {
            let header = rows
                .iter()
                .position(|row| row.id == TimelineRowId::Parameters)
                .unwrap_or_else(|| {
                    rows.insert(
                        0,
                        TimelineRow::group(TimelineRowId::Parameters, "Parameters".into(), 0),
                    );
                    0
                });
            if !self.view.collapsed.contains(&TimelineRowId::Parameters) {
                let offset = rows[header + 1..]
                    .iter()
                    .take_while(|row| row.depth > 0)
                    .count();
                let mut row = TimelineRow::group(id.clone(), name.clone(), 1);
                row.channel = Some(channel.clone());
                rows.insert(header + 1 + offset, row);
            }
        } else if self.view.mode == TimelineDisplayMode::Overview {
            rows.push(TimelineRow::group(id, name.clone(), 0));
        }
    }
    fn retain_selection(&mut self) {
        let previous = (
            self.view.keys.len(),
            self.view.events.len(),
            self.view.channels.len(),
        );
        let focus = self.view.curve_focus.is_some();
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
                        && self.projection.tracks.get(&key.track_id).is_some_and(|t| {
                            matches!(
                                t.channel,
                                TimelineChannelId::Property(StateProperty::Parameter { .. })
                            )
                        })))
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
        if previous
            != (
                self.view.keys.len(),
                self.view.events.len(),
                self.view.channels.len(),
            )
            || focus != self.view.curve_focus.is_some()
        {
            self.view.selection_revision += 1;
        }
    }
}

#[derive(Default)]
pub(crate) struct TimelineSession {
    pub(crate) parents: Vec<calls::Parent>,
    pub(crate) origin: Option<calls::ControlOrigin>,
    pub clips: HashMap<String, TimelineClipState>,
    pub active: Option<String>,
    pub edit: Option<TimelineEdit>,
    pub clipboard: Option<clipboard::TimelineClipboard>,
    inputs: HashMap<(String, String), TimelineViewState>,
    pub next_edit: u64,
    pub binding_generation: u64,
}
impl TimelineSession {
    pub fn reconcile(&mut self, document: &crate::Document, active: Option<&str>) {
        // Shortening a duration candidate must not discard the current loop range.
        let committed_view = document.committed_view();
        let committed = committed_view.model();
        self.clips.retain(|id, state| {
            let Some(clip) = committed.motion(id) else {
                return false;
            };
            if state
                .view
                .focused_call
                .as_ref()
                .is_some_and(|call| !committed.function_calls(id).any(|edge| &edge.id == call))
            {
                state.view.focused_call = None;
                state.view.selection_revision += 1;
            }
            state.view.loop_range = state
                .view
                .loop_range
                .and_then(|range| range.intersect_duration(f64::from(clip.duration)));
            true
        });
        let active = active
            .filter(|id| committed.motion(id).is_some())
            .map(str::to_owned);
        if self.active != active {
            if let Some(state) = self.current_mut() {
                state.set_located_object(None, false);
            }

            self.binding_generation += 1;
        }
        self.active = active;
        let Some(id) = &self.active else {
            return;
        };
        let clip = committed
            .motion_handle(id)
            .expect("active clip was checked");
        let timeline_input_id = Some(committed.timeline_input_id());
        let state = self.clips.entry(id.clone()).or_insert_with(|| {
            let projection = Arc::new(TimelineProjection::from_clip(&committed_view, &clip));
            let view = TimelineViewState {
                time_range: (0., projection.display_end),
                ..Default::default()
            };
            let visible = projection.visible_rows(&view).into();
            TimelineClipState {
                view,
                projection,
                visible,
                timeline_input_id,
                clip: clip.clone(),
                unkeyed_object: None,
            }
        });
        if state.timeline_input_id != timeline_input_id || !Arc::ptr_eq(&state.clip, &clip) {
            state.projection = Arc::new(TimelineProjection::from_clip(&committed_view, &clip));
            state.record_published_input(committed);
            if let Some((object, name)) = &mut state.unkeyed_object {
                let index = committed_view.object_index();
                if index.get(object).is_some() {
                    *name = index.name(object).to_owned();
                } else {
                    state.unkeyed_object = None;
                }
            }
            state.refresh_visible();
        }
        self.sync_path(committed);
    }
    pub fn current(&self) -> Option<&TimelineClipState> {
        self.clips.get(self.active.as_ref()?)
    }
    pub fn current_mut(&mut self) -> Option<&mut TimelineClipState> {
        self.clips.get_mut(self.active.as_ref()?)
    }
}

pub(crate) use zipzi_animation::represented_timeline_frame;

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
