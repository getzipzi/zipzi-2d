//! Offline project compiler. Each output directory holds one motion and its textures.
use std::{error::Error, fs, path::PathBuf};
use zipzi_rust::Model;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let usage = "zipzi-bake MODEL.zipzi|SKELETON.json NEW_DIRECTORY [MOTION_ID_OR_NAME]";
    let input = PathBuf::from(args.next().ok_or(usage)?).canonicalize()?;
    let output = PathBuf::from(args.next().ok_or(usage)?);
    let motion = args
        .next()
        .map(|s| s.into_string().map_err(|_| usage))
        .transpose()?;
    if args.next().is_some() {
        return Err(usage.into());
    }
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let temp = tempfile::tempdir_in(parent)?;
    let model = if input.extension().is_some_and(|ext| ext == "zipzi") {
        Model::open(&input, temp.path())?
    } else {
        Model::import_spine(&input)?
    };
    let doc = model.document();
    let id = match motion.as_deref() {
        None => doc.motion_order().first().ok_or("No motions")?.as_str(),
        Some(id) if doc.motion(id).is_some() => id,
        Some(name) => {
            let mut matches = doc
                .motion_order()
                .iter()
                .filter(|id| doc.motion(id).is_some_and(|m| m.name == name));
            let id = matches.next().ok_or("Unknown motion")?;
            if matches.next().is_some() {
                return Err("Ambiguous name, use a motion ID".into());
            }
            id.as_str()
        }
    };
    let clip = model.compile_rig(id)?;
    let bytes = clip.to_bytes()?;
    let dir = temp.path().join("export");
    fs::create_dir(&dir)?;
    for (index, id) in clip.texture_ids().iter().enumerate() {
        let asset = doc.asset(id).ok_or("Missing texture asset")?;
        let image = model.resources().read_asset(asset)?;
        fs::write(dir.join(format!("{index}.png")), image.bytes)?;
    }
    fs::write(dir.join("clip.zzr"), &bytes)?;
    // Reserve the name only once the entire export has succeeded.
    fs::create_dir(&output)?;
    for entry in fs::read_dir(&dir)? {
        let file = entry?;
        fs::rename(file.path(), output.join(file.file_name()))?;
    }
    println!(
        "{} bytes, {} bones, {} textures, {} s",
        bytes.len(),
        clip.bones().len(),
        clip.texture_ids().len(),
        clip.duration()
    );
    Ok(())
}
