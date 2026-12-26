//! Evaluate references with an independent clock. Only the requested frame
//! owns presentation identity, inspector values and picking geometry.
use super::*;
use crate::{
    OnionAxis, OnionLayer, OnionPlan, OnionPreview,
    timeline::{ONION_CACHE_LIMIT, bone_line},
};

#[derive(Default)]
pub(super) struct ReferenceCache {
    frames: Vec<(AnimationRequest, OnionLayer)>,
}

impl AnimationEvaluator {
    pub(super) fn evaluate_onion(
        &mut self,
        request: &AnimationRequest,
        plan: &Arc<OnionPlan>,
        mut progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<AnimationEvaluated<ViewportScene>> {
        let mut current = self.evaluate(request, &mut progress)?;
        let position = current
            .snapshot
            .motion_positions
            .iter()
            .find(|m| matches!(&plan.axis, OnionAxis::Motion(id) if *id == m.motion_id));
        let plan = plan.at_playback_time(position.map_or(current.snapshot.time, |p| p.local_time));
        let mut evaluator = Self::default();
        let mut reference = request.clone();
        reference.onion = None;
        reference.capture_pose = plan.settings.bones;
        reference.capture_meshes = false;
        reference.identity.range_progress = None;
        let mut layers = Vec::new();
        let mut cache = ReferenceCache::default();
        for &sample in &plan.samples {
            if !progress(0, 1) {
                anyhow::bail!(zipzi_animation::AnimationError::SeekCancelled);
            }
            if let Some(function) = &mut reference.function {
                // A nested motion overrides the local time input. The caller
                // and the other arguments remain frozen at the live pose.
                function.inputs.insert(plan.input.clone(), sample.position);
            } else if let OnionAxis::Motion(id) = &plan.axis {
                reference.identity.time = if request.identity.preview_mode
                    == AnimationPreviewMode::Result
                {
                    let Some(clip) = current.model.motion(id) else {
                        continue;
                    };
                    let cycle = position.map_or(0, |m| m.loop_index);
                    let Ok(time) =
                        zipzi_animation::canonical_motion_seek_time(clip, cycle, sample.position)
                    else {
                        continue;
                    };
                    time
                } else {
                    sample.position
                };
            } else {
                continue;
            }
            let layer = if let Some((_, cached)) = self
                .onion_cache
                .frames
                .iter()
                .find(|(k, _)| k.same_pose(&reference))
            {
                OnionLayer {
                    sample,
                    ..cached.clone()
                }
            } else {
                let pose = match evaluator.evaluate(&reference, &mut progress) {
                    Ok(pose) => pose,
                    Err(e)
                        if matches!(
                            e.downcast_ref::<zipzi_animation::AnimationError>(),
                            Some(zipzi_animation::AnimationError::SeekCancelled)
                        ) =>
                    {
                        return Err(e);
                    }
                    // A failed auxiliary seek must never suppress a valid live frame.
                    Err(_) => continue,
                };
                let mut bones = Vec::new();
                if let (Some(geometry), Some(rig)) = (&pose.geometry, pose.model.rig()) {
                    for bone in &rig.bones {
                        if let Some(world) = geometry.bone_world(&bone.id) {
                            bones.push(bone_line(&bone.id, &world, bone.length));
                        }
                    }
                }
                OnionLayer {
                    sample,
                    frame: pose.scene.viewport_frame,
                    model_opacity: pose.scene.model_opacity,
                    bones: bones.into(),
                }
            };
            if cache.frames.len() < ONION_CACHE_LIMIT {
                cache.frames.push((reference.clone(), layer.clone()));
            }
            layers.push(layer);
        }
        self.onion_cache = cache;
        if !layers.is_empty() {
            current.scene.onion = Some(OnionPreview::animation(
                plan,
                request.object_states.clone(),
                layers,
            ));
        }
        Ok(AnimationEvaluated {
            identity: current.identity,
            scene: ViewportScene::Full(current.scene),
            model: current.model,
            snapshot: current.snapshot,
            geometry: current.geometry,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Editor, MotionSelection, OnionCache, ViewportId, ViewportMetrics};
    use zipzi_contract::kernel_tasks::{ClipSelectionItem, ClipSelectionMode};

    const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
    const BONE: &str = "54000000-0000-4000-8000-000000000022";

    fn blink() -> Result<Document> {
        Document::open(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/function/calls/blink-v53.zipzi"),
        )
    }

    fn setup(doc: Document) -> Result<Editor> {
        let mut editor = Editor::from_document(doc);
        let viewport = ViewportId::new();
        editor.register_primary_viewport(viewport, editor.workspace())?;
        editor.set_viewport_metrics(
            viewport,
            ViewportMetrics {
                width: 480.,
                height: 480.,
                scale_factor: 1.,
            },
        );
        editor.edit_onion(|s| s.settings.enabled = true);
        Ok(editor)
    }

    fn layers(request: &AnimationRequest) -> Result<Vec<OnionLayer>> {
        let current = AnimationEvaluator::default().evaluate_viewport(request, |_, _| true)?;
        let ViewportScene::Full(scene) = current.scene else {
            panic!("expected full frame")
        };
        Ok(OnionCache::default().layers(scene.onion.as_ref().unwrap()))
    }

    #[test]
    fn nested_motion_uses_mapping_keys_and_honors_solo_mute_and_playback() -> Result<()> {
        let mut editor = setup(blink()?)?;
        editor.edit_onion(|s| {
            s.settings.time.sampling = crate::OnionSampling::Keys;
            s.settings.time.counts = [1, 1];
        });
        let doc = editor.active_id().unwrap();
        editor.select_motion(
            doc,
            MotionSelection {
                clip_id: HAPPY.into(),
                entry: None,
            },
        )?;
        editor.set_animation_preview_mode(doc, AnimationPreviewMode::Editing)?;
        editor.seek_timeline(doc, 1.)?;
        let items = [ClipSelectionItem::Call {
            instance: HAPPY.into(),
            path: vec!["blink".into()],
        }];
        let markers = |e: &Editor| {
            let view = e.function_projection().unwrap();
            let mut positions = e
                .onion_markers(&view)
                .unwrap()
                .samples
                .iter()
                .map(|s| s.position)
                .collect::<Vec<_>>();
            positions.sort_by(f32::total_cmp);
            positions
        };
        let expected = [2. / 3., 4. / 3.];
        assert_eq!(markers(&editor), expected);
        editor.toggle_clip_items(doc, ClipSelectionMode::Exclude, &items)?;
        assert!(markers(&editor).is_empty());
        assert!(editor.animation_request().unwrap().onion.is_none());
        editor.toggle_clip_items(doc, ClipSelectionMode::Only, &items)?;
        assert_eq!(markers(&editor), expected);
        let request = editor.animation_request().unwrap();
        let refs = layers(&request)?;
        assert_eq!(refs.len(), 2);
        for layer in refs {
            let mut sample = request.clone();
            sample.onion = None;
            sample.identity.time = layer.sample.position;
            let expected = AnimationEvaluator::default().evaluate(&sample, |_, _| true)?;
            assert_eq!(layer.frame, expected.scene.viewport_frame);
        }
        editor.toggle_animation()?;
        assert!(editor.animation_request().unwrap().onion.is_none());
        editor.edit_onion(|s| s.settings.playback = true);
        let mut playing = editor.animation_request().unwrap();
        playing.identity.time = 1.5;
        let refs = layers(&playing)?;
        assert!(refs.iter().any(|l| l.sample.position == 1.6));
        editor.pause_animation();
        assert!(editor.animation_request().unwrap().onion.is_some());
        Ok(())
    }

    #[test]
    fn definition_samples_only_the_active_input_and_keeps_the_live_pose() -> Result<()> {
        use zipzi_core::function::{ControlDomain, FunctionEdit, Unit};
        let mut document = blink()?;
        let key = |x| FunctionEdit::BoneKey {
            channel: zipzi_core::skeleton::BoneChannel::Rotation,
            owner: "turn".into(),
            bone: BONE.into(),
            coordinate: x,
            value: x,
        };
        let plan = document.plan_functions(vec![
            FunctionEdit::Create {
                id: "turn".into(),
                name: "Turn".into(),
                domain: ControlDomain {
                    minimum: -30.,
                    maximum: 30.,
                    default_value: 0.,
                    decimal_places: 1,
                    repeat: false,
                },
                unit: Unit::Control,
            },
            key(-30.),
            key(30.),
        ])?;
        document.execute_function(&plan)?;
        let mut editor = setup(document)?;
        editor.open_function_definition(editor.active_id().unwrap(), "turn")?;
        editor.edit_onion(|s| s.settings.bones = true);
        let request = editor.animation_request().unwrap();
        let plan = request.onion.as_ref().unwrap();
        assert_eq!(
            plan.axis,
            OnionAxis::Input {
                definition: "turn".into(),
                input: "x".into()
            }
        );
        assert!(plan.includes(crate::ObjectKind::Bone, BONE));
        let refs = layers(&request)?;
        assert_eq!(refs.len(), 2);
        assert_ne!(refs[0].bones, refs[1].bones);
        assert_eq!(editor.definition_view().unwrap().values["x"], 0.);
        assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
        Ok(())
    }
}
