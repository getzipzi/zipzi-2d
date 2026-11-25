//! Normalize the hierarchy SVGs into vector paths for the canvas.
use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    io::{BufWriter, Write},
    path::Path,
};
use usvg::tiny_skia_path::{Path as SvgPath, PathSegment, Point, Transform};

const ICON_DIR: &str = "assets/bone-icons";

fn main() -> Result<()> {
    println!("cargo:rerun-if-changed={ICON_DIR}");
    let mut assets = Vec::new();
    for entry in fs::read_dir(ICON_DIR)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "svg") {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .context("invalid SVG filename")?
                .to_owned();
            assets.push((name, path));
        }
    }
    assets.sort_by(|a, b| a.0.cmp(&b.0));
    let out = env::var_os("OUT_DIR").context("missing Cargo output directory")?;
    let mut output = BufWriter::new(fs::File::create(Path::new(&out).join("bone_icons.rs"))?);
    writeln!(output, "static ICONS: &[(&str, BoneIcon)] = &[")?;
    for (index, (name, path)) in assets.into_iter().enumerate() {
        writeln!(output, "({name:?}, BoneIcon {{ index: {index},")?;
        let asset = format!("/{ICON_DIR}/{name}.svg");
        writeln!(
            output,
            "svg: include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), {asset:?})),"
        )?;
        writeln!(output, "paths: &[")?;
        let count = write_icon(&path, &mut output)
            .with_context(|| format!("compiling {}", path.display()))?;
        ensure!(count > 0, "empty icon silhouette in {}", path.display());
        writeln!(output, "], }}),")?;
    }
    writeln!(output, "];")?;
    output.flush()?;
    Ok(())
}

fn write_icon(file: &Path, output: &mut impl Write) -> Result<usize> {
    let tree = usvg::Tree::from_data(&fs::read(file)?, &usvg::Options::default())?;
    // Center the SVG viewport on the joint and fit its longest side to 16 units.
    let size = tree.size();
    let scale = 16.0 / size.width().max(size.height());
    let center =
        Transform::from_translate(-size.width() / 2., -size.height() / 2.).post_scale(scale, scale);
    write_group(tree.root(), center, output)
}

fn write_group(group: &usvg::Group, center: Transform, output: &mut impl Write) -> Result<usize> {
    ensure!(
        group.clip_path().is_none() && group.mask().is_none() && group.filters().is_empty(),
        "canvas icons need vector contours without clipping, masks or filters"
    );
    let mut count = 0;
    for node in group.children() {
        match node {
            usvg::Node::Group(group) => count += write_group(group, center, output)?,
            usvg::Node::Path(path) if path.is_visible() => {
                let transform = path.abs_transform().post_concat(center);
                if let Some(fill) = path.fill() {
                    write_path(
                        output,
                        path.data(),
                        transform,
                        fill.rule() == usvg::FillRule::EvenOdd,
                    )?;
                    count += 1;
                }
                if let Some(stroke) = path.stroke()
                    && let Some(contour) = path.data().stroke(&stroke.to_tiny_skia(), 1.)
                {
                    write_path(output, &contour, transform, false)?;
                    count += 1;
                }
            }
            usvg::Node::Path(_) => {}
            _ => bail!("canvas icon artwork must be vector paths"),
        }
    }
    Ok(count)
}

fn write_path(
    output: &mut impl Write,
    contour: &SvgPath,
    transform: Transform,
    even_odd: bool,
) -> Result<()> {
    writeln!(output, "IconPath {{ even_odd: {even_odd}, commands: &[")?;
    let xy = |mut p: Point| {
        transform.map_point(&mut p);
        [p.x, p.y]
    };
    for segment in contour.segments() {
        match segment {
            PathSegment::MoveTo(p) => writeln!(output, "IconCommand::Move({:?}),", xy(p))?,
            PathSegment::LineTo(p) => writeln!(output, "IconCommand::Line({:?}),", xy(p))?,
            PathSegment::QuadTo(a, b) => {
                writeln!(output, "IconCommand::Quadratic({:?}, {:?}),", xy(a), xy(b))?
            }
            PathSegment::CubicTo(a, b, c) => writeln!(
                output,
                "IconCommand::Cubic({:?}, {:?}, {:?}),",
                xy(a),
                xy(b),
                xy(c)
            )?,
            PathSegment::Close => writeln!(output, "IconCommand::Close,")?,
        }
    }
    writeln!(output, "], }},")?;
    Ok(())
}
