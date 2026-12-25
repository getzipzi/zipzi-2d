use super::*;
#[derive(Clone)]
pub(super) struct DeltaVector {
    pub values: Vec<f32>,
    pub colors: u8,
}
impl DeltaVector {
    pub fn zero(n: usize) -> Self {
        Self {
            values: vec![0.; n],
            colors: 0,
        }
    }
}
// Checking optional channel compatibility must not copy the geometry.
pub(super) fn color_mask(forms: &DeltaKeyforms, slot: usize) -> u8 {
    let (multiply, screen) = match forms {
        DeltaKeyforms::Mesh(f) => (f[slot].multiply, f[slot].screen),
        DeltaKeyforms::Warp(f) => (f[slot].multiply, f[slot].screen),
        DeltaKeyforms::Rotation(f) => (f[slot].multiply, f[slot].screen),
        DeltaKeyforms::Offscreen(f) => (f[slot].multiply, f[slot].screen),
        DeltaKeyforms::Part(_) | DeltaKeyforms::Glue(_) => return 0,
    };
    u8::from(multiply.is_some()) | (u8::from(screen.is_some()) << 1)
}

pub(super) fn pack(forms: &DeltaKeyforms, slot: usize) -> DeltaVector {
    let mut v = Vec::new();
    let colors = color_mask(forms, slot);
    let color = |multiply: Option<[f32; 3]>, screen: Option<[f32; 3]>, v: &mut Vec<f32>| {
        v.extend(multiply.unwrap_or([0.; 3]));
        v.extend(screen.unwrap_or([0.; 3]));
    };
    match forms {
        DeltaKeyforms::Mesh(f) => {
            let f = &f[slot];
            for p in &f.positions {
                v.extend([p.x, p.y]);
            }
            v.push(f.opacity.unwrap_or(0.));
            v.push(f.draw_order.unwrap_or(0.));
            color(f.multiply, f.screen, &mut v);
        }
        DeltaKeyforms::Warp(f) => {
            let f = &f[slot];
            for p in &f.points {
                v.extend([p.x, p.y]);
            }
            v.push(f.opacity.unwrap_or(0.));
            color(f.multiply, f.screen, &mut v);
        }
        DeltaKeyforms::Rotation(f) => {
            let f = &f[slot];
            let p = f.origin.unwrap_or_default();
            v.extend([
                p.x,
                p.y,
                f.angle.unwrap_or(0.),
                f.scale.unwrap_or(0.),
                f.opacity.unwrap_or(0.),
            ]);
            color(f.multiply, f.screen, &mut v);
        }
        DeltaKeyforms::Part(f) => v.push(f[slot].draw_order),
        DeltaKeyforms::Glue(f) => v.push(f[slot].intensity),
        DeltaKeyforms::Offscreen(f) => {
            let f = &f[slot];
            v.push(f.opacity);
            // Offscreen multiply stores a multiplier with neutral value 1;
            // all conversion math operates on additive deltas with neutral 0.
            color(f.multiply.map(|c| c.map(|v| v - 1.)), f.screen, &mut v);
        }
    }
    DeltaVector { values: v, colors }
}
pub(super) fn unpack(
    kind: BlendShapeTargetKind,
    forms: Vec<(String, DeltaVector)>,
) -> DeltaKeyforms {
    macro_rules! build {
        ($variant:ident,$f:expr) => {
            DeltaKeyforms::$variant(
                forms
                    .into_iter()
                    .map(|(sample_id, v)| {
                        let f = $f;
                        f(sample_id, v)
                    })
                    .collect(),
            )
        };
    }
    let color = |v: &DeltaVector, offset: usize, bit: u8| {
        if v.colors & bit != 0 {
            Some(v.values[offset..offset + 3].try_into().unwrap())
        } else {
            None
        }
    };
    match kind {
        BlendShapeTargetKind::Mesh => build!(Mesh, |sample_id: String, v: DeltaVector| {
            let n = (v.values.len() - 8) / 2;
            DeltaMeshKeyform {
                sample_id,
                positions: v.values[..n * 2]
                    .chunks_exact(2)
                    .map(|p| Vec2::new(p[0], p[1]))
                    .collect(),
                opacity: Some(v.values[n * 2]),
                draw_order: Some(v.values[n * 2 + 1]),
                multiply: color(&v, n * 2 + 2, 1),
                screen: color(&v, n * 2 + 5, 2),
            }
        }),
        BlendShapeTargetKind::Warp => build!(Warp, |sample_id: String, v: DeltaVector| {
            let n = (v.values.len() - 7) / 2;
            DeltaWarpKeyform {
                sample_id,
                points: v.values[..n * 2]
                    .chunks_exact(2)
                    .map(|p| Vec2::new(p[0], p[1]))
                    .collect(),
                opacity: Some(v.values[n * 2]),
                multiply: color(&v, n * 2 + 1, 1),
                screen: color(&v, n * 2 + 4, 2),
            }
        }),
        BlendShapeTargetKind::Rotation => build!(Rotation, |sample_id: String, v: DeltaVector| {
            DeltaRotationKeyform {
                sample_id,
                origin: Some(Vec2::new(v.values[0], v.values[1])),
                angle: Some(v.values[2]),
                scale: Some(v.values[3]),
                opacity: Some(v.values[4]),
                multiply: color(&v, 5, 1),
                screen: color(&v, 8, 2),
            }
        }),
        BlendShapeTargetKind::Part => {
            build!(Part, |sample_id: String, v: DeltaVector| DeltaPartKeyform {
                sample_id,
                draw_order: v.values[0]
            })
        }
        BlendShapeTargetKind::Glue => {
            build!(Glue, |sample_id: String, v: DeltaVector| DeltaGlueKeyform {
                sample_id,
                intensity: v.values[0]
            })
        }
        BlendShapeTargetKind::Offscreen => {
            build!(Offscreen, |sample_id: String, v: DeltaVector| {
                DeltaOffscreenKeyform {
                    sample_id,
                    opacity: v.values[0],
                    multiply: color(&v, 1, 1).map(|c| c.map(|v| v + 1.)),
                    screen: color(&v, 4, 2),
                }
            })
        }
    }
}
pub(super) fn sample(
    table: &BlendShapeKeyTable,
    forms: &DeltaKeyforms,
    value: f32,
    width: usize,
) -> Result<DeltaVector, Status> {
    let weights = super::grid_plan::segment(&table.samples, value)?.weights();
    let mut out = DeltaVector::zero(width);
    let mut chosen = None;
    for &(i, w) in weights.slice() {
        if i == table.base_key_idx {
            continue;
        }
        let v = pack(forms, i);
        if let Some(colors) = chosen {
            if colors != v.colors {
                return Err(Status::error(
                    "OPTIONAL_CHANNEL_NOT_REPRESENTABLE",
                    "Color presence changes across the resampled segment",
                ));
            }
        } else {
            chosen = Some(v.colors);
        }
        for (x, y) in out.values.iter_mut().zip(v.values) {
            *x += y * w;
        }
    }
    out.colors = chosen.unwrap_or(0);
    Ok(out)
}
impl Model<'_> {
    pub(super) fn delta_width(
        &self,
        kind: BlendShapeTargetKind,
        target: &str,
    ) -> Result<usize, Status> {
        let missing = || Status::error("MISSING_OBJECT", target);
        Ok(match kind {
            BlendShapeTargetKind::Mesh => {
                self.get_mesh(target).ok_or_else(missing)?.vertex_ids.len() * 2 + 8
            }
            BlendShapeTargetKind::Warp => {
                self.get_transform(target)
                    .and_then(Transform::warp)
                    .ok_or_else(missing)?
                    .points
                    .len()
                    * 2
                    + 7
            }
            BlendShapeTargetKind::Rotation => {
                self.get_transform(target)
                    .and_then(Transform::rotation)
                    .ok_or_else(missing)?;
                11
            }
            BlendShapeTargetKind::Part => {
                self.get_part(target).ok_or_else(missing)?;
                1
            }
            BlendShapeTargetKind::Glue => {
                self.get_glue(target).ok_or_else(missing)?;
                1
            }
            BlendShapeTargetKind::Offscreen => {
                self.get_offscreen(target).ok_or_else(missing)?;
                7
            }
        })
    }
}

/// Keep the exact authored data for each retained slot, including the inactive
/// base form and optional channels. Only new samples have generated values.
pub(super) fn merge_samples(
    source: &DeltaKeyforms,
    inserted: DeltaKeyforms,
    old_slots: &[Option<usize>],
    control: &ConversionControl,
) -> Result<DeltaKeyforms, Status> {
    fn merge<T: Clone>(
        source: &[T],
        inserted: Vec<T>,
        slots: &[Option<usize>],
        control: &ConversionControl,
    ) -> Result<Vec<T>, Status> {
        let mut inserted = inserted.into_iter();
        let mut result = Vec::with_capacity(slots.len());
        for slot in slots {
            control.checkpoint()?;
            result.push(match *slot {
                Some(i) => source[i].clone(),
                None => inserted.next().expect("one generated form per new slot"),
            });
        }
        debug_assert!(inserted.next().is_none());
        Ok(result)
    }
    use DeltaKeyforms::*;
    Ok(match (source, inserted) {
        (Mesh(a), Mesh(b)) => Mesh(merge(a, b, old_slots, control)?),
        (Warp(a), Warp(b)) => Warp(merge(a, b, old_slots, control)?),
        (Rotation(a), Rotation(b)) => Rotation(merge(a, b, old_slots, control)?),
        (Part(a), Part(b)) => Part(merge(a, b, old_slots, control)?),
        (Glue(a), Glue(b)) => Glue(merge(a, b, old_slots, control)?),
        (Offscreen(a), Offscreen(b)) => Offscreen(merge(a, b, old_slots, control)?),
        _ => unreachable!("validated target kind is unchanged"),
    })
}

pub(super) fn remap_ids(source: &DeltaKeyforms, ids: &[BindingSample]) -> DeltaKeyforms {
    let mut result = source.clone();
    macro_rules! remap {
        ($forms:expr) => {
            for (f, s) in $forms.iter_mut().zip(ids) {
                f.sample_id = s.id.clone();
            }
        };
    }
    match &mut result {
        DeltaKeyforms::Mesh(f) => remap!(f),
        DeltaKeyforms::Warp(f) => remap!(f),
        DeltaKeyforms::Rotation(f) => remap!(f),
        DeltaKeyforms::Part(f) => remap!(f),
        DeltaKeyforms::Glue(f) => remap!(f),
        DeltaKeyforms::Offscreen(f) => remap!(f),
    }
    result
}
