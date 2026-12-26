//! Export all motions and shared texture payloads in one directory.
use std::{error::Error, path::PathBuf};
use zipzi_rust::{BuildOptions, Model};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let usage =
        "zipzi-bake MODEL.zipzi|MODEL.model3.json|SKELETON.json NEW_DIRECTORY [--namespace NAME]";
    let input = PathBuf::from(args.next().ok_or(usage)?).canonicalize()?;
    let output = PathBuf::from(args.next().ok_or(usage)?);
    let mut options = BuildOptions::default();
    if let Some(flag) = args.next() {
        if flag != "--namespace" {
            return Err(usage.into());
        }
        options.namespace = Some(args.next().ok_or(usage)?.into_string().map_err(|_| usage)?);
    }
    if args.next().is_some() {
        return Err(usage.into());
    }
    let temp = tempfile::tempdir()?;
    let model = if input.extension().is_some_and(|ext| ext == "zipzi") {
        Model::open(&input, temp.path())?
    } else if input.to_string_lossy().ends_with(".model3.json") {
        Model::import_model3(&input)?
    } else {
        Model::import_spine(&input)?
    };
    for diagnostic in model.diagnostics() {
        eprintln!(
            "{} {}: {}",
            diagnostic.code, diagnostic.asset_id, diagnostic.message
        );
    }
    let package = model.bake(&options)?;
    for issue in &package.report.hit_issues {
        eprintln!("{} {}", issue.code, issue.message);
    }
    package.publish(&output)?;
    let doc = model.document();
    let report = &package.report;
    println!(
        "{} model bytes, {} PNGs",
        package.bytes.len(),
        package.payloads.len()
    );
    println!("record       source  written");
    for (name, source, written) in [
        ("motions", doc.motion_order().len(), report.motions),
        (
            "expressions",
            doc.expression_order().len(),
            report.expressions,
        ),
        (
            "registrations",
            doc.motion_groups()
                .iter()
                .map(|g| g.entries.len())
                .sum::<usize>()
                + doc.motion_roots().len(),
            report.registrations,
        ),
        (
            "skins",
            doc.rig().map_or(0, |rig| rig.skins.len()),
            report.skins,
        ),
        ("meshes", doc.mesh_order().len(), report.meshes),
        (
            "textures",
            doc.asset_order().len(),
            package.source_textures.len(),
        ),
    ] {
        println!("{name:<13}{source:>6}{written:>9}");
    }
    println!(
        "Expression registrations: {}",
        report.expression_registrations
    );
    for id in &report.unused_assets {
        println!("Excluded asset {id} (unused by all meshes and sequences)");
    }
    Ok(())
}
