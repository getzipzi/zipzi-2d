//! Shared skin lookup, including conditional bones and implicit default entries.
use super::*;
use std::collections::HashSet;
#[derive(Debug, Clone)]
pub struct SkinLayout {
    skin_indices: HashMap<String, usize>,
    skins: Vec<HashMap<usize, usize>>,
    default_skin: Option<usize>,
    setup_skins: Vec<String>,
    required: Vec<bool>,
    skin_bones: Vec<Vec<usize>>,
}
impl SkinLayout {
    pub fn prepare(
        rig: &Skeleton,
        bones: &BoneTree,
        bone_indices: &HashMap<String, usize>,
        slot_indices: &HashMap<String, usize>,
        placeholders: &HashMap<String, (usize, usize)>,
        member_indices: &HashMap<&str, (usize, usize)>,
    ) -> Result<Self, Status> {
        let invalid =
            |detail: &str, id: &str| Status::error("INVALID_RIG", format!("{detail}: {id}"));
        let mut skin_indices = HashMap::new();
        let mut skins = Vec::with_capacity(rig.skins.len());
        for (i, skin) in rig.skins.iter().enumerate() {
            if skin_indices.insert(skin.id.clone(), i).is_some() {
                return Err(invalid("Duplicate skin", &skin.id));
            }
            let mut entries = HashMap::new();
            for entry in &skin.entries {
                let &slot = slot_indices
                    .get(&entry.slot_id)
                    .ok_or_else(|| invalid("Unknown skin slot", &entry.slot_id))?;
                let &(owner, key) = placeholders
                    .get(&entry.placeholder_id)
                    .ok_or_else(|| invalid("Unknown skin placeholder", &entry.placeholder_id))?;
                let &(member_owner, member_index) = member_indices
                    .get(entry.target_id.as_str())
                    .ok_or_else(|| invalid("Unknown skin attachment", &entry.target_id))?;
                if owner != slot
                    || member_owner != slot
                    || entries.insert(key, member_index).is_some()
                {
                    return Err(invalid("Conflicting skin entry", &entry.placeholder_id));
                }
            }
            skins.push(entries);
        }
        let default_skin = rig
            .default_skin_id
            .as_ref()
            .map(|id| {
                skin_indices
                    .get(id)
                    .copied()
                    .ok_or_else(|| invalid("Invalid default skin", id))
            })
            .transpose()?;
        if let Some(id) = rig
            .setup_skins
            .iter()
            .find(|id| !skin_indices.contains_key(*id))
        {
            return Err(invalid("Invalid setup skin", id));
        }
        let constraint_ids: HashSet<_> = rig
            .constraints
            .iter()
            .map(|constraint| &constraint.id)
            .collect();
        for ids in rig.skin_constraints.values() {
            if let Some(id) = ids.iter().find(|id| !constraint_ids.contains(id)) {
                return Err(invalid("Unknown skin constraint", id));
            }
        }
        let mut required = vec![false; rig.bones.len()];
        for id in &rig.skin_required {
            required[*bone_indices
                .get(id.as_str())
                .ok_or_else(|| invalid("Unknown skin bone", id))?] = true;
        }
        let mut skin_bones = vec![Vec::new(); rig.skins.len()];
        for (skin, ids) in &rig.skin_bones {
            let s = *skin_indices
                .get(skin)
                .ok_or_else(|| invalid("Unknown skin", skin))?;
            for id in ids {
                let mut i = Some(
                    *bone_indices
                        .get(id.as_str())
                        .ok_or_else(|| invalid("Unknown skin bone", id))?,
                );
                while let Some(b) = i {
                    skin_bones[s].push(b);
                    i = bones.parent(b);
                }
            }
            skin_bones[s].sort_unstable();
            skin_bones[s].dedup();
        }
        for source in rig.members().filter_map(|m| m.timeline_source()) {
            if !member_indices.contains_key(source) {
                return Err(invalid("Unknown linked attachment", source));
            }
        }

        Ok(Self {
            required,
            skin_bones,
            skins,
            skin_indices,
            default_skin,
            setup_skins: rig.setup_skins.clone(),
        })
    }
    pub fn setup(&self) -> &[String] {
        &self.setup_skins
    }
    pub fn layers(&self, skin_id: Option<&str>, layers: &[String]) -> Result<Vec<usize>, Status> {
        let mut skins = Vec::new();
        let setup = if skin_id.is_none() && layers.is_empty() {
            self.setup_skins.as_slice()
        } else {
            &[]
        };
        for s in setup
            .iter()
            .map(String::as_str)
            .chain(skin_id)
            .chain(layers.iter().map(String::as_str))
        {
            skins.push(
                *self
                    .skin_indices
                    .get(s)
                    .ok_or_else(|| Status::error("MISSING_RIG_SKIN", s))?,
            );
        }

        Ok(skins)
    }
    pub fn active(&self, skins: &[usize]) -> Vec<bool> {
        let mut active = Vec::new();
        self.active_into(skins, &mut active);
        active
    }
    pub fn active_into(&self, skins: &[usize], active: &mut Vec<bool>) {
        active.clear();
        active.extend(self.required.iter().map(|v| !*v));
        for &skin in skins {
            for &bone in &self.skin_bones[skin] {
                active[bone] = true;
            }
        }
    }
    pub fn resolve(&self, bone: usize, key: Option<usize>, skins: &[usize]) -> Option<usize> {
        if self.required[bone]
            && !skins
                .iter()
                .any(|s| self.skin_bones[*s].binary_search(&bone).is_ok())
        {
            return None;
        }
        key.and_then(|k| {
            skins
                .iter()
                .rev()
                .find_map(|&s| self.skins[s].get(&k))
                .or_else(|| self.default_skin.and_then(|s| self.skins[s].get(&k)))
                .copied()
        })
    }
}
