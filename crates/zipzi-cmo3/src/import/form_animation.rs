//! Read editable local ArtMesh forms with identity or stepped time remapping.
use super::{
    graph::{attr, Graph, Node},
    invalid, Result,
};
use std::collections::{BTreeMap, BTreeSet};
use zipzi_core::{skeleton::*, state::DocumentState, Vec2};

pub(super) fn read(
    g: &Graph<'_>,
    forms: Node<'_>,
    doc: &DocumentState,
    fps: f32,
) -> Result<Option<SkeletalChannels>> {
    if !g.list(forms, "formMapOnGlobal")?.is_empty() {
        return Err(invalid("Unsupported global CAN3 Form Animation"));
    }
    let groups = g.list(forms, "formMapOnLocal")?;
    if groups.is_empty() {
        return Ok(None);
    }
    let mut channels = SkeletalChannels::default();
    let mut orders = BTreeMap::new();
    let mut grid = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for entry in groups {
        let id = g.guid(entry, "key")?;
        let mesh = doc
            .mesh(&id)
            .ok_or_else(|| invalid(format!("Form Animation has missing mesh {id}")))?;
        let group = g.req(entry, "value")?;
        if !group.has_tag_name("KeyFormsForArtMesh")
            || g.guid(group, "guid")? != id
            || g.text(group, "parentDeformerTypeName")? != "FA_ROOT_DEFORMER"
            || !mesh.parent().is_empty()
            || !seen.insert(id.clone())
        {
            return Err(invalid("Unsupported CAN3 form target or parent"));
        }
        let indices: BTreeMap<_, _> = mesh
            .vertex_ids
            .iter()
            .enumerate()
            .map(|(n, v)| (*v, n))
            .collect();
        let topology = mesh
            .triangles
            .iter()
            .flat_map(|t| [indices[&t[0]], indices[&t[2]], indices[&t[1]]]);
        if !topology.eq(g.array::<usize>(group, "indices")?) {
            return Err(invalid(
                "Form Animation mesh triangle mapping differs from the linked model",
            ));
        }
        let attribute = g.req(group, "attrTimeRemapping")?;
        let sequence = g.req(attribute, "valueData")?;
        let curves = g.list(sequence, "curveTypes")?;
        let points = g.list(sequence, "points")?;
        let keys = g.list(group, "framePosKeyformList")?;
        if keys.is_empty()
            || curves.len() != keys.len()
            || points.len() != keys.len()
            || !g.optional(attribute, "isActive", true)?
            || g.optional(attribute, "isRepeat", false)?
        {
            return Err(invalid("Unsupported CAN3 form remapping"));
        }
        let stepped = curves[0].attribute("v") == Some("STEP");
        let mut deform = Vec::new();
        let mut order = BTreeMap::new();
        let mut previous = -1;
        for ((key, point), curve) in keys.into_iter().zip(points).zip(curves) {
            let frame: i32 = attr(key, "framePos")?;
            let anchor = g.req(point, "anchor")?;
            if frame <= previous
                || g.number::<i32>(anchor, "pos")? != frame
                || g.number::<f64>(anchor, "doubleValue")? != f64::from(frame)
                || curve.attribute("v") != Some(if stepped { "STEP" } else { "LINEAR" })
            {
                return Err(invalid("Unsupported CAN3 form interpolation or remapping"));
            }
            previous = frame;
            let orig = g.req(key, "originalForm")?;
            let target = g.req(key, "targetForm")?;
            if !orig.has_tag_name("CArtMeshForm")
                || !target.has_tag_name("CArtMeshForm")
                || g.text(g.req(orig, "coordType")?, "coordName")? != "Canvas"
                || g.text(g.req(target, "coordType")?, "coordName")? != "Canvas"
                || g.number::<f32>(orig, "opacity")? != g.number::<f32>(target, "opacity")?
            {
                return Err(invalid("Unsupported CAN3 animated form appearance"));
            }
            for name in ["multiplyColor", "screenColor"] {
                let (a, b) = (g.req(orig, name)?, g.req(target, name)?);
                if ["red", "green", "blue", "alpha"]
                    .iter()
                    .any(|k| a.attribute(*k) != b.attribute(*k))
                {
                    return Err(invalid("Unsupported CAN3 animated form tint"));
                }
            }
            let before = g.floats(orig, "positions")?;
            let after = g.floats(target, "positions")?;
            if before.len() != 2 * mesh.vertex_ids.len() || before.len() != after.len() {
                return Err(invalid("Mismatched CAN3 form topology"));
            }
            let offsets: Vec<_> = before
                .chunks_exact(2)
                .zip(after.chunks_exact(2))
                .zip(&mesh.vertex_ids)
                .filter_map(|((a, b), &vertex_id)| {
                    let offset = Vec2::new(b[0] - a[0], a[1] - b[1]);
                    (offset != Vec2::default()).then_some(MeshVertexOffset { vertex_id, offset })
                })
                .collect();
            let base_order = g.number::<i32>(orig, "drawOrder")?;
            let target_order = g.number::<i32>(target, "drawOrder")?;
            if deform.is_empty()
                && order.is_empty()
                && frame > 0
                && (target_order != base_order || !offsets.is_empty())
            {
                return Err(invalid(
                    "Animated first form after frame zero has no neutral setup key",
                ));
            }
            if stepped {
                if !offsets.is_empty() || doc.binding_for_mesh(&id).is_some() {
                    return Err(invalid(
                        "Unsupported stepped mesh deformation or parameter-driven order",
                    ));
                }
                order.insert(frame, (target_order != base_order).then_some(target_order));
                grid.insert(frame);
            } else {
                if target_order != base_order {
                    return Err(invalid("Unsupported interpolated draw order"));
                }
                deform.push(DeformKey {
                    id: super::animation::id(),
                    time: frame as f32 / fps,
                    offset: 0,
                    values: Default::default(),
                    interpolation: None,
                    vertex_offsets: Some(offsets.into()),
                    influence_offsets: None,
                });
            }
        }
        if stepped {
            orders.insert(id, order);
        } else {
            channels.deforms.insert(
                id,
                SkeletalKeyTrack {
                    id: super::animation::id(),
                    keys: deform.into(),
                },
            );
        }
    }
    if !orders.is_empty() {
        channels.draw_order = SkeletalKeyTrack {
            id: super::animation::id(),
            keys: grid
                .into_iter()
                .map(|frame| {
                    let mesh_values = orders
                        .iter()
                        .filter_map(|(id, keys)| {
                            keys.range(..=frame)
                                .next_back()
                                .and_then(|(_, v)| v.map(|o| (id.clone(), o)))
                        })
                        .collect();
                    DrawOrderKey {
                        id: super::animation::id(),
                        time: frame as f32 / fps,
                        values: Default::default(),
                        mesh_values,
                    }
                })
                .collect::<Vec<_>>()
                .into(),
        };
    }
    Ok(Some(channels))
}
