//! The hierarchy embeds the SVGs. The canvas caches vector meshes at the displayed size.
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::{simplify::SimplifyShape, single::SingleFloatOverlay},
    mesh::{
        outline::offset::OutlineOffset,
        style::{LineJoin, OutlineStyle},
    },
};
use lyon::{
    math::point,
    path::{Path, PathEvent, iterator::PathIterator},
    tessellation::{BuffersBuilder, FillOptions, FillTessellator, FillVertex, VertexBuffers},
};
use std::{
    cell::{OnceCell, RefCell},
    collections::VecDeque,
    fmt::Write as _,
    rc::Rc,
};

pub(crate) type IconTriangle = [[f32; 2]; 3];
pub const ARTWORK_SIZE: f32 = 16.;
pub const MASK_SIZE: f32 = 20.;
type Contour = Vec<[f64; 2]>;
type Contours = Vec<Contour>;
type Shapes = Vec<Contours>;

pub struct BoneIcon {
    index: usize,
    svg: &'static [u8],
    paths: &'static [IconPath],
}

struct IconPath {
    even_odd: bool,
    commands: &'static [IconCommand],
}

enum IconCommand {
    Move([f32; 2]),
    Line([f32; 2]),
    Quadratic([f32; 2], [f32; 2]),
    Cubic([f32; 2], [f32; 2], [f32; 2]),
    Close,
}

pub struct IconMesh {
    pub(crate) fill: Vec<IconTriangle>,
    pub(crate) face: Vec<IconTriangle>,
    pub(crate) outline: Vec<IconTriangle>,
    masks: OnceCell<IconMasks>,
}

pub struct IconMasks {
    pub fill: Box<[u8]>,
    pub outline: Box<[u8]>,
}

impl IconMesh {
    /// The two masks share padded bounds so the outline and fill snap together.
    pub fn svg_masks(&self) -> &IconMasks {
        self.masks.get_or_init(|| IconMasks {
            fill: svg_mask(&self.fill),
            outline: svg_mask(&self.outline),
        })
    }
}

fn svg_mask(triangles: &[IconTriangle]) -> Box<[u8]> {
    let origin = -MASK_SIZE / 2.;
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{MASK_SIZE}" height="{MASK_SIZE}" viewBox="{origin} {origin} {MASK_SIZE} {MASK_SIZE}"><path fill-rule="evenodd" d=""#,
    );
    for &[[ax, ay], [bx, by], [cx, cy]] in triangles {
        write!(svg, "M{ax} {ay}L{bx} {by} {cx} {cy}Z").unwrap();
    }
    svg.push_str(r#""/></svg>"#);
    svg.into_bytes().into_boxed_slice()
}

thread_local! {
    static MESHES: RefCell<Vec<VecDeque<(i16, Rc<IconMesh>)>>> =
        RefCell::new((0..ICONS.len()).map(|_| VecDeque::new()).collect());
}

include!(concat!(env!("OUT_DIR"), "/bone_icons.rs"));

// 4.3.26 picker rows. The first two cells are the regular and zero-length bone.
// All subsequent names have also been checked by Spine's own JSON importer.
const ROWS: [&str; 9] = [
    "bone cross circle square triangle diamond ik",
    "romanI romanII romanIII romanIV romanV romanVI romanVII",
    "romanVIII romanIX romanX straightLine T chevron rotate",
    "arrows arrowLeftRight arrowUpDown arrowLeft arrowRight arrowUp arrowDown",
    "arrowsB sword shield gun muzzleFlash crosshair fire",
    "eye mouth speechBubble handLeft handRight footLeft footRight",
    "gear particles diamondB spiral star asterisk warning",
    "batwing wing pencil suiteClubs suiteDiamonds suiteHearts suiteSpades",
    "flower bowtie tophat shoe drop leaf lightning",
];

pub fn names() -> impl Iterator<Item = &'static str> {
    ROWS.iter().flat_map(|row| row.split_whitespace())
}

pub fn get(name: &str) -> Option<&'static BoneIcon> {
    let index = ICONS.binary_search_by_key(&name, |(key, _)| *key).ok()?;
    Some(&ICONS[index].1)
}

impl BoneIcon {
    pub fn svg(&self) -> &'static [u8] {
        self.svg
    }

    /// `scale` is the number of logical pixels per unit of the 16-unit artwork.
    pub fn mesh(&self, scale: f32) -> Option<Rc<IconMesh>> {
        if !scale.is_finite() || scale <= 0. {
            return None;
        }
        // Reuse geometry across pans and nearby zoom levels. At 32 steps per
        // octave the rendered outline width varies by at most about 1.1%.
        let key = (scale.log2() * 32.).round() as i16;
        MESHES.with_borrow_mut(|cache| {
            let meshes = &mut cache[self.index];
            let mesh = if let Some(index) = meshes.iter().position(|(size, _)| *size == key) {
                meshes.remove(index).unwrap().1
            } else {
                let scale = 2f64.powf(f64::from(key) / 32.);
                Rc::new(self.build_mesh(scale).ok()?)
            };
            if meshes.len() == 6 {
                meshes.pop_front();
            }
            meshes.push_back((key, mesh.clone()));
            Some(mesh)
        })
    }

    fn build_mesh(&self, scale: f64) -> Result<IconMesh, lyon::tessellation::TessellationError> {
        // Limit the flatness error in logical screen pixels.
        let tolerance = (0.045 / scale).clamp(0.00005, 0.15) as f32;
        let mut silhouette = Shapes::new();
        for path in self.paths {
            let contours = path.contours(tolerance);
            let rule = if path.even_odd {
                FillRule::EvenOdd
            } else {
                FillRule::NonZero
            };
            let shape = contours.simplify_shape(rule);
            silhouette = if silhouette.is_empty() {
                shape
            } else {
                silhouette.overlay(&shape, OverlayRule::Union, FillRule::NonZero)
            };
        }
        let fill = triangulate(silhouette.iter().flatten())?;
        // The IK face and rim share vertices so fractional coverage meets at the inner edge.
        let face = if ICONS[self.index].0 == "ik" {
            triangulate(silhouette.iter().flat_map(|shape| shape.iter().skip(1)))?
        } else {
            Vec::new()
        };
        if matches!(ICONS[self.index].0, "ik" | "circle" | "square") {
            // The holes are the translucent dial face. Only the exterior casts an outline.
            for shape in &mut silhouette {
                shape.truncate(1);
            }
        }
        let width = f64::from(crate::canvas_overlay::BONE_OUTLINE_WIDTH) / scale;
        let style =
            OutlineStyle::new(width).line_join(LineJoin::Round(std::f64::consts::FRAC_PI_4));
        let grown = silhouette.outline(&style);
        let outline = grown.overlay(&silhouette, OverlayRule::Difference, FillRule::NonZero);
        Ok(IconMesh {
            fill,
            face,
            outline: triangulate(outline.iter().flatten())?,
            masks: OnceCell::new(),
        })
    }
}

impl IconPath {
    fn contours(&self, tolerance: f32) -> Contours {
        let mut path = Path::builder().with_svg();
        let xy = |[x, y]: [f32; 2]| point(x, y);
        for command in self.commands {
            match *command {
                IconCommand::Move(p) => {
                    path.move_to(xy(p));
                }
                IconCommand::Line(p) => {
                    path.line_to(xy(p));
                }
                IconCommand::Quadratic(a, b) => {
                    path.quadratic_bezier_to(xy(a), xy(b));
                }
                IconCommand::Cubic(a, b, c) => {
                    path.cubic_bezier_to(xy(a), xy(b), xy(c));
                }
                IconCommand::Close => path.close(),
            }
        }
        let mut contours: Contours = Vec::new();
        for event in path.build().iter().flattened(tolerance) {
            match event {
                PathEvent::Begin { at } => contours.push(vec![at.to_array().map(f64::from)]),
                PathEvent::Line { to, .. } => contours
                    .last_mut()
                    .unwrap()
                    .push(to.to_array().map(f64::from)),
                _ => {}
            }
        }
        contours
    }
}

fn triangulate<'a>(
    contours: impl Iterator<Item = &'a Contour>,
) -> Result<Vec<IconTriangle>, lyon::tessellation::TessellationError> {
    let mut path = Path::builder();
    for contour in contours {
        if let Some((&[x, y], rest)) = contour.split_first() {
            path.begin(point(x as f32, y as f32));
            for &[x, y] in rest {
                path.line_to(point(x as f32, y as f32));
            }
            path.end(true);
        }
    }
    let mut mesh: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
    FillTessellator::new().tessellate_path(
        &path.build(),
        &FillOptions::non_zero(),
        &mut BuffersBuilder::new(&mut mesh, |v: FillVertex<'_>| v.position().to_array()),
    )?;
    Ok(mesh
        .indices
        .chunks_exact(3)
        .map(|t| [t[0], t[1], t[2]].map(|index| mesh.vertices[index as usize]))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curved_glyph_mesh_gets_finer_as_it_grows() {
        let icon = get("eye").unwrap();
        let small = icon.mesh(1.).unwrap();
        let large = icon.mesh(32.).unwrap();
        assert!(large.fill.len() > small.fill.len());
        assert!(Rc::ptr_eq(&large, &icon.mesh(32.1).unwrap()));
    }

    #[test]
    fn every_picker_cell_has_distinct_tree_and_canvas_geometry() {
        let mut silhouettes = std::collections::HashSet::new();
        assert_eq!(ICONS.len(), 63);
        for name in names() {
            let icon = get(name).unwrap_or_else(|| panic!("missing picker icon {name}"));
            assert!(
                silhouettes.insert(icon.svg()),
                "duplicate picker icon {name}"
            );
            for scale in [0.25, 1., 16., 64.] {
                let mesh = icon
                    .mesh(scale)
                    .unwrap_or_else(|| panic!("{name} at scale {scale}"));
                assert!(!mesh.fill.is_empty(), "no canvas geometry for {name}");
                assert!(!mesh.outline.is_empty(), "no outline for {name}");
                for p in mesh.fill.iter().flatten().flatten() {
                    assert!(p.abs() <= 8.01, "{name} outside its logical bounds: {p}");
                }
            }
        }
        assert!(get("").is_none());
        assert!(get("unknown-future-icon").is_none());
    }
}
