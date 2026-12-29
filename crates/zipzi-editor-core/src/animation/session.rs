//! Playback state transitions and reconciliation after document edits.
use super::*;

impl AnimationSession {
    pub fn inspected_parameter(&self) -> Option<&str> {
        self.selection
            .inspected
            .as_ref()
            .filter(|object| object.kind == crate::ObjectKind::Parameter)
            .map(|object| object.id.as_str())
    }

    pub fn preview_effects(&self) -> AnimationPreviewEffects {
        if self.setup_trial_active() {
            return AnimationPreviewEffects {
                expressions: !self.expression_schedule().is_empty(),
                motion_fades: false,
                physics: !self.physics_preview.bypass,
            };
        }
        let result = self.preview_mode == AnimationPreviewMode::Result;
        let manual = self.physics_preview.manual;
        AnimationPreviewEffects {
            expressions: self.expressions_enabled
                && (result || manual)
                && (!manual || self.mode.cursor().is_some()),
            motion_fades: result && !manual && self.motion_fades_enabled,
            physics: (result || manual) && !self.physics_preview.bypass,
        }
    }

    /// Expression selected for the current preview, including an interactive trial.
    pub fn preview_expression(&self) -> Option<&str> {
        match self.mode.cursor() {
            Some(cursor) => cursor
                .expressions
                .last()
                .map(|trigger| trigger.expression_id.as_str()),
            None => self.expression.as_deref(),
        }
    }

    pub(crate) fn expression_schedule(&self) -> &[ExpressionTrigger] {
        match self.mode.cursor() {
            Some(cursor) => &cursor.expressions,
            None => &self.expressions,
        }
    }

    pub fn is_scrubbing(&self) -> bool {
        self.scrubbing
    }
    /// Last SDK result coordinates, retained while inspecting raw clip values.
    pub fn result_playback_position(&self) -> Option<&zipzi_animation::MotionPlaybackPosition> {
        self.result_position.as_ref()
    }
    pub(super) fn result_loop_index(&self, clip: &zipzi_core::document::MotionClipView) -> u64 {
        self.result_position
            .as_ref()
            .filter(|position| clip.looping && position.motion_id == clip.id)
            .map_or(0, |position| position.loop_index)
    }
    pub(crate) fn new(document: &Document) -> Self {
        Self {
            physics_preview: Default::default(),
            mode: PlaybackMode::Timeline,
            selection: AnimationSelection::default(),
            motion: None,
            clip_preview: None,
            expression: None,
            expressions: Vec::new(),
            time: 0.,
            edit_time: 0.,
            head_located: true,
            preview_mode: AnimationPreviewMode::default(),
            expressions_enabled: true,
            motion_fades_enabled: true,
            preview_loop: true,
            playback_speed: 1.,
            candidate: None,
            result_position: None,
            playing: false,
            loop_position: false,
            presented: None,
            error: None,
            model_generation: document.animation_generation(),
            document_revision: document.model_generation(),
            editor_state: document.skeletal_document().editor_state_handle(),
            preview_generation: 1,
            frames: provenance::AnimationFramePipeline::default(),
            scrubbing: false,
            range_playback: None,
            range_resume: None,
            range_events: AnimationRangeEvents::default(),
        }
    }
    pub(crate) fn physics_input_changed(&mut self) {
        self.frames.mark_target_dirty();
        self.error = None;
    }
    pub(crate) fn property_preview_changed(&mut self) {
        self.frames.source = None;
        self.rebuild();
    }
    pub(crate) fn weight_preview_changed(&mut self, continuing: bool) {
        // Let completed samples from the same drag reach the screen in request
        // order. Starting, committing and rolling back still reject stale frames.
        if continuing {
            self.frames.source = None;
            self.frames.mark_target_dirty();
            self.error = None;
        } else {
            self.property_preview_changed();
        }
    }

    pub(crate) fn pause(&mut self) {
        self.playing = false;
        // An explicit pause needs a fresh request even at an unchanged time.
        // Requests already in flight cannot replace this target frame.
        self.reset_range_playback();
    }
    pub(crate) fn set_candidate(&mut self, candidate: Option<TimelineCandidateIdentity>) {
        // Revisions inside one edit are successive preview targets, not new
        // acceptance epochs. Let in-flight work make progress while input keeps
        // replacing the queued target. Begin, commit and cancel remain barriers.
        let continuing = self
            .candidate
            .zip(candidate)
            .is_some_and(|(old, new)| old.edit == new.edit && old.revision <= new.revision);
        if !continuing {
            self.pause();
            self.preview_generation += 1;
        }
        self.candidate = candidate;
        self.frames.source = None;
        self.error = None;
    }
    pub(crate) fn barrier(&mut self) {
        if self.scrubbing {
            // A completed drag sample can be ahead of the final pointer target.
            self.presented = None;
        }
        self.scrubbing = false;
        self.frames.barrier();
    }
    pub(crate) fn rebuild(&mut self) {
        // Configuration changes must keep a running manual trial alive.
        let manual_playing = self.physics_preview.manual && self.playing;
        self.pause();
        self.playing = manual_playing;
        self.preview_generation += 1;
        self.presented = None;
        self.error = None;
    }
    pub(super) fn expression_schedule_changed(&mut self) {
        if self.range_playback.is_some() {
            self.barrier();
            self.preview_generation += 1;
            self.error = None;
        } else {
            let playing = self.playing;
            self.rebuild();
            self.playing = playing;
        }
    }
    pub(super) fn new_run(&mut self) {
        self.clip_preview = None;
        self.edit_time = 0.;
        self.head_located = true;
        self.result_position = None;
        self.loop_position = false;
        self.expressions.clear();
        if let Some(id) = &self.expression {
            self.expressions.push(ExpressionTrigger {
                expression_id: id.clone(),
                time: 0.,
                transition: ExpressionTransition::Fade,
            });
        }
        self.rebuild();
    }
    pub(super) fn locate(&mut self, time: f32) {
        self.head_located = true;
        self.loop_position = false;
        self.time = time;
        self.pause();
        // Permit a backward frame in this recipe without dropping the SDK seek cache.
        self.presented = None;
        self.error = None;
    }
    pub(crate) fn reconcile(&mut self, document: &Document) {
        let generation = document.animation_generation();
        let revision = document.model_generation();
        if generation == self.model_generation && revision == self.document_revision {
            return;
        }
        self.document_revision = revision;
        let model = document.skeletal_document();
        let current_state = model.editor_state_handle();
        if generation == self.model_generation
            && !Arc::ptr_eq(&self.editor_state, &current_state)
            && !self
                .editor_state
                .hidden_objects()
                .eq(current_state.hidden_objects())
        {
            // Refresh the viewport at the current time and reject earlier visibility.
            self.frames.barrier();
        }
        self.editor_state = current_state;
        self.reconcile_cursor_bindings(document);
        let index = document.object_index();
        self.selection
            .selected_objects
            .retain(|o| index.get(o).is_some());
        if !self.selection.vertices.is_empty() {
            let states = document.object_state_index();
            let available: std::collections::HashMap<_, _> = self
                .selection
                .selected_objects
                .iter()
                .filter(|o| {
                    o.kind == crate::ObjectKind::Mesh
                        && states.state(o).visible()
                        && !states.is_locked(o)
                })
                .filter_map(|object| {
                    let mesh = model.mesh(&object.id)?;
                    let ids: std::collections::HashSet<_> =
                        mesh.vertex_ids.iter().copied().collect();
                    Some((object, ids))
                })
                .collect();
            self.selection.vertices.retain(|c| {
                available
                    .get(&c.object)
                    .is_some_and(|ids| ids.contains(&c.id))
            });
        }
        if self
            .selection
            .inspected_field
            .as_ref()
            .and_then(|c| c.object())
            .is_some_and(|o| index.get(&o).is_none())
        {
            self.selection.inspected_field = None;
        }
        if self
            .selection
            .inspected
            .as_ref()
            .is_some_and(|object| index.get(object).is_none())
        {
            self.selection.inspected = None;
        }
        // Library additions/removals do not change existing playback inputs.
        // Still retire a deleted active registration without activating a sibling.
        let motion_removed = self.motion.as_ref().is_some_and(|selection| {
            selection.entry.as_ref().is_some_and(|id| {
                document
                    .model()
                    .motion_registration(id)
                    .is_none_or(|(_, entry)| entry.clip_id != selection.clip_id)
            })
        });
        if generation == self.model_generation && !motion_removed {
            return;
        }
        self.model_generation = generation;
        // A committed edit may delete a selected track or change call wiring.
        if let Some(preview) = &mut self.clip_preview {
            if let Some(filter) = self.motion.as_ref().and_then(|motion| {
                zipzi_animation::ClipFilter::new(
                    &document.skeletal_document(),
                    &motion.clip_id,
                    preview.filter.selection(),
                )
                .ok()
            }) {
                preview.filter = Arc::new(filter);
            } else {
                self.clip_preview = None;
            }
        }
        self.frames.source = None;
        self.rebuild();
        if self.physics_preview.manual {
            let model = document.model();
            self.physics_preview
                .baseline
                .retain(|id, _| model.parameter(id).is_some());
            self.physics_preview
                .inputs
                .retain(|input| model.parameter(&input.parameter).is_some());
            if let Some(cursor) = self.mode.cursor_mut() {
                let exists = |trigger: &ExpressionTrigger| {
                    model.expression(&trigger.expression_id).is_some()
                };
                cursor.expressions.retain(exists);
                self.expressions.retain(exists);
                if self
                    .expression
                    .as_ref()
                    .is_some_and(|id| model.expression(id).is_none())
                {
                    self.expression = None;
                }
            }
            return;
        }
        if self.motion.is_none() && self.expression.is_none() && self.expressions.is_empty() {
            return;
        }
        let catalog = document.animation_catalog();
        if let Some(selection) = &self.motion {
            if let Some(resource) = catalog.motions.iter().find(|r| &r.selection == selection) {
                self.time = if !resource.playable() {
                    0.
                } else if self.preview_mode == AnimationPreviewMode::Editing {
                    // Raw preview uses clip-local time, including imported tail keys.
                    let end = document
                        .motion_definition(&selection.clip_id)
                        .unwrap()
                        .all_tracks()
                        .filter_map(|track| track.keys().next_back().map(|key| key.time))
                        .fold(resource.duration, f32::max);
                    self.edit_time.min(end)
                } else if resource.looping && !self.loop_position {
                    // A looping preview's clock includes completed cycles and
                    // timestamps the expression schedule and physics history.
                    self.time
                } else {
                    self.time.min(resource.duration)
                };
                if self.preview_mode == AnimationPreviewMode::Editing {
                    self.edit_time = self.time;
                } else if !resource.looping {
                    self.edit_time = self.edit_time.min(resource.duration);
                }
            } else {
                self.motion = None;
                self.clip_preview = None;
                self.time = 0.;
                self.edit_time = 0.;
                self.error = Some(AnimationFailure::MotionRemoved);
            }
        }
        let valid = |id: &str| {
            catalog
                .expressions
                .iter()
                .any(|r| r.id == id && r.unresolved_targets.is_empty())
        };
        let before = self.expressions.len();
        self.expressions
            .retain(|trigger| valid(&trigger.expression_id));
        if self.expression.as_ref().is_some_and(|id| !valid(id)) {
            self.expression = None;
            self.error = Some(AnimationFailure::ExpressionUnavailable);
        } else if before != self.expressions.len() {
            self.error = Some(AnimationFailure::TriggersRemoved);
        }
    }
}
