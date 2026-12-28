//! Released MOC3 imports copied cell zero into Setup. Only recover ordinary
//! local channels. Baking additive deltas here would apply them twice in Character.
use super::{context::setup_selection, helpers::stable_id};
use zipzi_core::{state::DocumentState, BindingAxis, SceneTrack, Status};
use zipzi_eval::{
    grid::{self, Selection},
    shape::ShapeColumns,
};

/// Recover unchanged first-cell bases on a v53 MOC3 import, never native rigs.
pub fn restore_v53_setup(
    doc: DocumentState,
    deformers: &[String],
) -> Result<DocumentState, Status> {
    if doc.id() != stable_id("document", "doc", 0, "root") {
        return Ok(doc);
    }
    let select = |axes: &[BindingAxis], len: usize| -> Option<Selection> {
        if axes.is_empty()
            || axes
                .iter()
                .try_fold(1usize, |n, a| n.checked_mul(a.keys.len()))
                != Some(len)
        {
            return None;
        }
        let s = setup_selection(axes, |id| doc.parameter(id)).ok()?;
        (s.indices != [0]).then_some(s)
    };
    let mut out = doc.builder();
    for (index, id) in doc.mesh_order().iter().enumerate() {
        let Some(binding) = doc.binding_for_mesh(id) else {
            continue;
        };
        let mesh = doc.mesh(id).unwrap();
        let rows = &binding.columns;
        if *id != stable_id(doc.id(), "mesh", index, &mesh.runtime_id)
            || rows.positions(0) != Some(mesh.base_positions.as_slice())
            || rows.appearance(0, mesh.appearance) != mesh.appearance
            || rows.draw_order(0) != mesh.draw_order
            || out.authoring_unlocked(id).is_err()
        {
            continue;
        }
        let Some(s) = select(&binding.axes, rows.len()) else {
            continue;
        };
        let mut m = mesh.clone();
        grid::blend_positions(&s, |i| rows.positions(i).unwrap(), &mut m.base_positions)?;
        m.appearance = grid::blend_appearance(&s, |i| rows.appearance(i, mesh.appearance));
        if let Some(order) = mesh.draw_order {
            m.draw_order = Some(
                s.indices
                    .iter()
                    .zip(&s.weights)
                    .map(|(&i, w)| rows.draw_order(i).unwrap_or(order) * w)
                    .sum(),
            );
        }
        if m != *mesh {
            out.replace_mesh(m)?;
        }
    }
    for (index, id) in deformers
        .iter()
        .enumerate()
        .chain(doc.part_order().iter().enumerate())
    {
        let (kind, runtime) = if let Some(t) = doc.transform(id) {
            ("deformer", &t.runtime_id)
        } else if let Some(b) = doc.bone(id) {
            ("deformer", &b.runtime_id)
        } else if let Some(p) = doc.part(id) {
            ("part", &p.runtime_id)
        } else {
            continue;
        };
        if *id != stable_id(doc.id(), kind, index, runtime) {
            continue;
        }
        let mut bindings = doc.bindings_for_scene(id);
        let Some(binding) = bindings.next() else {
            continue;
        };
        if bindings.next().is_some() || out.authoring_unlocked(id).is_err() {
            continue;
        }
        let Some(s) = select(&binding.axes, binding.track.len()) else {
            continue;
        };
        match &binding.track {
            SceneTrack::Properties(forms) => {
                let columns = ShapeColumns::from(forms);
                if let Some(t) = doc.transform(id) {
                    let Some(rows) = forms.lattices() else {
                        continue;
                    };
                    if t.warp.points != rows[0].positions
                        || t.warp.bezier.is_some()
                        || forms.appearance(0, t.appearance) != t.appearance
                    {
                        continue;
                    }
                    let mut next = t.clone();
                    columns.sample_warp(&s, &mut next.warp.points, &mut next.appearance)?;
                    if next != *t {
                        out.replace_transform(next)?;
                    }
                } else if let Some(b) = doc.bone(id) {
                    if forms.bone_local(0, b.setup)? != b.setup {
                        continue;
                    }
                    let mut next = b.clone();
                    columns.sample_bone(&s, &mut next.setup)?;
                    if next != *b {
                        out.replace_bone(next, None)?;
                    }
                }
            }
            SceneTrack::Part { keyforms, .. } => {
                let Some(p) = doc.part(id) else { continue };
                if p.draw_order != keyforms[0].draw_order {
                    continue;
                }
                let mut next = p.clone();
                next.draw_order = s
                    .indices
                    .iter()
                    .zip(&s.weights)
                    .map(|(&i, w)| keyforms[i].draw_order * w)
                    .sum();
                if next != *p {
                    out.replace_part(next)?;
                }
            }
        }
    }
    for (index, id) in doc.glue_order().iter().enumerate() {
        let glue = doc.glue(id).unwrap();
        let Some(binding) = &glue.binding else {
            continue;
        };
        if *id != stable_id(doc.id(), "glue", index, &glue.runtime_id)
            || binding.keyforms.first().map(|k| k.intensity) != Some(glue.intensity)
            || out.authoring_unlocked(id).is_err()
        {
            continue;
        }
        let Some(s) = select(&binding.axes, binding.keyforms.len()) else {
            continue;
        };
        let mut next = glue.clone();
        next.intensity = s
            .indices
            .iter()
            .zip(&s.weights)
            .map(|(&i, w)| binding.keyforms[i].intensity * w)
            .sum();
        if next != *glue {
            out.replace_glue(next)?;
        }
    }
    Ok(out.freeze()?.state)
}
