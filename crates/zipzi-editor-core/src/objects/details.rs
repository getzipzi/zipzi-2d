//! Serialize one inspector object from the same model and graph capture.
use super::{Model, ObjectIndex, ObjectKind as K, ObjectRef, RelationKind as R};
use serde_json::{Value, json};
use zipzi_core::{
    BindingAxis,
    document::{BindingIdentityKind, PhysicsAsset, PhysicsSetting},
};

impl ObjectIndex {
    pub(crate) fn details_json(&self, model: &Model, object: &ObjectRef) -> Option<Value> {
        self.get(object)?;
        Some(self.read_details(model, object).unwrap_or_default())
    }

    fn read_details(&self, model: &Model, object: &ObjectRef) -> Option<Value> {
        let id = object.id.as_str();
        Some(match object.kind {
            K::Document => json!({
                "export_settings": model.setup().export,
                "source_canvas": model.setup().source_canvas,
                "model_settings": model.model3_settings(),
                "display_info": model.display_info(),
                "missing_attachments": model.missing_attachments(),
                "draw_groups": model.draw_order_groups(),
            }),
            K::Mesh => {
                with_availability(model, id, super::scene::mesh_index_payload(model.mesh(id)?))
            }
            K::Part => json!(model.part(id)?),
            K::Deformer => super::properties::deformer_properties(model.transform(id)?),
            K::Offscreen => with_availability(model, id, json!(model.offscreen(id)?)),
            K::DrawOrderGroup => json!(self.draw_groups.iter().find(|group| {
                if group.owner.is_empty() {
                    id == model.id()
                } else {
                    id == group.owner
                }
            })?),
            K::Parameter => json!(model.parameter(id)?),
            K::ParameterGroup => json!(model.parameter_group(id)?),
            K::MeshBinding | K::SceneBinding | K::GlueBinding | K::BlendBinding => {
                let binding = self.binding(object)?;
                json!({
                    "axes": binding.axes,
                    "keyforms": binding.points.len(),
                    "parameter_pad_available": binding.supports_parameter_pad(),
                })
            }
            K::BindingAxis | K::BindingSample => binding_child_details(model, object)?,
            K::BlendKeyTable => json!(model.blend_key_table(id)?),
            K::BlendConstraint => json!(model.blend_constraint(id)?),
            K::Glue => {
                let glue = model.glue(id)?;
                with_availability(
                    model,
                    id,
                    json!({
                        "name": glue.name, "intensity": glue.intensity,
                        "pairs": glue.pairs, "runtime_id": glue.runtime_id,
                    }),
                )
            }
            K::GlueVertexPair => json!(model.glue_pair(id)?),
            K::ModelParameterGroup => json!(model.model_parameter_group(id)?),
            K::ModelParameterMember => {
                let owner = self.containing(object, K::ModelParameterGroup)?;
                let group = model.model_parameter_group(&owner.id)?;
                json!(group.parameters.iter().find(|member| member.id == id)?)
            }
            K::ModelHitArea => json!(model.model_hit_area(id)?),
            K::CdiCombinedSet => json!(
                model
                    .display_info()
                    .combined_parameters
                    .as_ref()?
                    .iter()
                    .find(|set| set.id == id)?
            ),
            K::CdiCombinedMember => {
                let owner = self.containing(object, K::CdiCombinedSet)?;
                let sets = model.display_info().combined_parameters.as_ref()?;
                let set = sets.iter().find(|set| set.id == owner.id)?;
                json!(set.members.iter().find(|member| member.id == id)?)
            }
            K::MotionGroup => json!(model.motion_group(id)?),
            K::MotionRegistration => json!(model.motion_registration(id)?.1),
            K::MotionTrack | K::MotionKey => self.motion_child_details(model, object)?,
            K::MotionEvent => {
                let owner = self.containing(object, K::Motion)?;
                let clip = model.motion(&owner.id)?;
                json!(clip.events.iter().find(|event| event.id == id)?)
            }
            K::Motion => super::motions::motion_properties(model.motion(id)?),
            K::Expression => json!(model.expression(id)?),
            K::ExpressionEntry => json!(model.expression_entry(id)?.1),
            K::Physics => {
                let physics = model.physics().as_deref().filter(|p| p.id == id)?;
                json!({"meta": physics.data.meta, "extensions": physics.data.extensions})
            }
            K::PhysicsGroup => {
                physics_group_details(model.physics().as_deref()?, model.physics_group(id)?)
            }
            K::PhysicsInput => json!(model.physics_input(id)?.1),
            K::PhysicsOutput => json!(model.physics_output(id)?.1),
            K::PhysicsNode => {
                let owner = self.containing(object, K::PhysicsGroup)?;
                let group = model.physics_group(&owner.id)?;
                json!(group.vertices.iter().find(|vertex| vertex.id == id)?)
            }
            K::Pose => {
                let pose = model.pose().as_deref().filter(|p| p.id == id)?;
                json!({"fade_in": pose.fade_in, "file_type": pose.file_type, "extensions": pose.extensions})
            }
            K::PoseGroup => json!({"name": model.pose_group(id)?.name}),
            K::PoseEntry => json!(model.pose_entry(id)?.1),
            K::PoseLink => json!(model.pose_link(id)?.1),
            K::Texture => json!(model.asset(id)?),
            K::Attachment => {
                let attachment = model.package_attachments().iter().find(|a| a.id == id)?;
                json!({"path": attachment.path, "bytes": attachment.bytes.as_ref().map(|b| b.len())})
            }
            K::Bone => {
                let record = model.bone_record(id)?;
                let world = model.prepared_rig().ok().flatten().and_then(|rig| {
                    let slot = self.structure.slots.get(object)?;
                    let ordinal = slot.checked_sub(self.structure.bone_slots.start)?;
                    rig.setup_worlds().get(ordinal)
                });
                super::skeleton::bone_properties(&record.bone, record.part_id.as_str(), world)
            }
            K::Slot => {
                let slot = model.slot(id)?;
                json!({
                    "bone": slot.bone_id,
                    "draw_order": slot.draw_order,
                    "setup_placeholder": slot.setup_placeholder_id,
                    "color": slot.color,
                })
            }
            K::Placeholder => {
                let edge = self
                    .outgoing(object)
                    .find(|edge| edge.kind == R::RigParent && edge.target.kind == K::Slot)?;
                json!({"slot": edge.target.id})
            }
            K::Skin => {
                let skin = model.skin_record(id)?;
                let settings = model.skin_settings();
                json!({
                    "entries": skin.skin.entries.len(),
                    "active_bones": skin.bones,
                    "active_constraints": skin.constraints,
                    "setup_active": settings.setup_skins.contains(&skin.skin.id),
                    "default": settings.default_skin_id.as_deref() == Some(id),
                })
            }
            K::ControlShape => json!({"weighted": model.control_shape(id)?.skinning.is_some()}),
            K::RigConstraint => {
                let constraint = model.skeletal_constraint(id)?;
                let order = model
                    .skeletal_constraint_order()
                    .iter()
                    .position(|value| value == id)?;
                json!({
                    "kind": constraint.kind,
                    "order": order,
                    "target": constraint.target,
                    "bones": constraint.bones,
                    "setup": constraint.setup,
                })
            }
            K::Unresolved => {
                let (category, runtime_id) = id.split_once(':')?;
                json!({"category": category, "runtime_id": runtime_id})
            }
        })
    }

    fn containing(&self, object: &ObjectRef, kind: K) -> Option<&ObjectRef> {
        self.incoming(object)
            .find(|edge| edge.kind == R::Contains && edge.source.kind == kind)
            .map(|edge| &edge.source)
    }
}

fn with_availability(model: &Model, id: &str, mut details: Value) -> Value {
    let projection = model.scene_projection();
    let disabled: Vec<_> = projection
        .disabled
        .iter()
        .filter(|item| item.id == id)
        .collect();
    details["availability"] = json!(disabled);
    details
}

fn physics_group_details(physics: &PhysicsAsset, group: &PhysicsSetting) -> Value {
    let name = physics
        .data
        .meta
        .dictionary
        .iter()
        .find(|entry| entry.id == group.id)
        .map_or(group.id.as_str(), |entry| entry.name.as_str());
    let mut details = json!(group);
    details["name"] = json!(name);
    details["fps"] = json!(physics.data.meta.fps.unwrap_or(30.));
    details
}

pub(super) fn binding_axes<'a>(model: &'a Model, owner: &str) -> Option<&'a [BindingAxis]> {
    model
        .binding(owner)
        .map(|b| b.axes.as_slice())
        .or_else(|| model.scene_binding(owner).map(|b| b.axes.as_slice()))
        .or_else(|| {
            model
                .glue(owner)?
                .binding
                .as_ref()
                .map(|b| b.axes.as_slice())
        })
}

fn binding_child_details(model: &Model, object: &ObjectRef) -> Option<Value> {
    let id = &object.id;
    let child = model.binding_identity(id)?;
    let owner = &child.owner;
    let fields = match child.kind {
        BindingIdentityKind::Axis => {
            let axis = binding_axes(model, owner)?
                .iter()
                .find(|axis| &axis.id == id)?;
            json!({"parameter_id": axis.parameter_id, "samples": axis.samples})
        }
        BindingIdentityKind::Sample => {
            if let Some(axis) = child.axis.as_ref() {
                let axis = binding_axes(model, owner)?
                    .iter()
                    .find(|item| &item.id == axis)?;
                let sample = axis.samples.iter().find(|sample| &sample.id == id)?;
                json!({"value": sample.value})
            } else if let Some(table) = model.blend_key_table(owner) {
                let sample = table.samples.iter().find(|sample| &sample.id == id)?;
                json!({"value": sample.value, "base": table.base_sample_id == sample.id})
            } else {
                let sample = model
                    .blend_constraint(owner)?
                    .samples
                    .iter()
                    .find(|sample| &sample.id == id)?;
                json!({"value": sample.value, "weight": sample.weight})
            }
        }
    };
    Some(json!({"owner": owner, "axis": child.axis, "fields": fields}))
}
