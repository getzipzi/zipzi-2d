//! Bounded source-preserving reads of stable object identities.
mod functions;
mod motion;
use crate::types::error;
use motion::QueryRecord;
use serde::Serialize;
use serde_json::{json, Value};
use zipzi_contract::kernel::AssetRecord;
use zipzi_contract::skeleton::{RigConstraint, SkinRecord, Slot, SlotMember};
use zipzi_contract::{
    authoring::ObjectKind,
    document::*,
    kernel_commands::ObjectAddress,
    kernel_wire::{DocumentSummary, Query},
    model::*,
    physics_document::*,
};
use zipzi_core::{document::ExpressionAsset, state::DocumentState};
use zipzi_sdk::{SourcedSnapshot, Status};
trait Record {
    fn id(&self) -> &str;
    fn value(&self, remaining: &mut usize) -> Result<Value, Status>;
}
pub(crate) fn bounded_json_size(value: &impl Serialize, limit: usize) -> std::io::Result<usize> {
    struct Count(usize, usize);
    impl std::io::Write for Count {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0 = self
                .0
                .checked_add(b.len())
                .filter(|n| *n <= self.1)
                .ok_or_else(|| std::io::Error::other("query output limit"))?;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0, limit);
    serde_json::to_writer(&mut count, value).map_err(std::io::Error::other)?;
    Ok(count.0)
}

pub(crate) fn bounded(value: &impl Serialize, remaining: &mut usize) -> Result<Value, Status> {
    *remaining -= bounded_json_size(value, *remaining)
        .map_err(|_| error("RESOURCE_LIMIT", "Response exceeds its result bound"))?;
    serde_json::to_value(value).map_err(|e| Status::error("QUERY_ENCODING", e.to_string()))
}
macro_rules! record {
    ($($t:ty),*) => { $(impl Record for $t {
        fn id(&self) -> &str { &self.id }
        fn value(&self, remaining: &mut usize) -> Result<Value, Status> { bounded(self, remaining) }
    })* };
}
record!(
    AssetRecord,
    Parameter,
    Part,
    Transform,
    Mesh,
    MeshBinding,
    SceneBinding,
    BlendShapeKeyTable,
    BlendShapeConstraint,
    BlendShapeBinding,
    Glue,
    Offscreen,
    BindingAxis,
    BindingSample,
    ConstraintSample,
    GlueVertexPair,
    CdiParameterGroup,
    CdiCombinedSet,
    ModelParameterGroup,
    ModelHitArea,
    ExpressionEntry,
    MotionGroup,
    MotionRegistration,
    MotionKey,
    MotionEvent,
    PackageAttachment,
    PoseAsset,
    PoseGroup,
    PoseEntry,
    PoseLink,
    PhysicsAsset,
    PhysicsSetting,
    PhysicsInput,
    PhysicsOutput,
    PhysicsNode,
    Slot,
    RigConstraint
);
impl Record for zipzi_core::state::TrackUse {
    fn id(&self) -> &str {
        &self.application.id
    }
    fn value(&self, remaining: &mut usize) -> Result<Value, Status> {
        bounded(&self.data().expect("direct motion track"), remaining)
    }
}
impl Record for zipzi_core::state::MotionSource {
    fn id(&self) -> &str {
        &self.id
    }
    fn value(&self, remaining: &mut usize) -> Result<Value, Status> {
        bounded(&self.authoring_clip(), remaining)
    }
}
impl Record for ExpressionAsset {
    fn id(&self) -> &str {
        &self.id
    }
    fn value(&self, remaining: &mut usize) -> Result<Value, Status> {
        bounded(&self.authoring_payload(), remaining)
    }
}
impl<T: Serialize> Record for ReferenceEntry<T> {
    fn id(&self) -> &str {
        &self.id
    }
    fn value(&self, remaining: &mut usize) -> Result<Value, Status> {
        bounded(self, remaining)
    }
}
impl Record for DrawOrderGroup {
    fn id(&self) -> &str {
        &self.owner
    }
    fn value(&self, remaining: &mut usize) -> Result<Value, Status> {
        bounded(self, remaining)
    }
}
impl Record for zipzi_contract::skeleton::BoneRecord {
    fn id(&self) -> &str {
        &self.bone.id
    }
    fn value(&self, remaining: &mut usize) -> Result<Value, Status> {
        bounded(self, remaining)
    }
}
impl Record for SkinRecord {
    fn id(&self) -> &str {
        &self.skin.id
    }
    fn value(&self, remaining: &mut usize) -> Result<Value, Status> {
        bounded(self, remaining)
    }
}

impl Record for SlotMember {
    fn id(&self) -> &str {
        self.target_id()
    }
    fn value(&self, remaining: &mut usize) -> Result<Value, Status> {
        bounded(self, remaining)
    }
}

#[derive(Serialize)]
struct MeshSummary<'a> {
    id: &'a str,
    sequence_frame_count: usize,
    timeline_source: Option<&'a str>,
    name: &'a str,
    part_id: &'a str,
    texture_asset_id: &'a zipzi_contract::scene_reference::SceneReference,
    draw_order: Option<f32>,
    enabled: bool,
    base_bounds: Option<[f32; 4]>,
}

impl<'a> MeshSummary<'a> {
    fn new(mesh: &'a Mesh, timeline_source: Option<&'a str>) -> Self {
        let base_bounds = mesh.base_positions.split_first().map(|(first, rest)| {
            rest.iter()
                .fold([first.x, first.y, first.x, first.y], |bounds, p| {
                    [
                        bounds[0].min(p.x),
                        bounds[1].min(p.y),
                        bounds[2].max(p.x),
                        bounds[3].max(p.y),
                    ]
                })
        });
        Self {
            id: &mesh.id,
            sequence_frame_count: mesh.sequence.as_ref().map_or(0, |s| s.frames.len()),
            timeline_source,
            name: &mesh.name,
            part_id: &mesh.part_id,
            texture_asset_id: &mesh.texture_asset_id,
            draw_order: mesh.draw_order,
            enabled: mesh.enabled,
            base_bounds,
        }
    }
}

impl Record for MeshSummary<'_> {
    fn id(&self) -> &str {
        self.id
    }

    fn value(&self, remaining: &mut usize) -> Result<Value, Status> {
        bounded(self, remaining)
    }
}

fn records(
    s: &DocumentState,
    kind: ObjectKind,
    offset: usize,
) -> Box<dyn Iterator<Item = QueryRecord<'_>> + '_> {
    macro_rules! iter {
        ($e:expr) => {
            Box::new($e.skip(offset).map(|v| QueryRecord::Stored(v)))
        };
    }
    macro_rules! ordered {
        ($order:ident, $get:ident) => {
            Box::new(
                s.$order()
                    .get(offset..)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|id| s.$get(id))
                    .map(|v| QueryRecord::Stored(v)),
            )
        };
    }
    match kind {
        ObjectKind::Asset => ordered!(asset_order, asset),
        ObjectKind::Parameter => ordered!(parameter_order, parameter),
        ObjectKind::Part => ordered!(part_order, part),
        ObjectKind::Transform => ordered!(transform_order, transform),
        ObjectKind::Bone => ordered!(bone_order, bone_record),
        ObjectKind::Slot => ordered!(slot_order, slot),
        ObjectKind::SkeletalConstraint => ordered!(skeletal_constraint_order, skeletal_constraint),
        ObjectKind::Skin => ordered!(skin_order, skin_record),
        ObjectKind::ControlShape => iter!(s
            .slot_order()
            .iter()
            .filter_map(|id| s.slot(id))
            .flat_map(|slot| &slot.members)
            .filter(|m| matches!(m, SlotMember::Control { .. }))),
        ObjectKind::Mesh => ordered!(mesh_order, mesh),
        ObjectKind::MeshBinding => ordered!(binding_order, binding),
        ObjectKind::SceneBinding => ordered!(scene_binding_order, scene_binding),
        ObjectKind::BlendKeyTable => ordered!(blend_key_table_order, blend_key_table),
        ObjectKind::BlendConstraint => ordered!(blend_constraint_order, blend_constraint),
        ObjectKind::BlendBinding => ordered!(blend_binding_order, blend_binding),
        ObjectKind::Glue => ordered!(glue_order, glue),
        ObjectKind::Offscreen => ordered!(offscreen_order, offscreen),
        ObjectKind::Expression => ordered!(expression_order, expression),
        ObjectKind::Motion => ordered!(motion_order, motion_source),
        ObjectKind::BindingAxis => iter!(s
            .binding_order()
            .iter()
            .filter_map(|id| s.binding(id))
            .flat_map(|b| b.axes.iter())
            .chain(
                s.scene_binding_order()
                    .iter()
                    .filter_map(|id| s.scene_binding(id))
                    .flat_map(|b| b.axes.iter())
            )
            .chain(
                s.glue_order()
                    .iter()
                    .filter_map(|id| s.glue(id))
                    .filter_map(|g| g.binding.as_ref())
                    .flat_map(|b| b.axes.iter())
            )),
        ObjectKind::BindingSample => Box::new(
            s.binding_order()
                .iter()
                .filter_map(|id| s.binding(id))
                .flat_map(|b| b.axes.iter())
                .flat_map(|a| a.samples.iter())
                .map(|v| QueryRecord::Stored(v))
                .chain(
                    s.scene_binding_order()
                        .iter()
                        .filter_map(|id| s.scene_binding(id))
                        .flat_map(|b| b.axes.iter())
                        .flat_map(|a| a.samples.iter())
                        .map(|v| QueryRecord::Stored(v)),
                )
                .chain(
                    s.glue_order()
                        .iter()
                        .filter_map(|id| s.glue(id))
                        .filter_map(|g| g.binding.as_ref())
                        .flat_map(|b| b.axes.iter())
                        .flat_map(|a| a.samples.iter())
                        .map(|v| QueryRecord::Stored(v)),
                )
                .chain(
                    s.blend_key_table_order()
                        .iter()
                        .filter_map(|id| s.blend_key_table(id))
                        .flat_map(|t| t.samples.iter())
                        .map(|v| QueryRecord::Stored(v)),
                )
                .chain(
                    s.blend_constraint_order()
                        .iter()
                        .filter_map(|id| s.blend_constraint(id))
                        .flat_map(|t| t.samples.iter())
                        .map(|v| QueryRecord::Stored(v)),
                )
                .skip(offset),
        ),
        ObjectKind::GlueVertexPair => iter!(s
            .glue_order()
            .iter()
            .filter_map(|id| s.glue(id))
            .flat_map(|v| v.pairs.iter())),
        ObjectKind::DrawOrderGroup => iter!(s.draw_order_groups().iter().flat_map(|v| v.iter())),
        ObjectKind::CdiParameterGroup => iter!(s
            .display_info()
            .parameter_groups
            .iter()
            .flat_map(|v| v.iter())),
        ObjectKind::CdiCombinedSet => iter!(s
            .display_info()
            .combined_parameters
            .iter()
            .flat_map(|v| v.iter())),
        ObjectKind::CdiCombinedMember => iter!(s
            .display_info()
            .combined_parameters
            .iter()
            .flat_map(|v| v.iter())
            .flat_map(|v| v.members.iter())),
        ObjectKind::ModelParameterGroup => {
            iter!(s.model3_settings().groups.iter().flat_map(|v| v.iter()))
        }
        ObjectKind::ModelParameterMember => iter!(s
            .model3_settings()
            .groups
            .iter()
            .flat_map(|v| v.iter())
            .flat_map(|v| v.parameters.iter())),
        ObjectKind::ModelHitArea => {
            iter!(s.model3_settings().hit_areas.iter().flat_map(|v| v.iter()))
        }
        ObjectKind::ExpressionEntry => iter!(s
            .expression_order()
            .iter()
            .filter_map(|id| s.expression(id))
            .flat_map(|v| v.entries.iter())),
        ObjectKind::MotionGroup => iter!(s.motion_groups().iter()),
        ObjectKind::MotionRegistration => iter!(s
            .motion_groups()
            .iter()
            .flat_map(|v| v.entries.iter())
            .chain(s.motion_roots().iter())),
        ObjectKind::MotionTrack => iter!(s
            .motion_order()
            .iter()
            .filter_map(|id| s.motion_source(id))
            .flat_map(|source| source.tracks.iter())),
        ObjectKind::MotionKey => Box::new(
            motion::clips(s)
                .flat_map(|clip| clip.all_tracks())
                .flat_map(|t| motion::keys(t, None, None))
                .skip(offset),
        ),
        ObjectKind::MotionEvent => iter!(s
            .motion_order()
            .iter()
            .filter_map(|id| s.motion(id))
            .flat_map(|v| v.events.iter())),
        ObjectKind::Attachment => iter!(s.package_attachments().iter()),
        ObjectKind::Pose => iter!(s.pose().iter().map(|v| v.as_ref())),
        ObjectKind::PoseGroup => iter!(s.pose().iter().flat_map(|v| v.groups.iter())),
        ObjectKind::PoseEntry => iter!(s
            .pose()
            .iter()
            .flat_map(|v| v.groups.iter())
            .flat_map(|v| v.entries.iter())),
        ObjectKind::PoseLink => iter!(s
            .pose()
            .iter()
            .flat_map(|v| v.groups.iter())
            .flat_map(|v| v.entries.iter())
            .flat_map(|v| v.links.iter())
            .flat_map(|v| v.iter())),
        ObjectKind::Physics => iter!(s.physics().iter().map(|v| v.as_ref())),
        ObjectKind::PhysicsGroup => iter!(s
            .physics()
            .iter()
            .flat_map(|v| v.data.settings.iter())
            .map(|v| v.as_ref())),
        ObjectKind::PhysicsInput => iter!(s
            .physics()
            .iter()
            .flat_map(|v| v.data.settings.iter())
            .flat_map(|v| v.inputs.iter())),
        ObjectKind::PhysicsOutput => iter!(s
            .physics()
            .iter()
            .flat_map(|v| v.data.settings.iter())
            .flat_map(|v| v.outputs.iter())),
        ObjectKind::PhysicsNode => iter!(s
            .physics()
            .iter()
            .flat_map(|v| v.data.settings.iter())
            .flat_map(|v| v.vertices.iter())),
    }
}
fn object_record<'a>(s: &'a DocumentState, address: &ObjectAddress) -> Option<QueryRecord<'a>> {
    let id = &address.id;
    let record: Option<&dyn Record> = match address.kind {
        ObjectKind::Asset => s.asset(id).map(|r| r as &dyn Record),
        ObjectKind::Parameter => s.parameter(id).map(|r| r as &dyn Record),
        ObjectKind::Part => s.part(id).map(|r| r as &dyn Record),
        ObjectKind::Transform => s.transform(id).map(|r| r as &dyn Record),
        ObjectKind::Bone => s.bone_record(id).map(|r| r as &dyn Record),
        ObjectKind::Slot => s.slot(id).map(|r| r as &dyn Record),
        ObjectKind::SkeletalConstraint => s.skeletal_constraint(id).map(|r| r as &dyn Record),
        ObjectKind::Skin => s.skin_record(id).map(|r| r as &dyn Record),
        ObjectKind::Mesh => s.mesh(id).map(|r| r as &dyn Record),
        ObjectKind::MeshBinding => s.binding(id).map(|r| r as &dyn Record),
        ObjectKind::SceneBinding => s.scene_binding(id).map(|r| r as &dyn Record),
        ObjectKind::BlendKeyTable => s.blend_key_table(id).map(|r| r as &dyn Record),
        ObjectKind::BlendConstraint => s.blend_constraint(id).map(|r| r as &dyn Record),
        ObjectKind::BlendBinding => s.blend_binding(id).map(|r| r as &dyn Record),
        ObjectKind::Glue => s.glue(id).map(|r| r as &dyn Record),
        ObjectKind::Offscreen => s.offscreen(id).map(|r| r as &dyn Record),
        ObjectKind::Expression => s.expression(id).map(|r| r as &dyn Record),
        ObjectKind::MotionKey => {
            let (track, index) = s.motion_key_position(id)?;
            return Some(QueryRecord::Key(track, index, track.keys().nth(index)?));
        }
        ObjectKind::MotionTrack => s
            .motion_track(id)
            .and_then(|(clip, _)| s.motion_source(&clip.id)?.tracks.get(id))
            .map(|t| t as &dyn Record),
        ObjectKind::Motion => s.motion_source(id).map(|r| r as &dyn Record),
        ObjectKind::ControlShape => s
            .slot_member(id)
            .map(|(_, member)| member)
            .filter(|m| matches!(m, SlotMember::Control { .. }))
            .map(|r| r as &dyn Record),
        ObjectKind::DrawOrderGroup => s.drawing_group(id).map(|r| r as &dyn Record),
        kind => return records(s, kind, 0).find(|record| record.id() == id),
    };
    record.map(QueryRecord::Stored)
}

fn record_page(
    // The caller has positioned this iterator at offset in the selected order.
    records: impl Iterator<Item = impl Record>,
    kind: ObjectKind,
    offset: usize,
    limit: usize,
    remaining: &mut usize,
) -> Result<Value, Status> {
    if !(1..=256).contains(&limit) {
        return Err(error("RESOURCE_LIMIT", "Page size must be 1–256"));
    }
    let mut iter = records;
    let mut values = Vec::new();
    for record in iter.by_ref().take(limit) {
        values.push(
            json!({"address":{"kind":kind,"id":record.id()},"value":record.value(remaining)?}),
        );
    }
    let next = iter.next().map(|_| offset + values.len());
    Ok(json!({"records":values,"next_offset":next}))
}

pub(crate) fn read(
    snapshot: &SourcedSnapshot,
    baseline: &DocumentState,
    query: Query,
    max_bytes: usize,
    texture_budget: u64,
) -> Result<Value, Status> {
    let s = snapshot.snapshot.document();
    let mut remaining = max_bytes;
    let value = match query {
        Query::MeshSummaries { offset, limit } => {
            let links = s
                .rig()
                .into_iter()
                .flat_map(|rig| rig.members())
                .filter_map(|m| Some((m.target_id(), m.timeline_source()?)))
                .collect::<std::collections::HashMap<_, _>>();
            record_page(
                s.mesh_order()
                    .get(offset..)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|id| s.mesh(id))
                    .map(|mesh| MeshSummary::new(mesh, links.get(mesh.id.as_str()).copied())),
                ObjectKind::Mesh,
                offset,
                limit,
                &mut remaining,
            )?
        }
        Query::CollectionCapabilities { target } => {
            bounded(&s.collection_capabilities(&target)?, &mut remaining)?
        }
        Query::Summary => bounded(
            &DocumentSummary {
                id: s.id(),
                setup: s.setup(),
                meshes: s.mesh_order().len(),
                parameters: s.parameter_order().len(),
                assets: s.asset_order().len(),
            },
            &mut remaining,
        )?,
        Query::FunctionCatalog { offset, limit } => {
            functions::catalog(s, offset, limit, &mut remaining)?
        }
        Query::FunctionDefinition { definition } => {
            functions::definition(s, &definition, &mut remaining)?
        }
        Query::FunctionInstances {
            definition,
            offset,
            limit,
        } => functions::instances(s, &definition, offset, limit, &mut remaining)?,
        Query::FunctionInstance { instance } => functions::instance(s, &instance, &mut remaining)?,
        Query::FunctionLocations {
            definition,
            offset,
            limit,
        } => functions::locations(s, &definition, offset, limit, &mut remaining)?,
        Query::FunctionCall {
            address,
            offset,
            limit,
        } => functions::call(s, &address, offset, limit, &mut remaining)?,
        Query::FunctionConnections {
            address,
            offset,
            limit,
        } => bounded(
            &s.function_connections(&address, offset, limit)?,
            &mut remaining,
        )?,
        Query::FunctionSourcePlan { address, source } => {
            bounded(&s.plan_function_source(&address, source)?, &mut remaining)?
        }
        Query::FunctionSamples {
            definition,
            inputs,
            outputs,
        } => {
            let program = s.function_snapshot()?;
            let args = inputs.into_iter().collect();
            let samples = if outputs.is_empty() {
                program.sample(&definition, &args)?
            } else {
                program.sample_outputs(
                    &definition,
                    &args,
                    &outputs.iter().map(String::as_str).collect::<Vec<_>>(),
                )?
            };
            bounded(&samples, &mut remaining)?
        }
        Query::FunctionTableReaders { binding, output } => bounded(
            &s.mesh_table_readers(&binding, output.as_deref())?,
            &mut remaining,
        )?,
        Query::FunctionProperties {
            parameter,
            motion,
            offset,
            limit,
        } => {
            use zipzi_core::state::PropertyHost;
            let host = match (parameter.as_deref(), motion.as_deref()) {
                (Some(p), None) => PropertyHost::Parameter(p),
                (None, Some(m)) => PropertyHost::Motion(m),
                _ => {
                    return Err(error(
                        "INVALID_PROPERTY_ADDRESS",
                        "Expected one parameter or motion",
                    ))
                }
            };
            functions::page(
                s.properties(host)?.into_iter(),
                offset,
                limit,
                &mut remaining,
            )?
        }
        Query::FunctionSources { object, channel } => {
            bounded(&s.function_sources_for(&object, channel)?, &mut remaining)?
        }
        Query::FunctionControls { inputs, outputs } => {
            let program = s.function_snapshot()?;
            let mut parameters = inputs.into_iter().collect();
            let frame = program.apply_controls(&mut parameters)?;
            let mut entry = parameters.clone();
            for contribution in frame.contributions.iter().rev() {
                entry.insert(contribution.parameter.clone(), contribution.before);
            }
            let samples = program.control_outputs(&parameters, &outputs, &frame)?;
            json!({
                "parameters": bounded(&parameters, &mut remaining)?,
                "entry": bounded(&entry, &mut remaining)?,
                "contributions": bounded(&frame.contributions, &mut remaining)?,
                "outputs": bounded(&samples, &mut remaining)?,
            })
        }
        Query::MotionSummaries {
            clip,
            offset,
            limit,
        } => {
            let clips: Box<dyn Iterator<Item = &MotionClipView>> = match clip {
                Some(id) => Box::new(std::iter::once(motion::clip(s, &id)?)),
                None => Box::new(motion::clips(s)),
            };
            record_page(
                clips.skip(offset).map(QueryRecord::Summary),
                ObjectKind::Motion,
                offset,
                limit,
                &mut remaining,
            )?
        }
        Query::MotionTracks {
            clip,
            kind,
            offset,
            limit,
        } => record_page(
            motion::tracks(motion::clip(s, &clip)?, kind).skip(offset),
            ObjectKind::MotionTrack,
            offset,
            limit,
            &mut remaining,
        )?,
        Query::MotionTrackData {
            clip,
            tracks,
            offset,
            limit,
        } => {
            let source = s
                .motion_source(&clip)
                .ok_or_else(|| error("MISSING_MOTION", &clip))?;
            motion::track_data(&source.tracks, &tracks, offset, limit, &mut remaining)?
        }
        Query::MotionKeys {
            clip,
            track,
            start,
            end,
            offset,
            limit,
        } => {
            if start.into_iter().chain(end).any(|t| !t.is_finite())
                || start.zip(end).is_some_and(|(a, b)| a > b)
            {
                return Err(error(
                    "INVALID_MOTION_TIME",
                    "Expected an ordered finite clip-local range",
                ));
            }
            motion::clip(s, &clip)?;
            let track = s
                .motion_track(&track)
                .filter(|(owner, _)| owner.id == clip)
                .map(|(_, t)| t)
                .ok_or_else(|| error("MISSING_MOTION_TRACK", &track))?;
            record_page(
                motion::keys(track, start, end).skip(offset),
                ObjectKind::MotionKey,
                offset,
                limit,
                &mut remaining,
            )?
        }
        Query::ObservationTextures { policy } => {
            let sources = zipzi_observe::planning::texture_sources(s)
                .and_then(|sources| {
                    zipzi_observe::planning::plan_textures(sources, policy, texture_budget)
                })
                .map_err(|e| error(&e.code, &e.message))?;
            bounded(&sources, &mut remaining)?
        }
        Query::HierarchySiblings { projection, id } => {
            let layout = s.hierarchy_layout(projection);
            let siblings = layout
                .siblings(&id)
                .ok_or_else(|| error("MISSING_HIERARCHY_ROW", &id))?;
            bounded(&siblings, &mut remaining)?
        }
        Query::ParameterRuntimeId { runtime_id, except } => {
            s.check_parameter_runtime_id(except.as_deref(), &runtime_id)?;
            bounded(&(), &mut remaining)?
        }
        Query::BlendEditTarget {
            target,
            binding,
            parameter,
            parameter_values,
        } => {
            let values = zipzi_core::evaluation::authoring_parameter_values(s, &parameter_values)?;
            let resolved = zipzi_core::evaluation::resolve_blend_edit_target(
                s,
                &target,
                &values,
                binding.as_deref(),
                parameter.as_deref(),
            )?;
            bounded(
                &resolved.map(|(b, slot, weight)| {
                    zipzi_contract::authoring::reports::BlendEditTarget {
                        binding: b.id.clone(),
                        sample: s.blend_key_table(&b.key_table_id).unwrap().samples[slot]
                            .id
                            .clone(),
                        weight,
                    }
                }),
                &mut remaining,
            )?
        }
        Query::MotionRangeEvents {
            clip,
            start,
            end,
            from,
            to,
            include_start,
        } => {
            let clip = s
                .motion(&clip)
                .ok_or_else(|| error("MISSING_MOTION", &clip))?;
            let events = zipzi_animation::RangeEventIndex::new(&clip.events, start, end)?;
            bounded(&events.between(from, to, include_start)?, &mut remaining)?
        }
        Query::WarpGridMetrics { warp, bezier } => bounded(
            &zipzi_sdk::warp_grid_metrics(baseline, s, &warp, bezier)?,
            &mut remaining,
        )?,
        Query::MotionIntervals { clip, keys, action } => bounded(
            &zipzi_sdk::motion_intervals(s, &clip, &keys, action)?,
            &mut remaining,
        )?,
        Query::ParameterInfluences {
            parameter,
            offset,
            limit,
        } => {
            if !(1..=256).contains(&limit) {
                return Err(error("RESOURCE_LIMIT", "Page size must be 1–256"));
            }
            if s.parameter(&parameter).is_none() {
                return Err(error("MISSING_PARAMETER", &parameter));
            }
            bounded(
                &zipzi_sdk::dependencies::ParameterInfluenceIndex::new(s)
                    .paths(&parameter, offset, limit),
                &mut remaining,
            )?
        }
        Query::BoneReparentDependencies { bone } => bounded(
            &zipzi_sdk::dependencies::bone_reparent_dependencies(s, &bone)?,
            &mut remaining,
        )?,
        Query::AnimationDeletionImpact { source } => bounded(
            &zipzi_sdk::dependencies::animation_deletion_impact(baseline, s, &source)?,
            &mut remaining,
        )?,
        Query::AnimationDiagnostics { offset, limit } => {
            if !(1..=256).contains(&limit) {
                return Err(error("RESOURCE_LIMIT", "Page size must be 1–256"));
            }
            let rows = zipzi_animation::diagnostics::animation_issues(s)?;
            let start = offset.min(rows.len());
            let end = start.saturating_add(limit).min(rows.len());
            bounded(
                &json!({"issues":&rows[start..end],"next_offset":(end<rows.len()).then_some(end)}),
                &mut remaining,
            )?
        }
        Query::ParameterExportDiagnostics => bounded(
            &zipzi_sdk::parameter_export_diagnostics(baseline, s),
            &mut remaining,
        )?,
        Query::MeshDeformSample {
            clip,
            mesh,
            vertex_id,
            influence_id,
            time,
        } => {
            let clip = s
                .motion(&clip)
                .ok_or_else(|| error("MISSING_MOTION", &clip))?;
            bounded(
                &zipzi_animation::sample_mesh_deform(
                    s,
                    clip,
                    &mesh,
                    vertex_id,
                    influence_id,
                    time,
                )?,
                &mut remaining,
            )?
        }
        Query::MeshPlacement { mesh } => {
            let value = s.mesh(&mesh).ok_or_else(|| error("MISSING_MESH", &mesh))?;
            let slot = s.slot_for_mesh(&mesh).map(|s| &s.id);
            bounded(
                &json!({
                    "part": (!value.part_id.is_empty()).then_some(&value.part_id),
                    "parent": &value.parent_id, "slot": slot
                }),
                &mut remaining,
            )?
        }
        Query::MeshRemeshSource { mesh } => {
            let mesh = s.mesh(&mesh).ok_or_else(|| error("MISSING_MESH", &mesh))?;
            let next = mesh
                .vertex_ids
                .iter()
                .max()
                .map_or(Some(0), |id| id.checked_add(1));
            bounded(
                &json!({"asset_id": mesh.texture_asset_id.resolved_id(), "next_vertex_id": next}),
                &mut remaining,
            )?
        }
        Query::Metadata => {
            #[derive(Serialize)]
            struct Metadata<'a> {
                editor_state: &'a EditorState,
                display_info: &'a DisplayInfo,
                model3_settings: &'a Model3Settings,
                hierarchy_order: &'a HierarchyOrder,
                missing_attachments: &'a [String],
            }
            bounded(
                &Metadata {
                    editor_state: s.editor_state(),
                    display_info: s.display_info(),
                    model3_settings: s.model3_settings(),
                    hierarchy_order: s.hierarchy_order(),
                    missing_attachments: s.missing_attachments(),
                },
                &mut remaining,
            )?
        }
        Query::Objects { addresses } => {
            if addresses.len() > 256 {
                return Err(error("RESOURCE_LIMIT", "Select at most 256 records"));
            }
            let mut values = Vec::with_capacity(addresses.len());
            for address in addresses {
                let record = object_record(s, &address).ok_or_else(|| {
                    error(
                        "MISSING_OBJECT",
                        "Object ID does not exist in the requested kind",
                    )
                })?;
                values.push(json!({"address":address,"value":record.value(&mut remaining)?}));
            }
            json!({"records":values})
        }
        Query::Collection {
            kind,
            offset,
            limit,
        } => record_page(
            records(s, kind, offset),
            kind,
            offset,
            limit,
            &mut remaining,
        )?,
    };
    Ok(json!({"source":snapshot.source,"content":snapshot.snapshot.content_id(),"value":value}))
}
