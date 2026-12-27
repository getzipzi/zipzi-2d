use super::context::Moc3EncoderContext;
use super::helpers::{format_units, index_of, write_colors, write_id, write_positions};
use crate::{layout::checked, schema::section};
use zipzi_core::{PreciseVec2, Status};

impl Moc3EncoderContext<'_> {
    pub(super) fn encode_transforms(&mut self) -> Result<(), Status> {
        for id in &self.transforms {
            let layout = &self.shapes[id];
            let index = layout.binding.map_or(0, |b| self.binding_indices[b]);
            let count = checked(layout.count, id)?;
            let stored = count.max(1i32 << layout.axes.len());
            let transform = self.doc.transform(id);
            let record = self.doc.bone_record(id);
            let (runtime_id, enabled, part, parent, prefix, type_slot, form_slot) =
                if let Some(t) = transform {
                    (&t.runtime_id, t.enabled, t.part(), t.parent(), "warp", 2, 7)
                } else {
                    let b = record.ok_or_else(|| Status::error("MISSING_BONE", id))?;
                    (
                        &b.bone.runtime_id,
                        b.bone.enabled,
                        b.part(),
                        b.bone.parent(),
                        "rotation",
                        3,
                        8,
                    )
                };
            write_id(
                &mut self.l,
                section::DEFORMER_SRC_ID,
                "deformer_src.id",
                runtime_id,
            )?;
            self.l.integer("deformer_src.binding_idx", index)?;
            self.l.integer("deformer_src.visible", 1)?;
            self.l.integer("deformer_src.enable", i32::from(enabled))?;
            self.l.integer(
                "deformer_src.parent_part_idx",
                index_of(&self.part_indices, part),
            )?;
            self.l.integer(
                "deformer_src.parent_deformer_idx",
                index_of(&self.transform_indices, parent),
            )?;
            self.l
                .integer("deformer_src.type", i32::from(record.is_some()))?;
            let local = self.l.counts[type_slot];
            self.l.counts[type_slot] += 1;
            self.l.integer("deformer_src.local_idx", local as i32)?;
            self.l
                .integer(&format!("{prefix}_src.binding_idx"), index)?;
            self.l.integer(
                &format!("{prefix}_src.keyform_off"),
                self.l.counts[form_slot] as i32,
            )?;
            self.l.integer(&format!("{prefix}_src.key_len"), count)?;
            let color = checked(self.l.field("keyform_mul_color_src.r")?.len() / 4, id)?;
            self.l
                .integer(&format!("{prefix}_src.key_color_off"), color)?;
            if let Some(t) = transform {
                self.warp_local_indices.insert(id.clone(), local as usize);
                self.l
                    .integer("warp_src.vertex_count", checked(t.warp.points.len(), id)?)?;
                self.l.integer("warp_src.row", t.warp.rows as i32)?;
                self.l.integer("warp_src.col", t.warp.columns as i32)?;
                self.l
                    .integer("warp_src.quad_transform", i32::from(t.warp.quad))?;
            } else {
                self.rotation_local_indices
                    .insert(id.clone(), local as usize);
                // Export uses the canonical Y-up canvas, including normalized
                // base angles of bones imported below reflected UV lattices.
                self.l
                    .scalar("rotation_src.base_angle", record.unwrap().bone.base_angle)?;
            }
            for i in 0..stored {
                let k = i.min(count - 1) as usize;
                let appearance = if let Some(t) = transform {
                    let (points, a) = layout.warp(k, &t.warp.points, t.appearance);
                    write_positions(&mut self.l, self.doc, "warp_key_src", parent, points)?;
                    a
                } else {
                    let b = &record.unwrap().bone;
                    let p = layout.bone(k, b.setup)?;
                    let o = zipzi_core::evaluation::parent_origin(
                        self.doc,
                        parent,
                        PreciseVec2::new(p.x, p.y),
                    )?;
                    let o = format_units(self.doc, parent, o)?;
                    self.l.scalar("rotation_key_src.origin_x", o.x)?;
                    self.l.scalar("rotation_key_src.origin_y", o.y)?;
                    self.l.scalar("rotation_key_src.angle", p.rotation)?;
                    self.l
                        .scalar("rotation_key_src.scale", p.scale_x / b.scale_unit)?;
                    self.l
                        .integer("rotation_key_src.reflect_x", i32::from(p.reflect_x))?;
                    self.l
                        .integer("rotation_key_src.reflect_y", i32::from(p.reflect_y))?;
                    p.appearance
                };
                self.l
                    .scalar(&format!("{prefix}_key_src.opacity"), appearance.opacity)?;
                write_colors(&mut self.l, &format!("{prefix}_key_src"), &appearance)?;
            }
            self.l.counts[form_slot] += stored as u32;
        }
        Ok(())
    }
}
