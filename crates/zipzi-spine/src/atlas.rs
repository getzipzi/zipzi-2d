//! Resolve atlas geometry against image assets already imported into the document.
use std::collections::HashMap;

use super::{regions::invalid, ResolvedRegion};
use zipzi_core::{
    state::{AssetContent, DocumentBuilder},
    Status, Vec2,
};

type Fields<'a> = HashMap<&'a str, &'a str>;

fn atlas_lines(atlas: &str) -> impl Iterator<Item = &str> {
    atlas.strip_prefix('\u{feff}').unwrap_or(atlas).lines()
}

/// Texture workflow for atlas pages without an explicit `pma` field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnmarkedAtlasAlpha {
    #[default]
    SpineDefault,
    Straight,
    Premultiplied,
}

/// Page names and the alpha encoding of their source pixels, in atlas order.
pub fn atlas_pages<'a>(
    atlas: &'a str,
    skeleton: &[u8],
    unmarked_alpha: UnmarkedAtlasAlpha,
) -> Result<Vec<(&'a str, bool)>, Status> {
    let mut pages = Vec::new();
    let mut lines = atlas_lines(atlas);
    while let Some(name) = lines.find(|line| !line.trim().is_empty()) {
        let name = name.trim();
        let mut section = lines.by_ref().take_while(|line| !line.trim().is_empty());
        let mut pma = None;
        for (key, value) in section.by_ref().map_while(|line| line.split_once(':')) {
            if key.trim() == "pma" {
                if pma.is_some() {
                    return Err(invalid(name, "duplicate atlas pma field"));
                }
                pma = Some(
                    value
                        .trim()
                        .parse::<bool>()
                        .map_err(|_| invalid(name, "expected true or false for atlas pma"))?,
                );
            }
        }
        // Consume the region entries up to the next page separator.
        section.for_each(drop);
        pages.push((name, pma));
    }
    let fallback = match unmarked_alpha {
        UnmarkedAtlasAlpha::SpineDefault if pages.iter().any(|(_, pma)| pma.is_none()) => {
            // Spine-Unity used the PMA texture workflow through 4.2.
            super::compat::data_version(skeleton)? < 43
        }
        UnmarkedAtlasAlpha::Premultiplied => true,
        _ => false,
    };
    Ok(pages
        .into_iter()
        .map(|(name, pma)| (name, pma.unwrap_or(fallback)))
        .collect())
}

fn numbers<const N: usize>(path: &str, text: &str) -> Result<[u32; N], Status> {
    let values = text
        .split(',')
        .map(|v| v.trim().parse::<u32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid(path, "expected unsigned atlas coordinates"))?;
    values
        .try_into()
        .map_err(|_| invalid(path, "wrong atlas coordinate count"))
}

fn region(
    name: &str,
    fields: &Fields<'_>,
    asset: &str,
    page: [u32; 2],
    repeat: bool,
) -> Result<ResolvedRegion, Status> {
    let get = |key| {
        fields
            .get(key)
            .ok_or_else(|| invalid(name, &format!("missing atlas {key}")))
    };
    let [x, y, w, h] = if let Some(bounds) = fields.get("bounds") {
        numbers(name, bounds)?
    } else {
        let [x, y] = numbers(name, get("xy")?)?;
        let [w, h] = numbers(name, get("size")?)?;
        [x, y, w, h]
    };
    let [ox, oy, ow, oh] = if let Some(offsets) = fields.get("offsets") {
        numbers(name, offsets)?
    } else {
        let [ox, oy] = fields
            .get("offset")
            .map(|s| numbers(name, s))
            .transpose()?
            .unwrap_or([0, 0]);
        let [ow, oh] = fields
            .get("orig")
            .map(|s| numbers(name, s))
            .transpose()?
            .unwrap_or([w, h]);
        [ox, oy, ow, oh]
    };
    let turn = match fields.get("rotate").copied().unwrap_or("false") {
        "false" | "0" => 0,
        "true" | "90" => 1,
        "180" => 2,
        "270" => 3,
        _ => return Err(invalid(name, "unsupported atlas rotation")),
    };
    let [pw, ph] = page;
    let (rw, rh) = if turn % 2 == 0 { (w, h) } else { (h, w) };
    let inside = |offset: u32, size: u32, limit| {
        size != 0 && offset.checked_add(size).is_some_and(|v| v <= limit)
    };
    if !inside(x, rw, pw) || !inside(y, rh, ph) || !inside(ox, w, ow) || !inside(oy, h, oh) {
        return Err(invalid(
            name,
            "region exceeds atlas page or original image bounds",
        ));
    }
    let l = x as f32 / pw as f32;
    let r = (x + rw) as f32 / pw as f32;
    let t = 1. - y as f32 / ph as f32;
    let b = 1. - (y + rh) as f32 / ph as f32;
    let mut uvs = [
        Vec2::new(l, b),
        Vec2::new(r, b),
        Vec2::new(r, t),
        Vec2::new(l, t),
    ];
    uvs.rotate_left(turn);
    Ok(ResolvedRegion {
        repeat,
        asset_id: asset.to_owned(),
        uvs,
        trim_bounds: [
            ox as f32 / ow as f32,
            oy as f32 / oh as f32,
            (ox + w) as f32 / ow as f32,
            (oy + h) as f32 / oh as f32,
        ],
    })
}

/// Return named regions for one or more texture pages. Page names map to existing
/// native asset IDs. Declared packing dimensions take precedence over the image
/// dimensions. Handles both xy/size and bounds/offsets layouts.
pub fn resolve_atlas_regions(
    draft: &DocumentBuilder,
    atlas: &str,
    pages: &HashMap<String, String>,
) -> Result<HashMap<String, ResolvedRegion>, Status> {
    let mut result = HashMap::new();
    let mut page = None;
    let mut lines = atlas_lines(atlas).peekable();
    while let Some(name) = lines.next() {
        if name.trim().is_empty() {
            page = None;
            continue;
        }
        let mut fields = Fields::new();
        while let Some((key, value)) = lines.peek().and_then(|s| s.split_once(':')) {
            if fields.insert(key.trim(), value.trim()).is_some() {
                return Err(invalid(name, "duplicate atlas field"));
            }
            lines.next();
        }
        if let Some((asset, size, repeat)) = page {
            let r = region(name, &fields, asset, size, repeat)?;
            if result.insert(name.to_owned(), r).is_some() {
                return Err(invalid(name, "ambiguous atlas region name"));
            }
        } else {
            let page_name = name.trim();
            let id = pages
                .get(page_name)
                .ok_or_else(|| invalid(page_name, "unresolved atlas page"))?;
            let Some(AssetContent::Image { width, height, .. }) =
                draft.asset(id).map(|a| &a.content)
            else {
                return Err(invalid(page_name, "atlas page requires an image asset"));
            };
            // Some game packages downsample pages after packing. Region coordinates
            // still refer to the atlas's declared dimensions on each axis.
            let size = fields
                .get("size")
                .map(|v| numbers(page_name, v))
                .transpose()?
                .unwrap_or([*width, *height]);
            if size.contains(&0) {
                return Err(invalid(page_name, "zero atlas dimension"));
            }
            page = Some((id.as_str(), size, fields.get("repeat") == Some(&"xy")));
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_alpha_defaults_and_overrides_only_apply_to_unmarked_pages() {
        use UnmarkedAtlasAlpha::*;

        let atlas =
            "explicit-pma.png\npma: true\n\nexplicit-straight.png\npma: false\n\nunmarked.png\n";
        let legacy = include_bytes!("../../../fixtures/spine_compat/reach-3.8.skel");
        let spine_42 = include_bytes!("../../../fixtures/spine_compat/reach-4.2.skel");
        let current = br#"{"skeleton":{"spine":"4.3.26"}}"#;
        for (skeleton, mode, expected) in [
            (legacy.as_slice(), SpineDefault, true),
            (spine_42.as_slice(), SpineDefault, true),
            (current.as_slice(), SpineDefault, false),
            (legacy.as_slice(), Straight, false),
            (current.as_slice(), Premultiplied, true),
        ] {
            assert_eq!(
                atlas_pages(atlas, skeleton, mode).unwrap(),
                [
                    ("explicit-pma.png", true),
                    ("explicit-straight.png", false),
                    ("unmarked.png", expected)
                ],
            );
        }
    }

    #[test]
    fn resolve_atlas_regions_preserves_trailing_space_in_region_names() {
        use zipzi_core::state::{AssetContent, AssetRecord, DocumentState, OwnedDocument, ResourceKey};

        let asset_id = "00000000-0000-4000-8000-000000000001";
        let doc = DocumentState::from_owned(OwnedDocument {
            id: "00000000-0000-4000-8000-000000000000".into(),
            ..Default::default()
        })
        .unwrap();
        let mut draft = doc.builder();
        draft
            .create_asset(AssetRecord {
                id: asset_id.into(),
                name: "page.png".into(),
                content: AssetContent::Image {
                    resource: ResourceKey::new(),
                    width: 64,
                    height: 64,
                },
            })
            .unwrap();
        let atlas = "\npage.png\nsize: 64,64\nregion_with_space \n  rotate: false\n  xy: 0, 0\n  size: 16, 16\n  orig: 16, 16\n  offset: 0, 0\n";
        let pages = HashMap::from([("page.png".into(), asset_id.into())]);
        let regions = resolve_atlas_regions(&draft, atlas, &pages).unwrap();
        assert!(regions.contains_key("region_with_space "));
        assert!(!regions.contains_key("region_with_space"));
    }
}
