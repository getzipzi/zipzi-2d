//! Editor playback commands and request construction.
use super::*;

impl Editor {
    pub fn set_animation_preview_effects(
        &mut self,
        document: DocumentId,
        effects: AnimationPreviewEffects,
    ) -> Result<()> {
        self.ensure_physics_preview_target(document)?;
        if self.is_setup_target() {
            return self.set_setup_effect(
                document,
                crate::SetupPreviewEffect::Physics,
                effects.physics,
            );
        }
        let animation = self.animation().unwrap();
        if animation.preview_effects() == effects {
            return Ok(());
        }
        let manual = animation.physics_preview.manual;
        let mode_changed = if manual || self.edit_target() == crate::EditTarget::Setup {
            false
        } else {
            let mode = if effects.is_enabled() {
                AnimationPreviewMode::Result
            } else {
                AnimationPreviewMode::Editing
            };
            let changed = self.animation().unwrap().preview_mode != mode;
            self.set_animation_preview_mode(document, mode)?;
            changed
        };
        let animation = &mut self.active_session_mut().unwrap().animation.playback;
        if !manual || animation.mode.cursor().is_some() {
            animation.expressions_enabled = effects.expressions;
        }
        if !manual {
            animation.motion_fades_enabled = effects.motion_fades;
        }
        animation.physics_preview.bypass = !effects.physics;
        if !mode_changed {
            animation.rebuild();
        }
        Ok(())
    }

    pub fn set_animation_preview_mode(
        &mut self,
        document: DocumentId,
        mode: AnimationPreviewMode,
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        if self.animation().unwrap().preview_mode != mode {
            ensure!(
                matches!(
                    self.edit_target(),
                    crate::EditTarget::Motion
                        | crate::EditTarget::Result
                        | crate::EditTarget::ChooseFunction
                ),
                "Leave the current editing target before changing the preview"
            );
            self.end_editing(document, crate::EditingLifecycle::ContextChange)?;
            if mode == AnimationPreviewMode::Editing && self.previewing_caller() {
                return self.resume_function(document);
            }
            if mode == AnimationPreviewMode::Result
                && let Some((motion, time)) = self.caller_playback()
            {
                self.remember_cursor();
                self.load_motion(document, motion)?;
                self.seek_timeline(document, time)?;
            }
        }
        self.set_physics_manual(document, false)?;
        self.cancel_timeline_edit();
        self.apply_animation_preview_mode(mode)?;
        Ok(())
    }

    pub(crate) fn apply_animation_preview_mode(
        &mut self,
        mode: AnimationPreviewMode,
    ) -> Result<bool> {
        let session = self.active_session_mut().unwrap();
        let animation = &mut session.animation.playback;
        if animation.preview_mode == mode {
            return Ok(false);
        }
        let local = if mode == AnimationPreviewMode::Editing {
            session
                .document
                .tabs
                .preview_cursor
                .take()
                .unwrap_or(animation.edit_time)
        } else {
            animation.edit_time
        };
        let time = if mode == AnimationPreviewMode::Result {
            if let Some(clip) = animation
                .motion
                .as_ref()
                .and_then(|motion| session.document.motion_definition(&motion.clip_id))
            {
                zipzi_animation::canonical_motion_seek_time(
                    &clip,
                    animation.result_loop_index(&clip),
                    local.min(clip.duration),
                )?
            } else {
                local
            }
        } else {
            local
        };
        if mode == AnimationPreviewMode::Result {
            session.document.tabs.preview_cursor = Some(local);
        }
        animation.edit_time = local;
        session.animation.timeline.binding_generation += 1;
        animation.clip_preview = None;
        animation.preview_mode = mode;
        animation.head_located = true;
        animation.time = time;
        animation.rebuild();
        animation.frames.source = None;
        Ok(true)
    }
    pub fn set_animation_preview_loop(
        &mut self,
        document: DocumentId,
        looping: bool,
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        self.cancel_timeline_edit();
        let animation = &mut self.active_session_mut().unwrap().animation.playback;
        animation.preview_loop = looping;
        Ok(())
    }
    pub fn set_animation_playback_speed(&mut self, document: DocumentId, speed: f32) -> Result<()> {
        self.ensure_animation_target(document)?;
        ensure!(
            speed.is_finite() && (0.25..=4.).contains(&speed),
            "Invalid playback speed"
        );
        self.active_session_mut()
            .unwrap()
            .animation
            .playback
            .playback_speed = speed;
        Ok(())
    }
    pub fn animation_viewport_revision(&self) -> Option<u64> {
        self.active_id()
            .zip(self.primary_viewport_id())
            .and_then(|(document, viewport)| {
                self.viewport_state(document, viewport)
                    .map(|state| state.revision)
            })
    }
    pub fn invalidate_animation(&mut self) {
        if let Some(session) = self.active_session_mut() {
            session.animation.playback.barrier();
        }
    }
    /// Cancel outstanding evaluation results without ending playback or a
    /// Timeline scrub when the last animation viewport becomes hidden.
    pub fn invalidate_animation_requests(&mut self) {
        if let Some(session) = self.active_session_mut() {
            session.animation.playback.frames.barrier();
        }
    }
    pub fn animation_playable(&self) -> bool {
        if !matches!(
            self.edit_target(),
            crate::EditTarget::Motion
                | crate::EditTarget::Result
                | crate::EditTarget::ChooseFunction
        ) {
            return false;
        }
        self.animation().is_some_and(|a| {
            if a.preview_mode == AnimationPreviewMode::Editing && a.motion.is_none() {
                return false;
            }
            (a.playing && !a.physics_preview.manual)
                || (a.motion.is_none() && a.expression.is_some())
                || a.motion.as_ref().is_some_and(|selection| {
                    self.document().is_some_and(|d| {
                        d.animation_catalog()
                            .motions
                            .iter()
                            .any(|r| &r.selection == selection && r.playable())
                    })
                })
        })
    }
    pub fn animation(&self) -> Option<&AnimationSession> {
        self.active_session()
            .map(|session| &session.animation.playback)
    }
    pub fn select_motion(
        &mut self,
        document: DocumentId,
        mut selection: MotionSelection,
    ) -> Result<()> {
        ensure!(self.active_id() == Some(document), "Document changed");
        let session = self
            .active_session()
            .ok_or_else(|| anyhow::anyhow!("No active document"))?;
        if selection.entry.is_none() {
            selection.entry = session
                .document()
                .model()
                .motion_roots()
                .iter()
                .find(|e| e.clip_id == selection.clip_id)
                .map(|e| e.id.clone());
        }
        ensure!(
            session
                .document()
                .animation_catalog()
                .motions
                .iter()
                .any(|r| r.selection == selection),
            "Motion registration no longer exists"
        );
        self.prepare_motion_tab(document, &selection)?;
        self.load_motion(document, selection)
    }

    fn load_motion(&mut self, document: DocumentId, selection: MotionSelection) -> Result<()> {
        self.ensure_animation_target(document)?;
        self.set_physics_manual(document, false)?;
        self.cancel_timeline_edit();
        let session = self.active_session_mut().unwrap();
        session.animation.playback.selection.inspected = Some(crate::ObjectRef::new(
            crate::ObjectKind::Motion,
            &selection.clip_id,
        ));
        session.animation.playback.selection.inspected_field = None;
        session.animation.timeline.parents.clear();
        session.animation.timeline.origin = None;
        session.animation.playback.motion = Some(selection);
        // A newly registered entry may not exist in the ongoing run's snapshot.
        session.animation.playback.frames.source = None;
        session.animation.playback.time = 0.;
        session.animation.playback.new_run();
        session.reconcile_animation();
        Ok(())
    }
    pub(crate) fn clear_active_motion(&mut self) {
        let session = self.active_session_mut().unwrap();
        session.animation.timeline.parents.clear();
        session.animation.timeline.origin = None;
        let playback = &mut session.animation.playback;
        playback.motion = None;
        playback.selection = Default::default();
        playback.time = 0.;
        playback.frames.source = None;
        playback.new_run();
        session.reconcile_animation();
    }
    pub fn select_expression(&mut self, document: DocumentId, expression_id: String) -> Result<()> {
        if self.is_setup_target() {
            return self.preview_setup_expression(document, expression_id);
        }
        self.ensure_animation_target(document)?;
        if !self.cursor_physics_active() {
            self.set_physics_manual(document, false)?;
        }
        self.cancel_timeline_edit();
        let session = self.active_session_mut().unwrap();
        let catalog = session.document().animation_catalog();
        let resource = catalog
            .expressions
            .iter()
            .find(|r| r.id == expression_id)
            .ok_or_else(|| anyhow::anyhow!("Expression no longer exists"))?;
        let _ = resource; // Per-entry diagnostics do not prevent activation.
        let animation = &mut session.animation.playback;
        let playing = animation.playing;
        let transition = if playing {
            ExpressionTransition::Fade
        } else {
            ExpressionTransition::Immediate
        };
        animation.selection.inspected_field = None;
        animation.selection.inspected = Some(crate::ObjectRef::new(
            crate::ObjectKind::Expression,
            &expression_id,
        ));
        if let Some(cursor) = animation.mode.cursor_mut() {
            if cursor.expressions.last().is_none_or(|trigger| {
                trigger.expression_id != expression_id
                    || trigger.time > animation.time
                    || (!playing && trigger.transition != transition)
            }) {
                // New expressions can be added without invalidating an ongoing preview.
                if animation.frames.source.as_ref().is_some_and(|source| {
                    source
                        .evaluation_snapshot()
                        .document()
                        .expression(&expression_id)
                        .is_none()
                }) {
                    animation.frames.source = None;
                }
                cursor.expressions.retain(|trigger| {
                    trigger.time < animation.time || (playing && trigger.time == animation.time)
                });
                cursor.expressions.push(ExpressionTrigger {
                    expression_id,
                    time: animation.time,
                    transition,
                });
                animation.rebuild();
            }
            return Ok(());
        }
        if animation.expression.as_ref() == Some(&expression_id)
            && animation
                .expressions
                .iter()
                .rev()
                .find(|trigger| trigger.time <= animation.time)
                .is_some_and(|trigger| {
                    trigger.expression_id == expression_id
                        && (animation.playing
                            || trigger.transition == ExpressionTransition::Immediate)
                })
        {
            return Ok(());
        }
        // A paused click replaces this time's choice. Earlier triggers remain
        // replayable, but the immediate activation cuts their runtime queue.
        animation.expressions.retain(|trigger| {
            trigger.time < animation.time || (playing && trigger.time == animation.time)
        });
        animation.expressions.push(ExpressionTrigger {
            expression_id: expression_id.clone(),
            time: animation.time,
            transition,
        });
        animation.expression = Some(expression_id);
        animation.expression_schedule_changed();
        Ok(())
    }
    /// Remove this expression from the temporary schedule, including earlier
    /// triggers so a rewind cannot re-activate the muted expression.
    pub fn remove_preview_expression(&mut self, document: DocumentId, id: &str) -> Result<()> {
        if self.is_setup_target() {
            return self.remove_setup_expression(document, Some(id));
        }
        self.ensure_animation_target(document)?;
        self.cancel_timeline_edit();
        let animation = &mut self.active_session_mut().unwrap().animation.playback;
        if let Some(cursor) = animation.mode.cursor_mut() {
            cursor.expressions.retain(|e| e.expression_id != id);
        } else {
            animation.expressions.retain(|e| e.expression_id != id);
            animation.expression = animation
                .expressions
                .iter()
                .rev()
                .find(|e| e.time <= animation.time)
                .map(|e| e.expression_id.clone());
        }
        animation.expression_schedule_changed();
        Ok(())
    }
    pub fn clear_expression(&mut self) -> Result<()> {
        let id = self
            .active_id()
            .ok_or_else(|| anyhow::anyhow!("No active document"))?;
        if self.is_setup_target() {
            return self.remove_setup_expression(id, None);
        }
        self.ensure_animation_target(id)?;
        self.cancel_timeline_edit();
        let animation = &mut self.active_session_mut().unwrap().animation.playback;
        animation.selection.inspected = animation
            .motion
            .as_ref()
            .map(|motion| crate::ObjectRef::new(crate::ObjectKind::Motion, &motion.clip_id));
        if let Some(cursor) = animation.mode.cursor_mut() {
            cursor.expressions.clear();
        } else {
            animation.expression = None;
            animation.expressions.clear();
        }
        animation.expression_schedule_changed();
        Ok(())
    }
    pub fn reset_animation(&mut self) -> Result<()> {
        ensure!(
            self.edit_target() != crate::EditTarget::SetupWeights,
            "Return to the function to move the reference pose"
        );
        let id = self
            .active_id()
            .ok_or_else(|| anyhow::anyhow!("No active document"))?;
        self.ensure_animation_target(id)?;
        self.set_physics_manual(id, false)?;
        self.cancel_timeline_edit();
        let animation = &mut self.active_session_mut().unwrap().animation.playback;
        animation.motion = None;
        animation.expression = None;
        animation.selection.inspected = None;
        animation.expressions.clear();
        animation.time = 0.;
        animation.new_run();
        self.active_session_mut().unwrap().reconcile_animation();
        Ok(())
    }
    pub fn seek_animation(&mut self, document: DocumentId, time: f32) -> Result<()> {
        self.locate_animation(document, time, false, false)
    }
    pub fn seek_timeline(&mut self, document: DocumentId, time: f32) -> Result<()> {
        self.locate_animation(document, time, false, true)
    }
    pub fn scrub_timeline(&mut self, document: DocumentId, time: f32) -> Result<()> {
        self.locate_animation(document, time, true, true)
    }
    /// While the pointer moves, allow completed samples from this drag to be
    /// presented in request order. Finish with `seek_animation` for an exact target.
    pub fn scrub_animation(&mut self, document: DocumentId, time: f32) -> Result<()> {
        self.locate_animation(document, time, true, false)
    }
    /// The ruler can show retained source keys beyond the playback period.
    pub fn timeline_seek_end(&self) -> Option<f64> {
        let session = self.active_session()?;
        let state = session.animation.timeline.current()?;
        let end = state.projection.display_end;
        if session.animation.playback.preview_mode == AnimationPreviewMode::Result {
            let model = session.document.model();
            let clip = model.motion(&state.projection.clip_id)?;
            Some(end.max(f64::from(clip.playback_period())))
        } else {
            Some(end)
        }
    }

    fn locate_animation(
        &mut self,
        document: DocumentId,
        time: f32,
        scrubbing: bool,
        timeline: bool,
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        self.set_physics_manual(document, false)?;
        self.timeline_scrub_owner = None;
        ensure!(
            self.edit_target() != crate::EditTarget::SetupWeights,
            "Return to the function to move the reference pose"
        );
        self.cancel_timeline_edit();
        ensure!(time.is_finite() && time >= 0., "Invalid animation time");
        let timeline_end = timeline.then(|| self.timeline_seek_end()).flatten();
        let session = self.active_session_mut().unwrap();
        let catalog = session.document().animation_catalog();
        let motion = session
            .animation
            .playback
            .motion
            .as_ref()
            .and_then(|selection| catalog.motions.iter().find(|r| &r.selection == selection))
            .filter(|r| r.playable())
            .ok_or_else(|| anyhow::anyhow!("Select a seekable motion"))?;
        let animation = &mut session.animation.playback;
        let end = timeline_end.or_else(|| {
            session
                .animation
                .timeline
                .current()
                .map(|state| state.projection.display_end)
        });
        let playhead = time.min(end.map_or(motion.duration, |end| end as f32));
        let time = if timeline && animation.preview_mode == AnimationPreviewMode::Result {
            let model = session.document.model();
            let clip = model.motion(&motion.selection.clip_id).unwrap();
            // Keep the playhead on the source ruler while the composed preview
            // holds the last sample of the current playback cycle.
            zipzi_animation::canonical_motion_seek_time(
                clip,
                animation.result_loop_index(clip),
                playhead.min(clip.playback_period()),
            )?
        } else {
            playhead
        };
        animation.edit_time = playhead;
        if scrubbing && animation.scrubbing {
            // Keep the acceptance/cancellation epoch stable for the entire drag.
            // Replacing the queued target must not starve work already in flight.
            animation.time = time;
            animation.error = None;
        } else {
            animation.locate(time);
        }
        animation.scrubbing = scrubbing;
        animation.loop_position = motion.looping;
        Ok(())
    }
    pub fn pause_animation(&mut self) {
        self.timeline_scrub_owner = None;
        if let Some(session) = self.active_session_mut() {
            if session.animation.playback.playing || session.animation.playback.scrubbing {
                let animation = &mut session.animation.playback;
                if let Some(run) = &animation.range_playback {
                    let position = run.shown;
                    if let Some(position) = position {
                        animation.edit_time = position.local;
                        animation.time = animation.presented.as_ref().unwrap().time;
                    } else {
                        let animation_time = animation.edit_time;
                        animation.time = if animation.preview_mode == AnimationPreviewMode::Result {
                            zipzi_animation::canonical_motion_seek_time(
                                &run.clip,
                                animation
                                    .result_position
                                    .as_ref()
                                    .map_or(0, |p| p.loop_index),
                                animation_time,
                            )
                            .unwrap_or(animation.time)
                        } else {
                            animation_time
                        };
                    }
                    // The static redraw can be earlier than the last sampled target.
                    animation.head_located = true;
                    animation.pause();
                    animation.presented = None;
                    animation.range_resume = position.map(|p| p.local);
                    return;
                }
                if let Some(frame) = session.animation.playback.presented.as_ref().filter(|_| {
                    session.animation.playback.playing && !session.animation.playback.scrubbing
                }) {
                    session.animation.playback.time = frame.time;
                    if !session.animation.playback.physics_preview.manual {
                        session.animation.playback.edit_time = session
                            .animation
                            .playback
                            .motion
                            .as_ref()
                            .and_then(|motion| {
                                frame
                                    .motion_positions
                                    .iter()
                                    .find(|position| position.motion_id == motion.clip_id)
                            })
                            .map_or(frame.time, |position| position.local_time);
                    }
                }
                session.animation.playback.pause();
            }
        }
    }
    pub fn toggle_animation(&mut self) -> Result<()> {
        ensure!(
            self.edit_target() != crate::EditTarget::SetupWeights,
            "Return to the function to move the reference pose"
        );
        self.timeline_scrub_owner = None;
        let id = self
            .active_id()
            .ok_or_else(|| anyhow::anyhow!("No active document"))?;
        self.ensure_animation_target(id)?;
        self.cancel_timeline_edit();
        // Global transport always controls Animation, including when a manual
        // physics trial is running on its separate clock.
        if self.animation().unwrap().physics_preview.manual {
            self.set_physics_manual(id, false)?;
        }
        if self.animation().unwrap().playing {
            self.pause_animation();
            return Ok(());
        }
        let session = self.active_session_mut().unwrap();
        let catalog = session.document().animation_catalog();
        let motion = session
            .animation
            .playback
            .motion
            .as_ref()
            .and_then(|selection| catalog.motions.iter().find(|r| &r.selection == selection));
        let animation = &mut session.animation.playback;
        if animation.playing {
            animation.pause();
            return Ok(());
        }
        ensure!(
            motion.is_some_and(MotionResource::playable)
                || (animation.preview_mode == AnimationPreviewMode::Result
                    && motion.is_none()
                    && animation.expression.is_some()),
            "Select a playable motion or expression"
        );
        if animation.scrubbing {
            animation.pause();
        }
        let bounds = session
            .animation
            .timeline
            .current()
            .and_then(|clip| clip.view.loop_range())
            .filter(|range| range.enabled);
        if let Some((bounds, motion)) = bounds.zip(motion) {
            let clip = session
                .document
                .motion_definition(&motion.selection.clip_id)
                .unwrap();
            let (run, time) = animation.prepare_range_playback(
                bounds,
                clip,
                animation.range_resume == Some(animation.edit_time),
            )?;
            animation.time = time;
            animation.reset_range_playback();
            animation.range_playback = Some(run);
        } else if let Some(motion) = motion
            && !animation.preview_loop
            && animation.time >= animation.playback_end(motion)
        {
            animation.locate(0.);
            animation.edit_time = 0.;
            animation.result_position = None;
        }
        if session.document.onion.settings.enabled {
            animation.frames.barrier();
        }
        animation.error = None;
        animation.playing = true;
        animation.head_located = false;
        animation.loop_position = false;
        Ok(())
    }

    pub(crate) fn change_range_playback(
        &mut self,
        range: Option<crate::TimelineLoopRange>,
        keep_playing: bool,
    ) -> Result<()> {
        let session = self.active_session().unwrap();
        let animation = &session.animation.playback;
        if keep_playing && animation.physics_preview.manual {
            return Ok(());
        }
        let continuing = keep_playing && animation.playing;
        let next = if let Some(range) = range.filter(|_| continuing) {
            let clip = animation
                .motion
                .as_ref()
                .and_then(|motion| session.document().motion_definition(&motion.clip_id))
                .ok_or_else(|| anyhow::anyhow!("Select a playable motion"))?;
            Some(animation.prepare_range_playback(range, clip, animation.presented.is_some())?)
        } else {
            None
        };

        // The displayed pose is authoritative when handing off the clock.
        self.pause_animation();
        let animation = &mut self.active_session_mut().unwrap().animation.playback;
        animation.reset_range_playback();
        if let Some((run, time)) = next {
            animation.range_playback = Some(run);
            animation.time = time;
        }
        if continuing {
            animation.playing = true;
            animation.head_located = false;
            animation.loop_position = false;
        }
        Ok(())
    }
    pub fn rewind_animation(&mut self) -> Result<()> {
        ensure!(
            self.edit_target() != crate::EditTarget::SetupWeights,
            "Return to the function to move the reference pose"
        );
        let id = self
            .active_id()
            .ok_or_else(|| anyhow::anyhow!("No active document"))?;
        if self.animation().is_some_and(|a| a.physics_preview.manual) {
            return self.reset_physics_inputs(id);
        }
        self.ensure_animation_target(id)?;
        self.cancel_timeline_edit();
        let animation = &mut self.active_session_mut().unwrap().animation.playback;
        animation.locate(0.);
        animation.edit_time = 0.;
        animation.result_position = None;
        Ok(())
    }
    pub fn advance_animation_clock(&mut self, target: f32) {
        self.advance_animation_clock_precise(f64::from(target));
    }

    pub fn advance_animation_clock_precise(&mut self, target: f64) {
        if !target.is_finite() || target < 0. {
            return;
        }
        if let Some(animation) = self
            .active_session_mut()
            .map(|session| &mut session.animation.playback)
            && animation.playing
            && let Some(run) = &mut animation.range_playback
        {
            run.update(target);
            match run.sample_time(animation.preview_mode) {
                Ok(time) => animation.time = time,
                Err(error) => {
                    self.pause_animation();
                    self.active_session_mut().unwrap().animation.playback.error =
                        Some(AnimationFailure::from_error(&error));
                }
            }
            return;
        }
        let target = target as f32;
        if !target.is_finite() {
            return;
        }
        if let Some(session) = self.active_session_mut() {
            let catalog = session.document().animation_catalog();
            let motion = session
                .animation
                .playback
                .motion
                .as_ref()
                .and_then(|selection| catalog.motions.iter().find(|r| &r.selection == selection));
            let animation = &mut session.animation.playback;
            if !animation.playing {
                return;
            }
            if animation.physics_preview.manual {
                animation.time = target.max(animation.time);
                animation.sample_cursor_preview(&session.document);
                return;
            }
            if let Some(motion) = motion {
                if !animation.preview_loop {
                    let end = animation.playback_end(motion);
                    // A range can hand off a canonical sample just beyond the end.
                    animation.time = target.max(animation.time).min(end.max(animation.time));
                    if animation.time >= end {
                        animation.pause();
                    }
                } else if animation.preview_mode == AnimationPreviewMode::Result && motion.looping {
                    // Let the SDK evaluate the authored seam, physics and expressions continuously.
                    animation.time = target.max(animation.time);
                } else {
                    animation.time = if target > motion.duration {
                        target % motion.duration
                    } else {
                        target
                    };
                }
            } else {
                animation.time = target.max(animation.time);
            }
        }
    }
    pub(crate) fn ensure_animation_target(&self, document: DocumentId) -> Result<()> {
        ensure!(
            self.editing_context() == Some(crate::EditingContext::Animation)
                && self.active_id() == Some(document)
                && !self.is_busy()
                && !self.exiting(),
            "Animation context changed"
        );
        Ok(())
    }
    pub fn parent_preview(&self) -> Option<FunctionPreview> {
        let session = self.active_session()?;
        if !session.document.tabs.showing_parent()
            || self.edit_target() != crate::EditTarget::Motion
        {
            return None;
        }
        let (_, parent_values) = self.function_root_inputs().ok()?;
        let projection = self.timeline_projection()?;
        let context = &projection.context;
        if context.instance.is_none() || context.path.is_empty() {
            return None;
        }
        let mut inputs = context.fixed.clone();
        inputs.insert(
            context.axis.id.clone(),
            session
                .animation
                .playback
                .edit_time
                .min(projection.duration as f32),
        );
        Some(FunctionPreview {
            definition: context.definition.clone(),
            instance: context.instance.clone(),
            parent_values,
            path: context.path.clone(),
            inputs,
        })
    }

    pub fn toggle_parent_preview(&mut self, document: DocumentId) -> Result<()> {
        self.ensure_animation_target(document)?;
        ensure!(
            self.paused_motion()
                && self
                    .timeline_projection()
                    .is_some_and(|p| p.context.instance.is_some() && !p.context.path.is_empty()),
            "Choose a nested motion first"
        );
        ensure!(
            self.timeline_edit().is_none() && !self.viewport_interaction_active(),
            "Finish the current gesture"
        );
        let s = self.active_session_mut().unwrap();
        s.animation.playback.clip_preview = None;
        s.document.tabs.toggle_parent();
        s.animation.playback.rebuild();
        Ok(())
    }

    pub fn animation_request(&mut self) -> Option<AnimationRequest> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.animation_request");
        let document = self.active_id()?;
        if self.is_busy() || self.exiting() {
            return None;
        }
        let binding = self
            .visible_viewport_bindings()
            .into_iter()
            .find(|binding| {
                binding.kind == crate::ViewportKind::Animation
                    && self
                        .viewport_metrics(binding.viewport)
                        .is_some_and(|metrics| metrics.visible())
            })?;
        let workspace_revision = self.workspace_revision();
        let workspace = self.workspace();
        let metrics = self.viewport_metrics(binding.viewport)?;
        let viewport_id = binding.viewport;
        let function = self.parent_preview().or_else(|| {
            let view = self
                .definition_view()
                .filter(|_| self.edit_target() == crate::EditTarget::Definition)?;
            Some(FunctionPreview {
                definition: view.definition.clone(),
                instance: view.instance.clone(),
                parent_values: view.parent_values.clone(),
                path: view.path.clone(),
                inputs: view.values.clone(),
            })
        });
        let expression = self.expression_target().map(str::to_owned);
        let session = self.active_session_mut()?;
        session.fit_default_view(viewport_id, metrics).ok()?;
        session.reconcile_animation();
        let source = if let Some(source) = &session.animation.playback.frames.source {
            source.clone()
        } else {
            let source = Arc::new(session.document().animation_source());
            session.animation.playback.frames.source = Some(source.clone());
            source
        };
        let animation = &mut session.animation.playback;
        let range_progress = animation.range_playback.as_ref().map(|run| run.progress);
        if !animation.frames.target_dirty()
            && animation.frames.latest().is_some_and(|previous| {
                previous.time == animation.time
                    && previous.candidate == animation.candidate
                    && previous.range_progress == range_progress
            })
        {
            return None;
        }
        // Monotonic across barriers and recipe changes, including repeated seeks to zero.
        let sequence = animation.frames.next();
        let identity = AnimationIdentity {
            document,
            workspace,
            workspace_revision,
            model_generation: animation.model_generation,
            preview_generation: animation.preview_generation,
            request: sequence,
            acceptance_floor: animation.frames.acceptance_floor(),
            time: animation.time,
            preview_mode: animation.preview_mode,
            candidate: animation.candidate,
            range_progress,
        };
        let object_states = session.document.object_state_index();
        let mut request = AnimationRequest {
            onion: None,
            clip_filter: animation
                .clip_preview
                .as_ref()
                .filter(|p| {
                    !p.bypassed
                        && function.is_none()
                        && !animation.physics_preview.manual
                        && animation.preview_mode == AnimationPreviewMode::Editing
                })
                .map(|p| p.filter.clone()),
            function,
            editing_expression: (animation.expressions_enabled
                && animation.preview_mode == AnimationPreviewMode::Editing)
                .then(|| {
                    expression.or_else(|| {
                        animation
                            .expression_schedule()
                            .iter()
                            .rev()
                            .find(|t| t.time <= animation.time)
                            .map(|t| t.expression_id.clone())
                    })
                })
                .flatten(),
            capture_pose: true,
            capture_meshes: true,
            physics: animation.physics_preview.clone(),
            motion_fades: animation.motion_fades_enabled,
            automatic: animation
                .mode
                .cursor()
                .map(|cursor| cursor.automatic)
                .unwrap_or_default(),
            identity,
            source,
            object_states,
            motion: animation.motion.clone(),
            expressions: if animation.preview_effects().expressions
                || (!animation.physics_preview.manual && animation.expressions_enabled)
            {
                animation.expression_schedule().to_vec()
            } else {
                vec![]
            },
        };
        animation.frames.record(&request);
        let settings = session.document.onion.settings;
        if settings.enabled
            && !animation.physics_preview.manual
            && (!animation.playing || settings.playback)
        {
            let cursor = range_progress.map(|r| r.local);
            request.onion = self.onion_plan(cursor).map(Arc::new);
        }
        Some(request)
    }
}

impl AnimationSession {
    fn playback_end(&self, motion: &MotionResource) -> f32 {
        if self.preview_mode != AnimationPreviewMode::Result || !motion.looping {
            return motion.duration;
        }
        // Full effects can already be several SDK cycles into an authored loop
        // when repeat is switched off. Finish the current pass at its last key.
        let period = f64::from(motion.duration + 1. / motion.fps);
        let origin = self
            .result_position
            .as_ref()
            .filter(|position| position.cycle_origin <= self.time)
            .map_or(1. / 60., |position| f64::from(position.cycle_origin));
        let elapsed = (f64::from(self.time) - origin).max(0.);
        let cycle = ((elapsed / period).ceil() - 1.).max(0.);
        (origin + cycle * period + f64::from(motion.duration)) as f32
    }
}
