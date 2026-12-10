//! Encode editable Spine data from a frozen native document.
mod animation;
mod constraints;
mod geometry;
mod inspect;
mod workspace;

pub use workspace::{estimate_workspace, preflight_workspace};

use geometry::Layout;
use icu_normalizer::ComposingNormalizer;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use zipzi_core::{
    skeleton::*,
    state::{AssetContent, DocumentState},
    BlendMode, DrawableFrame, Status,
};

#[derive(Clone, Debug)]
pub struct SpineIssue {
    pub code: &'static str,
    pub object_id: String,
    pub message: String,
    pub suggestion: &'static str,
}
impl SpineIssue {
    pub fn status(issues: &[Self]) -> Status {
        Status::error(
            "SPINE_NOT_REPRESENTABLE",
            issues
                .iter()
                .map(|issue| {
                    format!(
                        "{} · {} ({}). {}",
                        issue.code, issue.message, issue.object_id, issue.suggestion
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }
}

#[derive(Debug)]
pub struct SpineExport {
    pub format: &'static str,
    pub skeleton: String,
    pub atlas: String,
    /// Image filenames relative to the output directory and their source asset IDs.
    pub images: BTreeMap<String, String>,
    pub playback: Vec<Value>,
}

const TEXTURE_STEM_CHARS: usize = 64;
const TEXTURE_STEM_BYTES: usize = 120;

fn sanitize_texture_stem(raw: &str) -> Option<String> {
    // Strip any imported directory prefix and image extension (e.g. "images/hair.png")
    // so Spine export -> import -> export stays idempotent without discarding layer
    // names that happen to contain slashes (e.g. "Hair / Front").
    let has_image_ext = raw
        .rsplit(['/', '\\'])
        .next()
        .and_then(|base| base.rsplit_once('.'))
        .is_some_and(|(prefix, ext)| {
            !prefix.is_empty()
                && matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tga"
                )
        });
    let stem = if has_image_ext {
        let basename = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
        basename
            .rsplit_once('.')
            .map_or(basename, |(prefix, _)| prefix)
    } else {
        raw
    };
    let mut cleaned = String::new();
    let mut last_replaced = false;
    let normalized = ComposingNormalizer::new_nfc().normalize(stem);
    for ch in normalized.chars().take(TEXTURE_STEM_CHARS) {
        let safe = if ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.') {
            last_replaced = false;
            ch
        } else {
            if last_replaced {
                continue;
            }
            last_replaced = true;
            '_'
        };
        if cleaned.len() + safe.len_utf8() > TEXTURE_STEM_BYTES {
            break;
        }
        cleaned.push(safe);
    }
    let trimmed = cleaned.trim_matches(['.', '_', '-']);
    if trimmed.is_empty() {
        return None;
    }
    let head = trimmed.split('.').next().unwrap_or(trimmed);
    let reserved = matches!(
        head.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    Some(if reserved {
        format!("tex_{trimmed}")
    } else {
        trimmed.to_owned()
    })
}

fn texture_page_path(
    asset_id: &str,
    asset_name: &str,
    mesh_name: &str,
    repeat: bool,
    both_wrap_modes: bool,
    used: &mut HashSet<String>,
) -> String {
    let stem = sanitize_texture_stem(asset_name)
        .or_else(|| sanitize_texture_stem(mesh_name))
        .unwrap_or_else(|| "tex".into());
    let wrap = match (both_wrap_modes, repeat) {
        (true, true) => "-repeat",
        (true, false) => "-clamp",
        _ => "",
    };
    let mut reserve = |suffix: &str| {
        // Imported page names go through the same limits. Keep the entire
        // wrap/collision suffix inside both limits on the first export.
        let char_limit = stem
            .char_indices()
            .nth(TEXTURE_STEM_CHARS - suffix.len())
            .map_or(stem.len(), |(offset, _)| offset);
        let end = stem.floor_char_boundary(char_limit.min(TEXTURE_STEM_BYTES - suffix.len()));
        let name = format!("{}{suffix}", stem[..end].trim_end_matches(['.', '_', '-']));
        let folded = unicase::UniCase::new(&name).to_folded_case();
        used.insert(
            ComposingNormalizer::new_nfc()
                .normalize(&folded)
                .into_owned(),
        )
        .then_some(name)
    };
    if let Some(name) = reserve(wrap) {
        return name;
    }
    let short: String = asset_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect();
    let short = if short.is_empty() { "dup" } else { &short };
    let suffix = format!("{wrap}-{short}");
    if let Some(name) = reserve(&suffix) {
        return name;
    }
    let mut ordinal = 2usize;
    loop {
        if let Some(name) = reserve(&format!("{suffix}-{ordinal}")) {
            return name;
        }
        ordinal += 1;
    }
}

fn problem(id: &str, message: &str) -> Status {
    Status::error("SPINE_NOT_REPRESENTABLE", format!("{id}: {message}"))
}
fn color(values: [f32; 4], id: &str) -> Result<String, Status> {
    let mut hex = String::new();
    for v in values {
        if !(0.0..=1.0).contains(&v) {
            return Err(problem(id, "RGBA outside the Spine color range"));
        }
        hex.push_str(&format!("{:02x}", (v * 255.).round() as u8));
    }
    Ok(hex)
}
fn color_rgb(values: [f32; 3], id: &str) -> Result<String, Status> {
    let mut hex = String::new();
    for v in values {
        if !(0.0..=1.0).contains(&v) {
            return Err(problem(id, "RGB outside the Spine color range"));
        }
        hex.push_str(&format!("{:02x}", (v * 255.).round() as u8));
    }
    Ok(hex)
}
fn blend(mesh: &zipzi_core::Mesh) -> Option<&'static str> {
    Some(match (mesh.blend_mode, mesh.raw_blend_mode) {
        (_, Some(crate::SCREEN_BLEND)) => "screen",
        (_, Some(_)) => return None,
        (BlendMode::Normal, None) => "normal",
        (BlendMode::Additive, None) => "additive",
        (BlendMode::Multiplicative, None) => "multiply",
    })
}
fn placeholder<'a>(slot: &'a Slot, id: &str) -> &'a str {
    &slot.placeholders.iter().find(|p| p.id == id).unwrap().name
}

struct Mapping<'a> {
    doc: &'a DocumentState,
    slots: HashMap<String, String>,
    setup: Vec<String>,
    layouts: HashMap<String, Layout>,
    /// Every skin/slot/key that can instantiate each attachment.
    destinations: HashMap<String, Vec<(String, String, String)>>,
    frame: DrawableFrame,
}

impl Mapping<'_> {
    fn order(&self, key: Option<&DrawOrderKey>) -> Result<Vec<String>, Status> {
        use zipzi_core::evaluation::DrawingMember::*;
        let mut frame = self.frame.clone();
        if let Some(key) = key {
            for (i, id) in self.doc.slot_order().iter().enumerate() {
                if let Some(&order) = key.values.get(id) {
                    frame.slot_draw_orders[i] = order;
                }
            }
            frame.mesh_draw_orders = frame
                .drawables
                .iter_mut()
                .map(|d| {
                    let order = key.mesh_values.get(&d.id).copied();
                    if let Some(o) = order {
                        d.draw_order = o;
                    }
                    order
                })
                .collect();
        }
        let prepared = self.doc.prepared_evaluation().map_err(Clone::clone)?;
        let mut order = Vec::new();
        let mut stack = vec![Group { part: 0, group: 0 }];
        while let Some(member) = stack.pop() {
            match member {
                Group { group, .. } => stack.extend(
                    prepared
                        .drawing_members(group, &frame)
                        .into_iter()
                        .map(|p| p.0),
                ),
                Mesh(i) => order.push(frame.drawables[i].id.clone()),
                Slot(i) => order.push(self.doc.slot_order()[i].clone()),
            }
        }
        Ok(order)
    }
}

pub fn build(doc: &DocumentState) -> Result<SpineExport, Status> {
    plan(doc).map_err(|issues| SpineIssue::status(&issues))
}

/// Validate every native dependency before resolving pixels or publishing.
pub fn plan(doc: &DocumentState) -> Result<SpineExport, Vec<SpineIssue>> {
    plan_with_control(doc, || true).expect("unrestricted Spine preparation")
}

/// Prepare reusable Spine data and diagnostics. Cancellation is separate from a format issue.
pub fn plan_with_control(
    doc: &DocumentState,
    keep_running: impl Fn() -> bool,
) -> Result<Result<SpineExport, Vec<SpineIssue>>, Status> {
    let check = || {
        if keep_running() {
            Ok(())
        } else {
            Err(Status::error("CANCELLED", "Spine preparation cancelled"))
        }
    };
    check()?;
    let mut issues = inspect::collect(doc, &check)?;
    let mut layouts = HashMap::new();
    for id in doc.mesh_order() {
        check()?;
        match Layout::new(doc.mesh(id).unwrap()) {
            Ok(layout) => {
                layouts.insert(id.clone(), layout);
            }
            Err(err) => issues.push(SpineIssue::encoding(id, err)),
        }
    }
    check()?;
    // A missing image or vertex mapping makes attachment encoding impossible.
    // Other scene blockers still permit checking all clips for encoding errors.
    if layouts.len() != doc.mesh_order().len()
        || issues.iter().any(|i| i.code == "SPINE_MISSING_IMAGE")
    {
        return Ok(Err(issues));
    }
    let result = encode(doc, layouts, &mut issues, &check);
    check()?;
    Ok(match result {
        Ok(package) if issues.is_empty() => Ok(package),
        Ok(_) => Err(issues),
        Err(e) => {
            issues.push(SpineIssue::encoding(doc.id(), e));
            Err(issues)
        }
    })
}

impl SpineIssue {
    fn encoding(fallback: &str, status: Status) -> Self {
        let (id, detail) = status
            .message
            .split_once(": ")
            .unwrap_or((fallback, &status.message));
        Self {
            code: "SPINE_ENCODING",
            object_id: id.into(),
            message: detail.into(),
            suggestion: "Adjust the indicated geometry or timeline and export again.",
        }
    }
}

fn encode(
    doc: &DocumentState,
    layouts: HashMap<String, Layout>,
    issues: &mut Vec<SpineIssue>,
    check: &impl Fn() -> Result<(), Status>,
) -> Result<SpineExport, Status> {
    let empty = Skeleton::default();
    let rig = doc.rig().unwrap_or(&empty);
    let roots: Vec<_> = rig.bones.iter().filter(|b| b.parent_id.is_none()).collect();
    let model_space = doc.mesh_order().iter().any(|id| {
        let mesh = doc.mesh(id).unwrap();
        doc.slot_member(id).is_none() && mesh.parent_id.is_none() && mesh.skinning.is_none()
    });
    let synthetic = roots.len() != 1
        || model_space
        || roots
            .first()
            .is_some_and(|b| rig.skin_required.contains(&b.id));
    let root = if synthetic {
        format!("root-{}", doc.id())
    } else {
        roots[0].name.clone()
    };
    let mut bones = Vec::new();
    if synthetic {
        bones.push(json!({"name":root}));
    }
    let mut indices = HashMap::new();
    if let Some(prepared) = doc.prepared_rig().map_err(Clone::clone)? {
        for &i in prepared.bone_tree().preorder() {
            check()?;
            let b = &rig.bones[i];
            if synthetic && b.name == root {
                return Err(problem(&b.id, "Bone name conflicts with the export root"));
            }
            let p = b.setup;
            let inherit = match b.inherit {
                Inherit::Normal => "normal",
                Inherit::OnlyTranslation => "onlyTranslation",
                Inherit::NoScale => "noScale",
                Inherit::NoRotationOrReflection => "noRotationOrReflection",
                Inherit::NoScaleOrReflection => "noScaleOrReflection",
            };
            let mut v = json!({"name":b.name,"length":b.length,"x":p.x,"y":p.y,"rotation":p.rotation,"scaleX":p.scale_x,"scaleY":p.scale_y,"shearX":p.shear_x,"shearY":p.shear_y,"inherit":inherit,"skin":rig.skin_required.contains(&b.id)});
            if let Some(parent) = b
                .parent_id
                .as_deref()
                .map(|id| doc.bone(id).unwrap().name.as_str())
                .or(synthetic.then_some(&root))
            {
                v["parent"] = json!(parent);
            }
            indices.insert(b.id.clone(), bones.len());
            bones.push(v);
        }
    }
    let mut frame = DrawableFrame::default();
    let status = zipzi_core::evaluation::evaluate_frame_including_hidden(
        doc,
        &Default::default(),
        &mut frame,
    );
    if !status.is_ok() {
        return Err(status);
    }
    let mut map = Mapping {
        doc,
        frame,
        slots: HashMap::new(),
        setup: Vec::new(),
        destinations: HashMap::new(),
        layouts,
    };
    map.setup = map.order(None)?;
    let dark_animated_slots: HashSet<&str> = doc
        .motion_order()
        .iter()
        .filter_map(|id| doc.motion(id)?.skeletal.as_ref())
        .flat_map(|s| &s.channels.scalars)
        .filter(|t| {
            matches!(
                t.channel,
                zipzi_core::skeleton::Channel::SlotDarkRed
                    | zipzi_core::skeleton::Channel::SlotDarkGreen
                    | zipzi_core::skeleton::Channel::SlotDarkBlue
            )
        })
        .map(|t| t.target.as_str())
        .collect();
    let mut slot_defs = HashMap::new();
    for s in &rig.slots {
        check()?;
        let mode = s
            .members
            .iter()
            .filter_map(|m| doc.mesh(m.target_id()))
            .filter_map(blend)
            .next()
            .unwrap_or("normal");
        let mut v = json!({"name":s.name,"bone":doc.bone(&s.bone_id).unwrap().name,"color":color(s.color,&s.id)?,"blend":mode});
        if let Some(dark) = s
            .dark_color
            .or_else(|| dark_animated_slots.contains(s.id.as_str()).then_some([0.; 3]))
        {
            v["dark"] = json!(color_rgb(dark, &s.id)?);
        }
        if let Some(id) = &s.setup_placeholder_id {
            v["attachment"] = json!(placeholder(s, id));
        }
        map.slots.insert(s.id.clone(), s.name.clone());
        slot_defs.insert(s.id.clone(), v);
    }
    let mut wrap_modes: HashMap<&str, (bool, bool)> = HashMap::new();
    for id in doc.mesh_order() {
        let m = doc.mesh(id).unwrap();
        let asset_id = m.texture_asset_id.resolved_id().unwrap();
        let entry = wrap_modes.entry(asset_id).or_default();
        if m.texture_repeat.unwrap_or(true) {
            entry.0 = true;
        } else {
            entry.1 = true;
        }
    }
    let mut attachments = HashMap::new();
    let mut page_paths: HashMap<(&str, bool), String> = HashMap::new();
    let mut used_paths: HashSet<String> = HashSet::new();
    let mut pages = BTreeMap::new();
    let mut skins = BTreeMap::new();
    for id in doc.mesh_order() {
        check()?;
        let m = doc.mesh(id).unwrap();
        let asset_id = m.texture_asset_id.resolved_id().unwrap();
        let repeat = m.texture_repeat.unwrap_or(true);
        let asset = doc.asset(asset_id).unwrap();
        let path = page_paths
            .entry((asset_id, repeat))
            .or_insert_with(|| {
                let both_wrap_modes = wrap_modes[asset_id] == (true, true);
                let path = texture_page_path(
                    asset_id,
                    &asset.name,
                    &m.name,
                    repeat,
                    both_wrap_modes,
                    &mut used_paths,
                );
                pages.insert(path.clone(), (asset_id, repeat));
                path
            })
            .clone();
        let layout = &map.layouts[id];
        let AssetContent::Image { width, height, .. } = asset.content else {
            return Err(problem(asset_id, "Missing image"));
        };
        let v = layout.attachment(m, &path, [width, height], &indices)?;
        if doc.slot_member(id).is_none() {
            let name = if m.name.is_empty() {
                format!("mesh-{id}")
            } else {
                m.name.clone()
            };
            let owner = doc
                .hierarchy_order()
                .mesh_bone_owners
                .get(id)
                .filter(|owner| m.skinning.is_some() && !rig.skin_required.contains(owner));
            let bone = doc
                .bone(m.parent())
                .or_else(|| owner.and_then(|id| doc.bone(id)))
                .map_or(root.as_str(), |b| b.name.as_str());
            slot_defs.insert(
                id.clone(),
                json!({"name":name,"bone":bone,"attachment":name,"blend":blend(m)}),
            );
            map.slots.insert(id.clone(), name.clone());
            skins
                .entry("default".to_owned())
                .or_insert_with(|| json!({"name":"default","attachments":{}}))["attachments"]
                [&name][&name] = v.clone();
            map.destinations
                .insert(id.clone(), vec![("default".into(), name.clone(), name)]);
        }
        attachments.insert(id.clone(), v);
    }
    for skin in &rig.skins {
        check()?;
        let name = if rig.default_skin_id.as_ref() == Some(&skin.id) {
            "default"
        } else {
            &skin.name
        };
        let v = skins
            .entry(name.into())
            .or_insert_with(|| json!({"name":name,"attachments":{}}));
        if let Some(ids) = rig.skin_bones.get(&skin.id) {
            v["bones"] = json!(ids
                .iter()
                .map(|id| &doc.bone(id).unwrap().name)
                .collect::<Vec<_>>());
        }
        if let Some(ids) = rig.skin_constraints.get(&skin.id) {
            for id in ids {
                let c = doc.skeletal_constraint(id).unwrap();
                let key = constraints::kind(&c.kind);
                if v[key].is_null() {
                    v[key] = json!([]);
                }
                v[key].as_array_mut().unwrap().push(json!(c.name));
            }
        }
        for e in &skin.entries {
            let s = doc.slot(&e.slot_id).unwrap();
            let key = placeholder(s, &e.placeholder_id);
            let (_, member) = doc.slot_member(&e.target_id).unwrap();
            let mut a = match member {
                SlotMember::Mesh { mesh_id, .. } => attachments[mesh_id].clone(),
                SlotMember::Control { shape, .. } => geometry::control(shape, &indices, doc),
            };
            a["name"] = json!(member.name());
            v["attachments"][&s.name][key] = a;
            map.destinations
                .entry(e.target_id.clone())
                .or_default()
                .push((name.into(), s.name.clone(), key.into()));
        }
    }
    let slots = map
        .setup
        .iter()
        .map(|id| &slot_defs[id])
        .collect::<Vec<_>>();
    let default = skins.remove("default");
    let skins: Vec<_> = default.into_iter().chain(skins.into_values()).collect();
    let legacy = rig.constraints.iter().any(|c| c.legacy_spine_42);
    let (version, format) = if legacy {
        ("4.2.43", "spine-4.2")
    } else {
        ("4.3.26", "spine-4.3")
    };
    let mut data = json!({"skeleton":{"spine":version,"images":"images/"},"bones":bones,"slots":slots,"skins":skins});
    let properties = constraints::encode(doc, &mut data)?;
    check()?;
    let playback = animation::encode(&map, &mut data, issues, check)?;
    check()?;
    let skeleton = if legacy {
        constraints::encode_legacy_42(rig, data)?
    } else {
        crate::properties::encode(data, properties)?
    };
    let mut atlas = String::new();
    let mut images = BTreeMap::new();
    for (path, (id, repeat)) in pages {
        check()?;
        let AssetContent::Image { width, height, .. } = doc.asset(id).unwrap().content else {
            return Err(problem(id, "Missing image"));
        };
        let filename = format!("images/{path}.png");
        if !atlas.is_empty() {
            atlas.push('\n');
        }
        let wrap = if repeat { "xy" } else { "none" };
        atlas.push_str(&format!("{filename}\nsize: {width},{height}\nfilter: Linear,Linear\nrepeat: {wrap}\npma: false\n{path}\nbounds: 0,0,{width},{height}\n"));
        images.insert(filename, id.to_owned());
    }
    Ok(SpineExport {
        format,
        skeleton,
        atlas,
        images,
        playback,
    })
}

#[cfg(test)]
mod texture_name_tests {
    use super::{sanitize_texture_stem, texture_page_path};
    use std::collections::HashSet;

    #[test]
    fn sanitizes_readable_imported_and_reserved_names() {
        assert_eq!(sanitize_texture_stem("leg_L"), Some("leg_L".into()));
        assert_eq!(sanitize_texture_stem("images/hair.png"), Some("hair".into()));
        assert_eq!(sanitize_texture_stem("sub\\Body.PNG"), Some("Body".into()));
        assert_eq!(
            sanitize_texture_stem("Hair / Front (L)"),
            Some("Hair_Front_L".into())
        );
        assert_eq!(sanitize_texture_stem("../CON"), Some("tex_CON".into()));
        assert_eq!(sanitize_texture_stem("前发.png"), Some("前发".into()));
        assert_eq!(sanitize_texture_stem("CON"), Some("tex_CON".into()));
        assert_eq!(sanitize_texture_stem("con.1.png"), Some("tex_con.1".into()));
        assert_eq!(sanitize_texture_stem("///...***"), None);
    }

    #[test]
    fn deduplicates_case_collisions_fallbacks_and_mixed_wrap_modes() {
        let mut used = HashSet::new();
        assert_eq!(
            texture_page_path("11111111-aaaa", "leg_L.png", "m", false, false, &mut used),
            "leg_L"
        );
        assert_eq!(
            texture_page_path("22222222-bbbb", "LEG_L", "m", false, false, &mut used),
            "LEG_L-22222222"
        );
        assert_eq!(
            texture_page_path("33333333-cccc", "", "arm_R", false, false, &mut used),
            "arm_R"
        );
        assert_eq!(
            texture_page_path("44444444-dddd", "***", "???", false, false, &mut used),
            "tex"
        );
        assert_eq!(
            texture_page_path("55555555-eeee", "tile.png", "m", true, true, &mut used),
            "tile-repeat"
        );
        assert_eq!(
            texture_page_path("55555555-eeee", "tile.png", "m", false, true, &mut used),
            "tile-clamp"
        );
    }

    #[test]
    fn limits_include_wrap_and_numbered_collision_suffixes() {
        let mut used = HashSet::new();
        for suffix in ["-repeat", "-repeat-12345678", "-repeat-12345678-2"] {
            let name = texture_page_path(
                "12345678-abcd",
                &"界".repeat(40),
                "m",
                true,
                true,
                &mut used,
            );
            assert!(name.ends_with(suffix));
            assert!(name.len() <= super::TEXTURE_STEM_BYTES);
            assert_eq!(
                sanitize_texture_stem(&format!("{name}.png")).as_ref(),
                Some(&name)
            );
        }
        for (label, expected) in [("Straße", "Straße"), ("STRASSE", "STRASSE-12345678")] {
            assert_eq!(
                texture_page_path("12345678-abcd", label, "m", false, false, &mut used),
                expected
            );
        }
    }
}
