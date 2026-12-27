//! Encode editable Spine data from a frozen native document.
mod animation;
mod bake;
pub use bake::bake_workspace;
mod constraints;
mod geometry;
mod inspect;
mod pose;
mod preflight;
pub use preflight::report;
mod workspace;

pub use workspace::{
    encoding_workspace, estimate_workspace, inspection_workspace, preflight_workspace,
    preflight_workspace_with_baking,
};

use base64::{engine::general_purpose::STANDARD, Engine};
use geometry::Layout;
use icu_normalizer::ComposingNormalizer;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use zipzi_core::{
    skeleton::*,
    state::{AssetContent, DocumentState},
    BlendMode, DrawableFrame, Status,
};

#[derive(Clone, Debug)]
pub struct SpineIssue {
    pub code: &'static str,
    pub stage: &'static str,
    pub clip_id: Option<String>,
    pub details: BTreeMap<String, usize>,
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

struct EncodeError {
    object_id: Option<String>,
    message: String,
    segment_index: Option<usize>,
    suggestion: Option<&'static str>,
}

impl EncodeError {
    fn at_segment(mut self, index: usize) -> Self {
        self.segment_index = Some(index);
        self
    }
}

impl From<Status> for EncodeError {
    fn from(status: Status) -> Self {
        Self {
            object_id: None,
            message: status.message,
            segment_index: None,
            suggestion: None,
        }
    }
}
fn problem(id: &str, message: &str) -> EncodeError {
    EncodeError {
        object_id: Some(id.into()),
        message: message.into(),
        segment_index: None,
        suggestion: None,
    }
}
fn color(values: [f32; 4], id: &str) -> Result<String, EncodeError> {
    let mut hex = String::new();
    for v in values {
        if !(0.0..=1.0).contains(&v) {
            return Err(problem(id, "RGBA outside the Spine color range"));
        }
        hex.push_str(&format!("{:02x}", (v * 255.).round() as u8));
    }
    Ok(hex)
}
fn color_rgb(values: [f32; 3], id: &str) -> Result<String, EncodeError> {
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
    slots: HashMap<String, Vec<String>>,
    setup: Vec<String>,
    island_placeholders: HashMap<String, HashSet<String>>,
    layouts: HashMap<String, Vec<Layout>>,
    /// Every skin/slot/key that can instantiate each attachment.
    destinations: HashMap<String, Vec<(String, String, String, usize)>>,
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
                Mesh(i) => order.extend(self.slots[&frame.drawables[i].id].iter().cloned()),
                Slot(i) => order.extend(self.slots[&self.doc.slot_order()[i]].iter().cloned()),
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
    plan_with_admission(doc, keep_running, || Ok(()))
}

pub fn plan_with_admission(
    doc: &DocumentState,
    keep_running: impl Fn() -> bool,
    admit_encoding: impl FnOnce() -> Result<(), Status>,
) -> Result<Result<SpineExport, Vec<SpineIssue>>, Status> {
    plan_with_baking(doc, false, keep_running, admit_encoding)
}
pub fn plan_with_baking(
    doc: &DocumentState,
    bake: bool,
    keep_running: impl Fn() -> bool,
    admit_encoding: impl FnOnce() -> Result<(), Status>,
) -> Result<Result<SpineExport, Vec<SpineIssue>>, Status> {
    plan_with_options(doc, bake, None, keep_running, admit_encoding)
}

/// The optional label changes only skeleton.spine. The rig determines the actual encoding.
pub fn plan_with_options(
    doc: &DocumentState,
    bake: bool,
    version_label: Option<&str>,
    keep_running: impl Fn() -> bool,
    admit_encoding: impl FnOnce() -> Result<(), Status>,
) -> Result<Result<SpineExport, Vec<SpineIssue>>, Status> {
    let check = || {
        if keep_running() {
            Ok(())
        } else {
            Err(Status::error("CANCELLED", "Spine preparation cancelled"))
        }
    };
    check()?;
    let mut issues = inspect::collect(doc, bake, &check)?;
    let mut layouts = HashMap::new();
    for id in doc.mesh_order() {
        check()?;
        match Layout::islands(doc.mesh(id).unwrap()) {
            Ok(layout) => {
                layouts.insert(id.clone(), layout);
            }
            Err(issue) => issues.push(issue),
        }
    }
    check()?;
    if bake && (!issues.is_empty() || !doc.expression_order().is_empty()) {
        // Pose sampling cannot restore missing data or reproduce face culling.
        issues.retain(|i| {
            matches!(
                i.code,
                "SPINE_MISSING_IMAGE" | "SPINE_BACKFACE_CULLING" | "SPINE_LEGACY_EVENT"
            )
        });
        if !issues.is_empty() {
            return Ok(Err(sorted_issues(issues)));
        }
        admit_encoding()?;
        let result = pose::encode(doc, version_label, &check);
        check()?;
        return Ok(result.map_err(|error| vec![SpineIssue::encoding(doc.id(), error)]));
    }
    // Missing attachment data or outputs that would be dropped block encoding.
    // Other scene blockers still permit checking all clips for encoding errors.
    if layouts.len() != doc.mesh_order().len()
        || issues.iter().any(|i| {
            matches!(
                i.code,
                "SPINE_MISSING_IMAGE" | "FUNCTION_EXPORT_UNSUPPORTED"
            )
        })
    {
        return Ok(Err(sorted_issues(issues)));
    }
    admit_encoding()?;
    check()?;
    let mut stage = "slot_skin";
    let result = encode(
        doc,
        bake,
        version_label,
        layouts,
        &mut issues,
        &check,
        &mut stage,
    );
    check()?;
    Ok(match result {
        Ok(package) if issues.is_empty() => Ok(package),
        Ok(_) => Err(sorted_issues(issues)),
        Err(e) => {
            let mut issue = SpineIssue::encoding(doc.id(), e);
            issue.stage = stage;
            issues.push(issue);
            Err(sorted_issues(issues))
        }
    })
}

fn stage_rank(stage: &str) -> u8 {
    match stage {
        "scene" => 0,
        "resources" => 1,
        "mesh_layout" => 2,
        "slot_skin" => 3,
        "animation" => 4,
        "encoding" => 5,
        _ => 6,
    }
}

fn sorted_issues(mut issues: Vec<SpineIssue>) -> Vec<SpineIssue> {
    issues.sort_by(|a, b| {
        (
            stage_rank(a.stage),
            a.stage,
            &a.object_id,
            a.code,
            &a.clip_id,
            &a.message,
        )
            .cmp(&(
                stage_rank(b.stage),
                b.stage,
                &b.object_id,
                b.code,
                &b.clip_id,
                &b.message,
            ))
    });
    issues.dedup_by(|a, b| {
        a.stage == b.stage
            && a.code == b.code
            && a.object_id == b.object_id
            && a.clip_id == b.clip_id
            && a.message == b.message
    });
    issues
}

impl SpineIssue {
    fn encoding(fallback: &str, error: EncodeError) -> Self {
        Self {
            code: "SPINE_ENCODING",
            stage: "encoding",
            clip_id: None,
            details: error
                .segment_index
                .map(|i| ("segment_index".into(), i))
                .into_iter()
                .collect(),
            object_id: error.object_id.unwrap_or_else(|| fallback.into()),
            message: error.message,
            suggestion: error
                .suggestion
                .unwrap_or("Adjust the indicated geometry or timeline and export again."),
        }
    }
}

/// Version written to skeleton.spine when no manual label is configured.
pub fn automatic_version(doc: &DocumentState) -> &'static str {
    spine_version(doc).0
}

fn spine_version(doc: &DocumentState) -> (&'static str, &'static str) {
    if doc
        .rig()
        .is_some_and(|r| r.constraints.iter().any(|c| c.legacy_spine_42))
    {
        ("4.2.43", "spine-4.2")
    } else {
        ("4.3.26", "spine-4.3")
    }
}

fn encode(
    doc: &DocumentState,
    bake: bool,
    version_label: Option<&str>,
    layouts: HashMap<String, Vec<Layout>>,
    issues: &mut Vec<SpineIssue>,
    check: &impl Fn() -> Result<(), Status>,
    stage: &mut &'static str,
) -> Result<SpineExport, EncodeError> {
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
                Inherit::Direction => {
                    return Err(problem(
                        &b.id,
                        "Direction inheritance cannot be represented in Spine",
                    ))
                }
            };
            let mut v = json!({"name":b.name,"length":b.length,"x":p.x,"y":p.y,"rotation":b.base_angle+p.rotation,"scaleX":if p.reflect_x{-p.scale_x}else{p.scale_x},"scaleY":if p.reflect_y{-p.scale_y}else{p.scale_y},"shearX":p.shear_x,"shearY":p.shear_y,"inherit":inherit,"skin":rig.skin_required.contains(&b.id)});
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
        return Err(status.into());
    }
    // Reserve every original slot name first so generated island slots cannot shadow it.
    let mut skin_slot_pieces = HashMap::<&str, usize>::new();
    for entry in rig.skins.iter().flat_map(|skin| &skin.entries) {
        let count = layouts.get(&entry.target_id).map_or(1, Vec::len);
        let max = skin_slot_pieces.entry(&entry.slot_id).or_insert(1);
        *max = count.max(*max);
    }
    let mut groups = Vec::new();
    for s in &rig.slots {
        let count = skin_slot_pieces.get(s.id.as_str()).copied().unwrap_or(1);
        groups.push((&s.id, s.name.clone(), count));
    }
    for id in doc
        .mesh_order()
        .iter()
        .filter(|id| doc.slot_member(id).is_none())
    {
        let mesh = doc.mesh(id).unwrap();
        let name = if mesh.name.is_empty() {
            format!("mesh-{id}")
        } else {
            mesh.name.clone()
        };
        groups.push((id, name, layouts[id].len()));
    }
    let mut used: HashSet<_> = groups.iter().map(|(_, name, _)| name.clone()).collect();
    let mut slots = HashMap::new();
    for (id, name, count) in groups {
        let mut names = vec![name.clone()];
        let mut ordinal = 2;
        while names.len() < count {
            let candidate = format!("{name}-island-{ordinal}");
            ordinal += 1;
            if used.insert(candidate.clone()) {
                names.push(candidate);
            }
        }
        slots.insert(id.clone(), names);
    }
    let mut map = Mapping {
        doc,
        frame,
        slots,
        setup: Vec::new(),
        island_placeholders: HashMap::new(),
        destinations: HashMap::new(),
        layouts,
    };
    map.setup = map.order(None)?;
    let mut dark_animated_slots: HashSet<&str> = doc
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
    if bake {
        for id in doc.motion_order() {
            for app in doc.function_applications(id) {
                if let Some((
                    slot,
                    Channel::SlotDarkRed | Channel::SlotDarkGreen | Channel::SlotDarkBlue,
                )) = app.target.skeletal_channel()
                {
                    dark_animated_slots.insert(slot);
                }
            }
        }
    }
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
        if let Some(dark) = s.dark_color.or_else(|| {
            dark_animated_slots
                .contains(s.id.as_str())
                .then_some([0.; 3])
        }) {
            v["dark"] = json!(color_rgb(dark, &s.id)?);
        }
        if let Some(id) = &s.setup_placeholder_id {
            v["attachment"] = json!(placeholder(s, id));
        }
        for name in &map.slots[&s.id] {
            let mut def = v.clone();
            def["name"] = json!(name);
            slot_defs.insert(name.clone(), def);
        }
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
        let layouts = &map.layouts[id];
        let AssetContent::Image { width, height, .. } = asset.content else {
            return Err(problem(asset_id, "Missing image"));
        };
        let weights = m.skinning.as_deref().map(geometry::vertex_weights);
        let pieces = layouts
            .iter()
            .map(|layout| layout.attachment(m, weights.as_ref(), &path, [width, height], &indices))
            .collect::<Result<Vec<_>, _>>()?;
        if doc.slot_member(id).is_none() {
            let owner = doc
                .hierarchy_order()
                .mesh_bone_owners
                .get(id)
                .filter(|owner| m.skinning.is_some() && !rig.skin_required.contains(owner));
            let bone = doc
                .bone(m.parent())
                .or_else(|| owner.and_then(|id| doc.bone(id)))
                .map_or(root.as_str(), |b| b.name.as_str());
            for (island, (name, attachment)) in map.slots[id].iter().zip(&pieces).enumerate() {
                slot_defs.insert(
                    name.clone(),
                    json!({"name":name,"bone":bone,"attachment":name,"blend":blend(m)}),
                );
                skins
                    .entry("default".to_owned())
                    .or_insert_with(|| json!({"name":"default","attachments":{}}))["attachments"]
                    [name][name] = attachment.clone();
                map.destinations.entry(id.clone()).or_default().push((
                    "default".into(),
                    name.clone(),
                    name.clone(),
                    island,
                ));
            }
        }
        attachments.insert(id.clone(), pieces);
    }
    // Spine falls back to the default skin when an attachment is absent. An
    // explicit skin override with fewer islands must also override the extra slots.
    let mut placeholder_pieces = HashMap::new();
    for entry in rig.skins.iter().flat_map(|skin| &skin.entries) {
        let count = map.layouts.get(&entry.target_id).map_or(1, Vec::len);
        let key = (&entry.slot_id, &entry.placeholder_id);
        let max = placeholder_pieces.entry(key).or_insert(1);
        *max = count.max(*max);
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
            let count = placeholder_pieces[&(&e.slot_id, &e.placeholder_id)];
            for (island, slot) in map.slots[&s.id][..count].iter().enumerate() {
                let attachment = match member {
                    SlotMember::Mesh { mesh_id, .. } => attachments[mesh_id].get(island).cloned(),
                    SlotMember::Control { shape, .. } if island == 0 => {
                        let mut value = geometry::control(shape, &indices, doc);
                        if let ControlKind::Clipping {
                            end_slot: Some(end),
                            ..
                        } = &shape.kind
                        {
                            value["end"] = json!(map.slots[end].last().unwrap());
                        }
                        Some(value)
                    }
                    _ => None,
                };
                if let Some(mut value) = attachment {
                    if island > 0 {
                        map.island_placeholders
                            .entry(slot.clone())
                            .or_default()
                            .insert(key.into());
                    }
                    value["name"] = json!(member.name());
                    v["attachments"][slot][key] = value;
                    map.destinations
                        .entry(e.target_id.clone())
                        .or_default()
                        .push((name.into(), slot.clone(), key.into(), island));
                } else {
                    // A Spine point has no pixels or deform timeline and prevents
                    // an island from the previous/default skin showing through.
                    v["attachments"][slot][key] = json!({"type":"point"});
                }
            }
        }
    }
    for s in &rig.slots {
        for slot in &map.slots[&s.id][1..] {
            let def = slot_defs.get_mut(slot).unwrap().as_object_mut().unwrap();
            let keys = map.island_placeholders.get(slot);
            if def
                .get("attachment")
                .and_then(Value::as_str)
                .is_some_and(|key| !keys.is_some_and(|keys| keys.contains(key)))
            {
                def.remove("attachment");
            }
        }
    }
    let slots = map
        .setup
        .iter()
        .map(|id| &slot_defs[id])
        .collect::<Vec<_>>();
    let default = skins.remove("default");
    let skins: Vec<_> = default.into_iter().chain(skins.into_values()).collect();
    let (version, format) = spine_version(doc);
    let legacy = version == "4.2.43";
    let mut data = json!({"skeleton":{"spine":version,"images":"images/"},"bones":bones,"slots":slots,"skins":skins});
    let properties = constraints::encode(doc, &mut data)?;
    check()?;
    *stage = "animation";
    let playback = animation::encode(&map, bake, &mut data, issues, check)?;
    check()?;
    *stage = "encoding";
    // spine-csharp reads hash unconditionally. Include the separately encoded
    // transform mappings in stable constraint-name order, preserving mapping order.
    let mappings = properties.iter().collect::<BTreeMap<_, _>>();
    let content =
        serde_json::to_vec(&(&data, mappings)).map_err(|e| problem("skeleton", &e.to_string()))?;
    data["skeleton"]["hash"] = json!(STANDARD.encode(Sha256::digest(content)));
    // An optional label only changes the reported version. Hash the
    // representation selected by the document before applying that label.
    if let Some(label) = version_label {
        data["skeleton"]["spine"] = json!(label);
    }
    let skeleton = if legacy {
        constraints::encode_legacy_42(rig, data)?
    } else {
        crate::properties::encode(data, properties)?
    };
    let (atlas, images) = atlas_pages(doc, pages, check)?;
    Ok(SpineExport {
        format,
        skeleton,
        atlas,
        images,
        playback,
    })
}

fn atlas_pages(
    doc: &DocumentState,
    pages: BTreeMap<String, (&str, bool)>,
    check: &impl Fn() -> Result<(), Status>,
) -> Result<(String, BTreeMap<String, String>), EncodeError> {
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
    Ok((atlas, images))
}

#[cfg(test)]
mod texture_name_tests {
    use super::{sanitize_texture_stem, texture_page_path};
    use std::collections::HashSet;

    #[test]
    fn sanitizes_readable_imported_and_reserved_names() {
        assert_eq!(sanitize_texture_stem("leg_L"), Some("leg_L".into()));
        assert_eq!(
            sanitize_texture_stem("images/hair.png"),
            Some("hair".into())
        );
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
