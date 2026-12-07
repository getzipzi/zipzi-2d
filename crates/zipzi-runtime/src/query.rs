//! Bounded source-preserving reads of stable object identities.
mod motion;
use crate::types::error;
use motion::QueryRecord;
use serde::Serialize;
use serde_json::{json, Value};
use zipzi_contract::kernel::AssetRecord;
use zipzi_contract::skeleton::{RigConstraint, SkinRecord, Slot, SlotMember};
use zipzi_contract::{
    authoring::ObjectKind, document::*, kernel_wire::Query, model::*, physics_document::*,
};
use zipzi_core::{document::ExpressionAsset, state::DocumentState};
use zipzi_sdk::{SourcedSnapshot, Status};
trait Record {
    fn id(&self) -> &str;
    fn value(&self, remaining: &mut usize) -> Result<Value, Status>;
}
pub(crate) fn bounded(value: &impl Serialize, remaining: &mut usize) -> Result<Value, Status> {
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
    let mut count = Count(0, *remaining);
    serde_json::to_writer(&mut count, value)
        .map_err(|_| error("RESOURCE_LIMIT", "Response exceeds its result bound"))?;
    *remaining -= count.0;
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
    MotionClip,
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
    MotionTrack,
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

fn records(s: &DocumentState, kind: ObjectKind) -> Box<dyn Iterator<Item = QueryRecord<'_>> + '_> {
    macro_rules! iter {
        ($e:expr) => {
            Box::new($e.map(|v| QueryRecord::Stored(v)))
        };
    }
    match kind {
        ObjectKind::Asset => iter!(s.asset_order().iter().filter_map(|id| s.asset(id))),
        ObjectKind::Parameter => iter!(s.parameter_order().iter().filter_map(|id| s.parameter(id))),
        ObjectKind::Part => iter!(s.part_order().iter().filter_map(|id| s.part(id))),
        ObjectKind::Transform => iter!(s.transform_order().iter().filter_map(|id| s.transform(id))),
        ObjectKind::Bone => iter!(s.bone_order().iter().filter_map(|id| s.bone_record(id))),
        ObjectKind::Slot => iter!(s.slot_order().iter().filter_map(|id| s.slot(id))),
        ObjectKind::SkeletalConstraint => iter!(s
            .skeletal_constraint_order()
            .iter()
            .filter_map(|id| s.skeletal_constraint(id))),
        ObjectKind::Skin => iter!(s.skin_order().iter().filter_map(|id| s.skin_record(id))),
        ObjectKind::ControlShape => iter!(s
            .slot_order()
            .iter()
            .filter_map(|id| s.slot(id))
            .flat_map(|slot| &slot.members)
            .filter(|m| matches!(m, SlotMember::Control { .. }))),
        ObjectKind::Mesh => iter!(s.mesh_order().iter().filter_map(|id| s.mesh(id))),
        ObjectKind::MeshBinding => iter!(s.binding_order().iter().filter_map(|id| s.binding(id))),
        ObjectKind::SceneBinding => iter!(s
            .scene_binding_order()
            .iter()
            .filter_map(|id| s.scene_binding(id))),
        ObjectKind::BlendKeyTable => iter!(s
            .blend_key_table_order()
            .iter()
            .filter_map(|id| s.blend_key_table(id))),
        ObjectKind::BlendConstraint => iter!(s
            .blend_constraint_order()
            .iter()
            .filter_map(|id| s.blend_constraint(id))),
        ObjectKind::BlendBinding => iter!(s
            .blend_binding_order()
            .iter()
            .filter_map(|id| s.blend_binding(id))),
        ObjectKind::Glue => iter!(s.glue_order().iter().filter_map(|id| s.glue(id))),
        ObjectKind::Offscreen => iter!(s.offscreen_order().iter().filter_map(|id| s.offscreen(id))),
        ObjectKind::Expression => iter!(s
            .expression_order()
            .iter()
            .filter_map(|id| s.expression(id))),
        ObjectKind::Motion => iter!(s.motion_order().iter().filter_map(|id| s.motion(id))),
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
                ),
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
        ObjectKind::MotionTrack => Box::new(motion::clips(s).flat_map(|clip| {
            clip.all_tracks().map(|track| match track {
                MotionTrackView::Curve(curve) => QueryRecord::Stored(curve),
                _ => QueryRecord::Track(&clip.id, track),
            })
        })),
        ObjectKind::MotionKey => Box::new(
            motion::clips(s)
                .flat_map(|clip| clip.all_tracks())
                .flat_map(|t| motion::keys(t, None, None)),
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
fn record_page<'a>(
    records: impl Iterator<Item = QueryRecord<'a>>,
    kind: ObjectKind,
    offset: usize,
    limit: usize,
    remaining: &mut usize,
) -> Result<Value, Status> {
    if !(1..=256).contains(&limit) {
        return Err(error("RESOURCE_LIMIT", "Page size must be 1–256"));
    }
    let mut iter = records.skip(offset);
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
        Query::CollectionCapabilities { target } => {
            bounded(&s.collection_capabilities(&target)?, &mut remaining)?
        }
        Query::Summary => {
            json!({"id":s.id(),"setup":s.setup(),"meshes":s.mesh_order().len(),"parameters":s.parameter_order().len(),"assets":s.asset_order().len()})
        }
        Query::MotionSummaries {
            clip,
            offset,
            limit,
        } => {
            let clips: Box<dyn Iterator<Item = &MotionClip>> = match clip {
                Some(id) => Box::new(std::iter::once(motion::clip(s, &id)?)),
                None => Box::new(motion::clips(s)),
            };
            record_page(
                clips.map(QueryRecord::Summary),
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
            motion::tracks(motion::clip(s, &clip)?, kind),
            ObjectKind::MotionTrack,
            offset,
            limit,
            &mut remaining,
        )?,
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
            let track = motion::clip(s, &clip)?
                .all_tracks()
                .find(|t| t.id() == track)
                .ok_or_else(|| error("MISSING_MOTION_TRACK", &track))?;
            record_page(
                motion::keys(track, start, end),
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
            Value::Null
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
                let record = match address.kind {
                    ObjectKind::Bone => s.bone_record(&address.id).map(|r| QueryRecord::Stored(r)),
                    ObjectKind::Slot => s.slot(&address.id).map(|r| QueryRecord::Stored(r)),
                    ObjectKind::SkeletalConstraint => s
                        .skeletal_constraint(&address.id)
                        .map(|r| QueryRecord::Stored(r)),
                    ObjectKind::Skin => s.skin_record(&address.id).map(|r| QueryRecord::Stored(r)),
                    ObjectKind::ControlShape => s
                        .slot_member(&address.id)
                        .map(|(_, m)| m)
                        .filter(|m| matches!(m, SlotMember::Control { .. }))
                        .map(|r| QueryRecord::Stored(r)),
                    ObjectKind::DrawOrderGroup => {
                        s.drawing_group(&address.id).map(|r| QueryRecord::Stored(r))
                    }
                    kind => records(s, kind).find(|r| r.id() == address.id),
                }
                .ok_or_else(|| {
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
        } => record_page(records(s, kind), kind, offset, limit, &mut remaining)?,
    };
    Ok(json!({"source":snapshot.source,"content":snapshot.snapshot.content_id(),"value":value}))
}
