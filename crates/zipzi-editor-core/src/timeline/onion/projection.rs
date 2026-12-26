//! Read the active axis and the same effective sources as the preview.
//! Selection, row expansion and search never participate in sampling.
use super::{OnionAxis, OnionSample, OnionSampling, OnionSettings, sampling::Ruler};
use crate::{
    Editor, FunctionChannels, FunctionProjection, FunctionView, ObjectKind as K, ObjectRef,
    TimelineChannelId,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use zipzi_core::function::{
    Application, Domain, FunctionDef, FunctionProgram, PropertyKey, Target,
};

pub struct OnionMarkers {
    pub axis: OnionAxis,
    pub bounds: (f64, f64),
    pub samples: Vec<OnionSample>,
}

#[derive(Clone, Debug)]
pub struct OnionPlan {
    pub axis: OnionAxis,
    pub settings: OnionSettings,
    pub samples: Vec<OnionSample>,
    pub(crate) input: String,
    pub(super) affected: Option<Arc<HashSet<ObjectRef>>>,
    pub(crate) widths: HashMap<String, usize>,
    playback: Option<Arc<Coordinates>>,
}

#[derive(Debug)]
struct Coordinates {
    ruler: Ruler,
    tracks: Vec<Arc<crate::TimelineTrack>>,
    pins: Vec<f32>,
    keys: Vec<f32>,
}

impl Coordinates {
    fn samples(&self, settings: OnionSettings, current: f32) -> Vec<OnionSample> {
        let axis = Ruler {
            current,
            ..self.ruler
        };
        let mut keys = self.keys.clone();
        // Tracks can span an entire film. Only neighbors at the playhead
        // and loop seam can survive the merge. Leave room for both ends
        // of the seam and a key on the playhead itself.
        let counts = settings.range(axis.fps.is_some()).counts;
        let window = usize::from(counts[0].max(counts[1])) + 2;
        for track in &self.tracks {
            let range = track.visible_keys(
                f64::from(axis.bounds.0 as f32),
                f64::from(axis.bounds.1 as f32),
            );
            let add = |keys: &mut Vec<f32>, slice: &[crate::TimelineKey]| {
                keys.extend(slice.iter().map(|k| k.time as f32))
            };
            if range.len() <= window * 4 {
                add(&mut keys, range);
                continue;
            }
            let split = range.partition_point(|k| (k.time as f32) < current);
            add(
                &mut keys,
                &range[split.saturating_sub(window)..(split + window).min(range.len())],
            );
            if axis.looping {
                add(&mut keys, &range[..window]);
                add(&mut keys, &range[range.len() - window..]);
            }
        }
        axis.samples(settings, &self.pins, keys)
    }
}

impl OnionPlan {
    // The SDK resolves local time only after replay. Sampling against the
    // previously presented playhead would lag by at least one frame.
    pub(crate) fn at_playback_time(self: &Arc<Self>, current: f32) -> Arc<Self> {
        let Some(coords) = &self.playback else {
            return self.clone();
        };
        let mut plan = self.as_ref().clone();
        plan.playback = None;
        plan.samples = coords.samples(plan.settings, current);
        plan.samples.retain(|s| s.opacity > 0.);
        Arc::new(plan)
    }

    pub fn includes(&self, kind: K, id: &str) -> bool {
        self.affected
            .as_ref()
            .is_none_or(|objects| objects.contains(&ObjectRef::new(kind, id)))
    }
}

#[derive(Default)]
struct Sources {
    collect_keys: bool,
    keys: Vec<f32>,
    roots: Vec<ObjectRef>,
    whole_model: bool,
}

impl Sources {
    fn channel(&mut self, channel: &TimelineChannelId) {
        self.whole_model |= matches!(
            channel,
            TimelineChannelId::Property(PropertyKey::ModelOpacity) | TimelineChannelId::Model(_)
        );
        self.roots.extend(channel.object());
    }

    // Follow exported calls only. A local key is a ruler coordinate only if
    // the call chain forwards this input unchanged through every level.
    fn application(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        program: &FunctionProgram,
        root: &str,
        path: &[String],
        input: &str,
        app: &Application,
    ) {
        let mut owner = root;
        let mut port = app.output_id.as_str();
        for step in path {
            let Ok((call, next)) = program.output_call(owner, port) else {
                return;
            };
            if call.id != *step {
                return;
            }
            owner = &call.function_id;
            port = next;
        }
        if !program
            .output_inputs(owner, port)
            .is_some_and(|inputs| inputs.contains(&input))
        {
            return;
        }
        match &app.target {
            Target::Property { key, .. } => self.channel(&TimelineChannelId::Property(key.clone())),
            Target::ModelEffect { .. } => self.whole_model = true,
            Target::Part { part_id } => self.roots.push(ObjectRef::new(K::Part, part_id)),
            Target::Glue { glue_id } => self.roots.push(ObjectRef::new(K::Glue, glue_id)),
            Target::Offscreen { offscreen_id, .. } => {
                self.roots.push(ObjectRef::new(K::Offscreen, offscreen_id))
            }
            Target::Delta {
                target_id,
                target_kind,
            } => {
                use zipzi_contract::model::BlendShapeTargetKind as Kind;
                let kind = match target_kind {
                    Kind::Mesh => K::Mesh,
                    Kind::Part => K::Part,
                    Kind::Rotation | Kind::Warp => K::Deformer,
                    Kind::Glue => K::Glue,
                    Kind::Offscreen => K::Offscreen,
                };
                self.roots.push(ObjectRef::new(kind, target_id));
            }
            Target::Bone { bone_id } => self.roots.push(ObjectRef::new(K::Bone, bone_id)),
            Target::MeshDomain { mesh_id } => self.roots.push(ObjectRef::new(K::Mesh, mesh_id)),
            Target::Rotation { transform_id } | Target::Warp { transform_id } => {
                self.roots.push(ObjectRef::new(K::Deformer, transform_id))
            }
            _ => {}
        }
        if self.collect_keys
            && let Ok((call, output)) = program.output_call(owner, port)
        {
            crate::timeline::trace_inputs(model, program, owner, call, output, |source| {
                if source.axis == input
                    && let Some(values) = source.samples()
                {
                    self.keys.extend(values);
                }
            });
        }
    }
}

impl Editor {
    pub fn onion_markers(&self, view: &FunctionProjection) -> Option<OnionMarkers> {
        let (axis, coords, _) = self.onion_sources(view, false)?;
        let samples = coords.samples(self.document()?.onion.settings, view.cursor);
        Some(OnionMarkers {
            axis,
            bounds: coords.ruler.bounds,
            samples,
        })
    }

    fn onion_sources(
        &self,
        view: &FunctionProjection,
        rendering: bool,
    ) -> Option<(OnionAxis, Coordinates, Sources)> {
        let doc = self.document()?;
        let skin = &doc.onion;
        let settings = skin.settings;
        if !settings.enabled {
            return None;
        }
        let input = view.axis.as_ref()?;
        let mut ruler = Ruler {
            current: view.cursor,
            bounds: input.bounds(),
            fps: match input.axis.domain {
                Domain::Seconds { fps, .. } => Some(fps),
                _ => None,
            },
            looping: match input.axis.domain {
                Domain::Seconds { .. } => settings.wrap_frames,
                Domain::Control(d) | Domain::Degrees(d) => d.repeat,
                _ => false,
            },
        };
        let range = settings.range(ruler.fps.is_some());
        let keys = range.sampling == OnionSampling::Keys && range.counts != [0, 0];
        let mut sources = Sources {
            collect_keys: keys,
            ..Default::default()
        };
        let collect = keys || rendering && !settings.all_objects;
        let mut tracks = vec![];
        let axis = match &view.channels {
            FunctionChannels::Expression(_) => return None,
            FunctionChannels::Motion(p) => {
                let animation = self.animation()?;
                let end = if !ruler.looping
                    && animation.preview_mode == crate::AnimationPreviewMode::Result
                {
                    f64::from(doc.model().motion(&p.clip_id)?.playback_period())
                } else {
                    p.duration
                };
                ruler.bounds = (0., end);
                if let Some(range) = view
                    .view
                    .loop_range()
                    .filter(|r| r.enabled && ruler.looping)
                {
                    if (range.start as f32..=range.end as f32).contains(&ruler.current) {
                        ruler.bounds = (range.start, range.end);
                    } else {
                        ruler.looping = false;
                    }
                }
                if collect {
                    let parent = doc.tabs.showing_parent();
                    let filter = animation
                        .clip_filter()
                        .filter(|_| !parent && self.can_preview_tracks());
                    for t in p
                        .tracks
                        .values()
                        .filter(|t| filter.is_none_or(|f| f.includes_track(&t.id)))
                    {
                        if keys {
                            tracks.push(t.clone());
                        }
                        if !parent {
                            sources.channel(&t.channel);
                        }
                    }
                    let instance = if parent {
                        input.instance.as_deref()?
                    } else {
                        &p.clip_id
                    };
                    self.onion_applications(&mut sources, input, instance, parent, filter);
                }
                OnionAxis::Motion(p.clip_id.clone())
            }
            FunctionChannels::Character(p) => {
                if collect {
                    let excluded = doc.session.preview.character_exclusions();
                    if excluded.applications.is_empty() && excluded.shape_targets.is_empty() {
                        sources
                            .roots
                            .push(ObjectRef::new(K::Parameter, &input.axis.id));
                    }
                    let model = doc.skeletal_document();
                    for row in p
                        .properties
                        .iter()
                        .filter(|r| !excluded.applications.contains(&r.application))
                    {
                        sources.channel(&row.property.channel);
                        if keys
                            && let Some(FunctionDef::Curve(curve)) =
                                model.function_definition(&row.source)
                        {
                            sources.keys.push(curve.initial.time);
                            sources
                                .keys
                                .extend(curve.segments.iter().map(|s| s.end.time));
                        }
                    }
                    for row in p
                        .rows
                        .iter()
                        .filter(|r| !excluded.applications.contains(&r.binding))
                    {
                        sources.roots.push(row.target.clone());
                        if keys {
                            sources.keys.extend(&row.axes[row.horizontal].keys);
                        }
                    }
                    self.onion_applications(
                        &mut sources,
                        input,
                        zipzi_core::function::CHARACTER_INSTANCE,
                        false,
                        None,
                    );
                }
                OnionAxis::Parameter(input.axis.id.clone())
            }
            FunctionChannels::Definition(_) => {
                if collect {
                    if let Some(instance) = &input.instance {
                        self.onion_applications(&mut sources, input, instance, true, None);
                    } else {
                        let model = doc.skeletal_document();
                        let program = model.function_program()?;
                        let template = model.function_catalog().get(&input.definition)?;
                        for app in &template.applications {
                            sources.application(
                                &model,
                                program,
                                &input.definition,
                                &[],
                                &input.axis.id,
                                app,
                            );
                        }
                    }
                }
                OnionAxis::Input {
                    definition: input.definition.clone(),
                    input: input.axis.id.clone(),
                }
            }
        };
        let mut pins = skin.pins(&axis).to_vec();
        if let Some(drag) = &self.timeline_panels.onion
            && drag.axis == axis
            && self.onion_drag_valid(drag.token)
            && let Some(pin) = pins.iter_mut().find(|p| **p == drag.from)
        {
            *pin = drag.to;
        }
        let keys = std::mem::take(&mut sources.keys);
        Some((
            axis,
            Coordinates {
                ruler,
                pins,
                keys,
                tracks,
            },
            sources,
        ))
    }

    fn onion_applications(
        &self,
        sources: &mut Sources,
        input: &FunctionView,
        instance: &str,
        in_parent: bool,
        filter: Option<&zipzi_animation::ClipFilter>,
    ) {
        let Some(doc) = self.document() else { return };
        let model = doc.skeletal_document();
        let Some(program) = model.function_program() else {
            return;
        };
        let Some(root) = program.instances().get(instance) else {
            return;
        };
        let path = if in_parent {
            input.path.as_slice()
        } else {
            &[]
        };
        for app in model.function_applications(instance) {
            if filter.is_some_and(|f| !f.includes_application(&app.id))
                || instance == zipzi_core::function::CHARACTER_INSTANCE
                    && !in_parent
                    && doc
                        .session
                        .preview
                        .character_exclusions()
                        .applications
                        .contains(&app.id)
            {
                continue;
            }
            sources.application(
                &model,
                program,
                &root.function_id,
                path,
                &input.axis.id,
                app,
            );
        }
    }

    pub(crate) fn onion_plan(&self, cursor: Option<f32>) -> Option<OnionPlan> {
        let doc = self.document()?;
        let settings = doc.onion.settings;
        if !settings.draws() {
            return None;
        }
        let mut view = self.function_projection()?;
        if let Some(cursor) = cursor {
            view.cursor = cursor
        }
        let (axis, coords, sources) = self.onion_sources(&view, true)?;
        let range = settings.range(coords.ruler.fps.is_some());
        if coords.pins.is_empty()
            && (range.counts == [0, 0]
                || range.sampling == OnionSampling::Keys
                    && coords.keys.is_empty()
                    && coords.tracks.is_empty())
        {
            return None;
        }
        let (samples, playback) = if matches!(axis, OnionAxis::Motion(_))
            && cursor.is_none()
            && self.animation().is_some_and(|a| a.playing)
        {
            (vec![], Some(Arc::new(coords)))
        } else {
            let mut samples = coords.samples(settings, view.cursor);
            samples.retain(|s| s.opacity > 0.);
            if samples.is_empty() {
                return None;
            }
            (samples, None)
        };
        let affected = if settings.all_objects || sources.whole_model {
            None
        } else {
            let objects = doc.downstream_objects(sources.roots);
            if objects.is_empty() {
                return None;
            }
            Some(Arc::new(objects))
        };
        let mut widths = HashMap::new();
        if settings.deformers {
            let model = doc.skeletal_document();
            for id in model.transform_order() {
                if let Some(warp) = model.transform(id).and_then(|t| t.warp()) {
                    widths.insert(id.clone(), warp.columns as usize + 1);
                }
            }
        }
        Some(OnionPlan {
            axis,
            samples,
            settings,
            playback,
            input: view.axis?.axis.id,
            affected,
            widths,
        })
    }
}
