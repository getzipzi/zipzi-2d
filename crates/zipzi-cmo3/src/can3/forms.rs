//! A root ArtMesh can use native local Form Animation. Its time-remapping
//! attribute picks the editable form at each scene frame.
use super::{
    attributes::{Attribute, Context},
    *,
};
use zipzi_core::{document::MotionTrackView, Mesh, Vec2};

pub(super) struct Forms {
    pub mesh: String,
    pub stepped: bool,
    pub keys: Vec<(i32, i32, Vec<Vec2>)>,
}

pub(super) fn prepare(
    doc: &DocumentState,
    clip: &MotionClip,
    fps: f32,
    budget: &mut usize,
) -> (Vec<Forms>, BTreeSet<String>) {
    let mut forms = Vec::new();
    let mut supported = BTreeSet::new();
    let Some(motion) = &clip.skeletal else {
        return (forms, supported);
    };
    let channels = &motion.channels;
    let order = &channels.draw_order;
    let ordered: BTreeSet<_> = order
        .keys
        .iter()
        .flat_map(|k| k.mesh_values.keys())
        .collect();
    let frame = |time: f32| {
        let n = f64::from(time) * f64::from(fps);
        (n >= 0. && n <= f64::from(i32::MAX) && (n.round() / f64::from(fps)) as f32 == time)
            .then(|| n.round() as i32)
    };
    let eligible = |id: &str| {
        doc.mesh(id).is_some_and(|m| {
            m.parent().is_empty()
                && m.skinning.is_none()
                && doc.slot_member(id).is_none()
                && doc.glues_for_mesh(id).is_empty()
                && !doc
                    .blend_bindings_for_target(id)
                    .any(|b| doc.blend_binding_active(b))
        })
    };
    let setup = |m: &Mesh| {
        m.draw_order
            .unwrap_or_else(|| doc.mesh_order().iter().position(|id| id == &m.id).unwrap() as f32)
            .round() as i32
    };
    if !ordered.is_empty()
        && order
            .keys
            .iter()
            .all(|k| k.values.is_empty() && frame(k.time).is_some())
        && ordered.iter().all(|id| {
            eligible(id)
                && doc.binding_for_mesh(id).is_none()
                && !channels.deforms.contains_key(*id)
        })
    {
        let cost = ordered.iter().fold(0usize, |n, id| {
            n.saturating_add(
                doc.mesh(id)
                    .unwrap()
                    .vertex_ids
                    .len()
                    .saturating_mul(order.keys.len() + 1),
            )
        });
        if cost <= *budget {
            *budget -= cost;
            for id in ordered {
                let mesh = doc.mesh(id).unwrap();
                let mut keys = BTreeMap::from([(0, setup(mesh))]);
                for k in &order.keys {
                    keys.insert(
                        frame(k.time).unwrap(),
                        k.mesh_values
                            .get(id)
                            .copied()
                            .unwrap_or_else(|| setup(mesh)),
                    );
                }
                forms.push(Forms {
                    mesh: id.clone(),
                    stepped: true,
                    keys: keys.into_iter().map(|(f, o)| (f, o, vec![])).collect(),
                });
            }
            supported.insert(order.id.clone());
        }
    }
    for track in clip.all_tracks() {
        let MotionTrackView::MeshDeform(id, track) = track else {
            continue;
        };
        if !eligible(id)
            || track.keys.is_empty()
            || channels.source_deforms.contains_key(id)
            || track
                .keys
                .iter()
                .any(|k| k.vertex_offsets.is_none() || frame(k.time).is_none())
        {
            continue;
        }
        // A non-neutral first key after frame zero is a discontinuity. A linear
        // remapping would start moving the mesh before that key.
        if track.keys[0].time > 0.
            && track.keys[0]
                .vertex_offsets
                .as_ref()
                .unwrap()
                .iter()
                .any(|v| v.offset != Vec2::default())
        {
            continue;
        }
        let mesh = doc.mesh(id).unwrap();
        let cost = mesh.vertex_ids.len().saturating_mul(track.keys.len() + 1);
        if cost > *budget {
            continue;
        }
        *budget -= cost;
        let mut keys = Vec::new();
        let first = frame(track.keys[0].time).unwrap();
        if first > 0 {
            keys.push((0, setup(mesh), vec![]));
        }
        for k in &track.keys {
            let offsets: BTreeMap<_, _> = k
                .vertex_offsets
                .as_ref()
                .unwrap()
                .iter()
                .map(|o| (o.vertex_id, o.offset))
                .collect();
            keys.push((
                frame(k.time).unwrap(),
                setup(mesh),
                mesh.vertex_ids
                    .iter()
                    .map(|v| offsets.get(v).copied().unwrap_or_default())
                    .collect(),
            ));
        }
        forms.push(Forms {
            mesh: id.to_owned(),
            stepped: false,
            keys,
        });
        supported.insert(track.id.clone());
    }
    (forms, supported)
}

impl Animation<'_> {
    pub(super) fn form_map(&mut self, ctx: &Context, forms: &[Forms]) -> (N, Vec<(String, N)>) {
        let mut entries = Vec::new();
        let mut attrs = Vec::new();
        for group in forms {
            let mesh = self.doc.mesh(&group.mesh).unwrap();
            let guid = self.graph.add(
                N::new("CDrawableGuid")
                    .attr("uuid", &mesh.id)
                    .attr("note", &mesh.name),
            );
            let group_ref = self.graph.reserve("KeyFormsForArtMesh");
            let base_order = mesh
                .draw_order
                .unwrap_or_else(|| {
                    self.doc
                        .mesh_order()
                        .iter()
                        .position(|id| id == &mesh.id)
                        .unwrap() as f32
                })
                .round() as i32;
            let form_guid = self.guid("CFormGuid", &mesh.name);
            let origin = self.canvas.origin;
            let form = |order, offsets: &[Vec2]| {
                let base = N::new("ACForm")
                    .field("guid", form_guid.clone())
                    .field("isAnimatedForm", b(true))
                    .field("isLocalAnimatedForm", b(true))
                    .field("_source", N::null())
                    .field("name", N::null())
                    .field("notes", s(""));
                let base = crate::export::appearance(
                    N::new("ACDrawableForm")
                        .field("super", base)
                        .field("drawOrder", i(order)),
                    mesh.appearance,
                )
                .field("coordType", crate::export::coord(""));
                let positions = mesh.base_positions.iter().enumerate().flat_map(|(i, p)| {
                    let delta = offsets.get(i).copied().unwrap_or_default();
                    [origin.x + (p.x + delta.x), origin.y - (p.y + delta.y)]
                });
                N::new("CArtMeshForm")
                    .field("super", base)
                    .field("positions", N::array("float-array", positions))
            };
            let original = self.graph.add(form(base_order, &[]));
            let mut frames = Vec::new();
            let mut cache = Vec::new();
            let mut keys = Vec::new();
            for (frame, order, offsets) in &group.keys {
                let target = form(*order, offsets);
                let key = self.graph.add(
                    N::new("FramePosAndForm")
                        .attr("framePos", frame)
                        .field("targetForm", target)
                        .field("originalForm", original.clone()),
                );
                frames.push(key.clone());
                cache.push(N::new("entry").field("key", i(frame)).field("value", key));
                let value = f64::from(*frame);
                keys.push(Key {
                    frame: *frame,
                    value,
                    curve: if group.stepped { "STEP" } else { "LINEAR" },
                    prev: (value, value),
                    next: (value, value),
                });
            }
            let attr_id = format!("live2DFormEdit_{}", mesh.runtime_id);
            let mut attr = Attribute::new(&attr_id, &mesh.name);
            attr.guid = guid.clone();
            let attr = self.float(ctx, attr, &keys, (0., f64::MAX), 0.);
            let mut linked = self.graph.get(&attr).clone();
            *linked.field_mut("linked_keyFormsForObject").unwrap() =
                group_ref.clone().named("linked_keyFormsForObject");
            self.graph.set(&attr, linked);
            let base = N::new("KeyFormsForObject")
                .field("guid", guid.clone())
                .field("nameForDebug", s(&mesh.name))
                .field("framePosKeyformList", N::list("array_list", frames))
                .field("cached_framePosKeyformMap", map(cache))
                .field("attrTimeRemapping", attr.clone())
                .field("parentDeformerGuid", N::null())
                .field("parentDeformerTypeName", s("FA_ROOT_DEFORMER"));
            let index: BTreeMap<_, _> = mesh
                .vertex_ids
                .iter()
                .enumerate()
                .map(|(i, id)| (*id, i))
                .collect();
            let indices = mesh
                .triangles
                .iter()
                .flat_map(|t| [index[&t[0]], index[&t[2]], index[&t[1]]]);
            self.graph.set(
                &group_ref,
                N::new("KeyFormsForArtMesh")
                    .field("super", base)
                    .field("indices", N::array("int-array", indices)),
            );
            entries.push(N::new("entry").field("key", guid).field("value", group_ref));
            attrs.push((attr_id, attr));
        }
        (map(entries), attrs)
    }
}
