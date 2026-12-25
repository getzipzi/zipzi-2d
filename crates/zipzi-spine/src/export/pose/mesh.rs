use super::*;
use zipzi_core::Vec2;

struct Influence {
    bone: usize,
    local: [f64; 2],
    weight: f64,
}
struct Image {
    asset: String,
    uvs: Vec<Vec2>,
    name: String,
}
#[derive(Clone, Copy, PartialEq)]
struct Tint {
    light: [f32; 4],
    dark: [f32; 3],
}
impl Tint {
    fn of(d: &Drawable) -> Self {
        // Apply the screen term at both ends of the Spine two-color ramp.
        let ramp = |i: usize, c: f32| (c + d.screen_color[i] * (1. - c)).clamp(0., 1.);
        let mut light = d.multiply_color;
        for (i, c) in light[..3].iter_mut().enumerate() {
            *c = ramp(i, *c);
        }
        light[3] = d.opacity.clamp(0., 1.);
        Self {
            light,
            dark: std::array::from_fn(|i| ramp(i, d.dark_color[i])),
        }
    }
}
pub(super) struct Binding {
    pub(super) name: String,
    id: String,
    index: usize,
    images: Vec<Image>,
    setup: Option<usize>,
    tint: Tint,
    // Bone indices include the export root at index zero.
    vertices: Vec<Vec<Influence>>,
}
impl Binding {
    pub(super) fn drawable<'a>(&self, f: &'a Frame) -> ResultOf<&'a Drawable> {
        f.geometry
            .drawables
            .get(self.index)
            .filter(|d| d.id == self.id)
            .ok_or_else(|| problem(&self.id, "Drawable order changed during sampling"))
    }
    fn selected(&self, d: &Drawable) -> ResultOf<Option<usize>> {
        if !d.enabled || !d.visible || d.opacity <= 0. {
            return Ok(None);
        }
        if !d.renderable {
            return Err(problem(&self.id, "Missing drawable texture"));
        }
        self.images
            .iter()
            .position(|image| image.asset == d.texture_asset_id && image.uvs.as_slice() == &*d.uvs)
            .map(Some)
            .ok_or_else(|| problem(&self.id, "Unmapped texture or UV change"))
    }
    fn key(&self, index: Option<usize>) -> Option<&str> {
        index.map(|i| self.images[i].name.as_str())
    }

    // The residual in model space must be converted to each influence's local
    // coordinates before Spine performs its weighted sum.
    fn offsets(&self, d: &Drawable, worlds: &[BoneWorld]) -> ResultOf<Option<(usize, Vec<f32>)>> {
        if d.positions.len() != self.vertices.len() {
            return Err(problem(&self.id, "Vertex count changed"));
        }
        let mut result = Vec::new();
        let mut first = 0;
        let mut offset = 0;
        for (vertex, p) in self.vertices.iter().zip(&d.positions) {
            let mut delta = [p.x as f64, p.y as f64];
            for inf in vertex {
                let q = if inf.bone == 0 {
                    inf.local
                } else {
                    worlds[inf.bone - 1].point(inf.local)
                };
                for i in 0..2 {
                    delta[i] -= q[i] * inf.weight;
                }
            }
            if delta[0].abs().max(delta[1].abs()) > 0.0005 {
                if result.is_empty() {
                    first = offset;
                }
                result.resize(offset - first, 0.);
                for inf in vertex {
                    let local = if inf.bone == 0 {
                        delta
                    } else {
                        worlds[inf.bone - 1].inverse_vector(delta).ok_or_else(|| {
                            problem(&self.id, "Singular bone during mesh deformation")
                        })?
                    };
                    result.extend(local.map(|v| v as f32));
                }
            }
            offset += vertex.len() * 2;
        }
        Ok((!result.is_empty()).then_some((first, result)))
    }
}

pub(super) fn build<'a>(
    doc: &'a DocumentState,
    setup: &Frame,
    indices: &HashMap<String, usize>,
    data: &mut Value,
    pages: &mut BTreeMap<String, (&'a str, bool)>,
    check: &impl Fn() -> Result<(), Status>,
) -> ResultOf<Vec<Binding>> {
    let mut names = HashSet::new();
    let mut paths = HashSet::new();
    let mut textures = HashMap::new();
    let mut skin = json!({"name":"default","attachments":{}});
    let mut slots = vec![];
    let mut result = vec![];
    let mut draws: Vec<_> = setup.geometry.drawables.iter().enumerate().collect();
    draws.sort_by_key(|(_, d)| d.render_order);
    for (index, d) in draws {
        check()?;
        let id = &d.id;
        let m = doc
            .mesh(id)
            .ok_or_else(|| problem(id, "Unknown drawable"))?;
        if !d.masks.is_empty() || d.inverted_mask {
            return Err(problem(id, "Texture masks require raster compositing"));
        }
        let mode = blend(m).ok_or_else(|| problem(id, "Unsupported blend mode"))?;
        let name = unique(&mut names, &m.name, "mesh");
        // A hidden setup attachment can have no render indices until selected.
        // Use authored topology for every frame, in the same order as bind vertices.
        let offsets: HashMap<_, _> = m
            .vertex_ids
            .iter()
            .copied()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        let triangles: Vec<_> = m.triangles.iter().flatten().map(|id| offsets[id]).collect();
        let mut vertices = Vec::new();
        let weights = m.skinning.as_deref().map(geometry::vertex_weights);
        let parent = indices.get(m.parent()).copied().unwrap_or(0);
        let mut raw = Vec::new();
        for (i, v) in m.vertex_ids.iter().enumerate() {
            if let Some(weights) = &weights {
                let influences = geometry::consolidate_vertex_influences(weights[v]);
                raw.push(json!(influences.len()));
                let mut group = vec![];
                for inf in influences {
                    let bone = *indices
                        .get(inf.bone_id)
                        .ok_or_else(|| problem(id, "Missing bind bone"))?;
                    raw.extend([
                        json!(bone),
                        json!(inf.local.x),
                        json!(inf.local.y),
                        json!(inf.weight),
                    ]);
                    group.push(Influence {
                        bone,
                        local: [inf.local.x as f64, inf.local.y as f64],
                        weight: inf.weight as f64,
                    });
                }
                vertices.push(group);
            } else {
                let point = d
                    .positions
                    .get(i)
                    .ok_or_else(|| problem(id, "Missing setup geometry"))?;
                let world = [point.x as f64, point.y as f64];
                let local = if parent == 0 {
                    world
                } else {
                    setup.worlds[parent - 1]
                        .inverse_point(world)
                        .ok_or_else(|| problem(id, "Singular setup bone"))?
                };
                raw.extend(local.map(|v| json!(v as f32)));
                vertices.push(vec![Influence {
                    bone: parent,
                    local,
                    weight: 1.,
                }]);
            }
        }
        let mut binding = Binding {
            id: id.clone(),
            index,
            name: name.clone(),
            images: vec![],
            setup: None,
            tint: Tint::of(d),
            vertices,
        };
        // The default pose can already include a nonzero Character deformation.
        // Shift bind coordinates by that residual so the setup image also matches.
        if weights.is_some() {
            if let Some((offset, deltas)) = binding.offsets(d, &setup.worlds)? {
                let mut n = 0;
                raw.clear();
                for group in &mut binding.vertices {
                    raw.push(json!(group.len()));
                    for inf in group {
                        if n >= offset && n - offset < deltas.len() {
                            inf.local[0] += deltas[n - offset] as f64;
                            inf.local[1] += deltas[n - offset + 1] as f64;
                        }
                        raw.extend([
                            json!(inf.bone),
                            json!(inf.local[0] as f32),
                            json!(inf.local[1] as f32),
                            json!(inf.weight as f32),
                        ]);
                        n += 2;
                    }
                }
            }
        }
        let repeat = m.texture_repeat.unwrap_or(true);
        let frames: Vec<(&str, &[Vec2])> = if let Some(seq) = &m.sequence {
            seq.frames
                .iter()
                .map(|f| (f.asset.as_str(), f.uvs.as_slice()))
                .collect()
        } else {
            vec![(m.texture_asset_id.as_str(), &m.uvs)]
        };
        for (n, (asset_id, uv)) in frames.into_iter().enumerate() {
            let asset = doc
                .asset(asset_id)
                .ok_or_else(|| problem(id, "Missing image asset"))?;
            let AssetContent::Image { width, height, .. } = asset.content else {
                return Err(problem(id, "Invalid image asset"));
            };
            let path = textures.entry((asset_id, repeat)).or_insert_with(|| {
                let path =
                    texture_page_path(asset_id, &asset.name, &m.name, repeat, false, &mut paths);
                pages.insert(path.clone(), (asset_id, repeat));
                path
            });
            let key = format!("frame_{n}");
            let uvs: Vec<_> = uv.iter().flat_map(|v| [v.x, v.y]).collect();
            // The indexed triangles already encode all holes and disjoint islands.
            // No single editable hull can describe them.
            skin["attachments"][&name][&key] = json!({"type":"mesh","path":path,"width":width,"height":height,"uvs":uvs,"vertices":raw,"triangles":triangles});
            binding.images.push(Image {
                asset: asset_id.to_owned(),
                uvs: uv.to_vec(),
                name: key,
            });
        }
        binding.setup = binding.selected(d)?;
        // An absent attachment is already invisible. Do not encode the
        // evaluator's hidden-state opacity as an interpolated slot fade.
        if binding.setup.is_none() {
            binding.tint.light[3] = 1.;
        }
        let mut slot = json!({"name":name,"bone":data["bones"][parent]["name"],"color":color(binding.tint.light,id)?,"blend":mode});
        if let Some(key) = binding.key(binding.setup) {
            slot["attachment"] = json!(key);
        }
        if binding.tint.dark != [0.; 3] || d.screen_color[..3] != [0.; 3] {
            slot["dark"] = json!(color_rgb(binding.tint.dark, id)?);
        }
        slots.push(slot);
        result.push(binding);
    }
    data["slots"] = Value::Array(slots);
    data["skins"] = json!([skin]);
    Ok(result)
}

#[derive(Default)]
pub(super) struct Timeline {
    selection: Vec<Option<usize>>,
    tint: Vec<Tint>,
    offsets: Vec<Option<(usize, Vec<f32>)>>,
}
impl Timeline {
    pub(super) fn push(&mut self, b: &Binding, d: &Drawable, worlds: &[BoneWorld]) -> ResultOf<()> {
        let selected = b.selected(d)?;
        self.selection.push(selected);
        let mut tint = Tint::of(d);
        if selected.is_none() {
            tint = self.tint.last().copied().unwrap_or(b.tint);
        }
        self.tint.push(tint);
        self.offsets.push(if selected.is_some() {
            b.offsets(d, worlds)?
        } else {
            None
        });
        Ok(())
    }
    pub(super) fn write(self, out: &mut Value, b: &Binding, times: &[f32]) -> ResultOf<()> {
        if self.selection.iter().any(|s| *s != b.setup) {
            let keys: Vec<_> = self
                .selection
                .iter()
                .enumerate()
                .filter(|(i, s)| *i == 0 || **s != self.selection[i - 1])
                .map(|(i, s)| json!({"time":times[i],"name":b.key(*s)}))
                .collect();
            out["slots"][&b.name]["attachment"] = Value::Array(keys);
        }
        if self.tint.iter().any(|t| *t != b.tint) {
            let two = b.tint.dark != [0.; 3] || self.tint.iter().any(|t| t.dark != [0.; 3]);
            let mut keys = vec![];
            for (i, t) in self.tint.iter().enumerate() {
                let switch = self
                    .selection
                    .get(i + 1)
                    .is_some_and(|next| *next != self.selection[i]);
                if !switch && i > 0 && *t == self.tint[i - 1] && self.tint.get(i + 1) == Some(t) {
                    continue;
                }
                let light = color(t.light, &b.id)?;
                let mut key = if two {
                    json!({"time":times[i],"light":light,"dark":color_rgb(t.dark,&b.id)?})
                } else {
                    json!({"time":times[i],"color":light})
                };
                if switch {
                    key["curve"] = json!("stepped");
                }
                keys.push(key);
            }
            out["slots"][&b.name][if two { "rgba2" } else { "rgba" }] = Value::Array(keys);
        }
        for (frame, image) in b.images.iter().enumerate() {
            if !self
                .offsets
                .iter()
                .enumerate()
                .any(|(i, v)| v.is_some() && self.selection[i] == Some(frame))
            {
                continue;
            }
            let mut keys = vec![];
            for (i, v) in self.offsets.iter().enumerate() {
                if self.selection[i] != Some(frame) {
                    continue;
                }
                keys.push(match v {
                    Some((offset, vertices)) => {
                        json!({"time":times[i],"offset":offset,"vertices":vertices})
                    }
                    None => json!({"time":times[i]}),
                });
            }
            out["attachments"]["default"][&b.name][&image.name]["deform"] = Value::Array(keys);
        }
        Ok(())
    }
}
