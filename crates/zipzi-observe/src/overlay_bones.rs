//! Resolve display properties against the same frozen rig as the sampled pose.
use std::collections::HashMap;

use zipzi_contract::skeleton::{Bone, BoneDisplay, Skeleton};
use zipzi_sdk::{observed_bones::ObservedBone, skin_weights::weight_bone_color};

#[derive(serde::Serialize)]
pub(crate) struct OverlayBone<'a> {
    pub pose: ObservedBone<'a>,
    pub icon: &'a str,
    pub size: f32,
    pub rotation: f32,
    pub rgba: u32,
}

pub(crate) fn with_display<'a>(
    bones: Vec<ObservedBone<'a>>,
    rig: Option<&'a Skeleton>,
    color_by_chain: bool,
) -> Vec<OverlayBone<'a>> {
    let chains = rig
        .filter(|_| color_by_chain && !bones.is_empty())
        .map(|r| chain_colors(&r.bones));
    bones
        .into_iter()
        .map(|pose| {
            let display = rig.and_then(|r| r.bone_display.get(pose.bone_id));
            let rgba = display
                .and_then(|d| d.color)
                .or_else(|| chains.as_ref()?.get(pose.bone_id).copied())
                .unwrap_or(BoneDisplay::DEFAULT_RGBA);
            OverlayBone {
                pose,
                icon: display.map_or("", |d| d.icon.as_str()),
                size: display.map_or(1., |d| d.icon_size),
                rotation: display.map_or(0., |d| d.icon_rotation),
                rgba,
            }
        })
        .collect()
}

// At a fork each child starts a new chain. Assign siblings together, in
// authored order, even when only one of them is included in the observation.
fn chain_colors(bones: &[Bone]) -> HashMap<&str, u32> {
    let mut children = HashMap::<Option<&str>, Vec<&str>>::new();
    for b in bones {
        children
            .entry(b.parent_id.as_deref())
            .or_default()
            .push(&b.id);
    }
    let mut colors = HashMap::with_capacity(bones.len());
    let mut next = 0;
    let mut pending = vec![(None, 0)];
    while let Some((parent, inherited)) = pending.pop() {
        let Some(siblings) = children.get(&parent) else {
            continue;
        };
        for &id in siblings {
            let color = if parent.is_some() && siblings.len() == 1 {
                inherited
            } else {
                let rgb = weight_bone_color(next);
                next += 1;
                (rgb << 8) | 255
            };
            colors.insert(id, color);
            pending.push((Some(id), color));
        }
    }
    colors
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_contract::skeleton::{BoneLocal, Inherit};

    #[test]
    fn forks_split_colors_and_single_child_links_keep_their_chain() {
        // Deliberately store the second root and several children before their parents.
        let bones = [
            ("other", None),
            ("right_tip", Some("right")),
            ("left", Some("fork")),
            ("root", None),
            ("right", Some("fork")),
            ("fork", Some("root")),
            ("left_tip", Some("left")),
        ]
        .map(|(id, parent)| Bone {
            id: id.into(),
            parent_id: parent.map(str::to_owned),
            name: id.into(),
            length: 1.,
            surface_anchor: None,
            motion_space: None,
            inherit: Inherit::Normal,
            setup: BoneLocal::default(),
            ..Default::default()
        });
        let colors = chain_colors(&bones);
        assert_ne!(colors["other"], colors["root"]);
        assert_eq!(colors["root"], colors["fork"]);
        assert_ne!(colors["left"], colors["right"]);
        assert_eq!(colors["left"], colors["left_tip"]);
        assert_eq!(colors["right"], colors["right_tip"]);
    }
}
