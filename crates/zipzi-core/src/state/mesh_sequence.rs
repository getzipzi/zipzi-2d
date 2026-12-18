//! Frame-table edits address the previous snapshot by position. Hold keys follow
//! that mapping, while playback keys keep their phase in the new playback order.
use super::*;
use crate::{
    function::{FunctionDef, Target, Timeline, TimelineTarget},
    skeleton::{AttachmentSequence, SequenceFrame, SequenceKey, SequenceMode},
};
use zipzi_contract::authoring::{MeshSequenceEdit, MeshSequenceFrame};

document_reads! {
    pub fn mesh_sequence(&self, mesh: &str) -> Option<&AttachmentSequence> {
        self.mesh(mesh)?.sequence.as_ref()
    }

    /// A linked drawable can show its own setup frame even if its source is static.
    pub fn sequence_binding(&self, mesh: &str) -> Option<(&str, &AttachmentSequence)> {
        let geometry = self.mesh(mesh)?;
        let table = geometry.sequence.as_ref()?;
        let source = self.slot_member(mesh)
            .and_then(|(_, member)| member.timeline_source())
            .unwrap_or(&geometry.id);
        Some((source, table))
    }

    /// Writing playback keys additionally requires a frame domain on the source.
    pub fn sequence_source(&self, mesh: &str) -> Result<(&str, &AttachmentSequence), Status> {
        let missing = || Status::error("MISSING_MESH_SEQUENCE", mesh);
        let (source, _) = self.sequence_binding(mesh).ok_or_else(missing)?;
        Ok((source, self.mesh_sequence(source).ok_or_else(missing)?))
    }
}

fn validate_key(count: usize, key: &SequenceKey) -> Result<(), Status> {
    if key.index >= count && key.mode == SequenceMode::Hold
        || !key.delay.is_finite()
        || key.delay < 0.
        || (key.mode != SequenceMode::Hold && key.delay == 0.)
    {
        return Err(Status::error("INVALID_SEQUENCE_KEY", &key.id));
    }
    Ok(())
}

impl DocumentBuilder {
    /// Store a table after import or a coordinated geometry/texture transfer.
    pub fn set_mesh_sequence(
        &mut self,
        id: &str,
        sequence: Option<AttachmentSequence>,
    ) -> Result<(), Status> {
        let mut mesh = self
            .mesh(id)
            .ok_or_else(|| Status::error("MISSING_MESH", id))?
            .clone();
        mesh.sequence = sequence;
        self.replace_mesh(mesh)
    }

    /// Native decoding and Spine admission retain their original playback rules.
    /// Validate changed bindings and key payloads, leaving unrelated legacy data alone.
    pub fn validate_sequence_edits(&self, clip: &MotionClip) -> Result<(), Status> {
        let Some(next) = &clip.skeletal else {
            return Ok(());
        };
        let old = self.motion(&clip.id).and_then(|m| m.skeletal.as_ref());
        if old.is_some_and(|m| Arc::ptr_eq(&m.channels, &next.channels)) {
            return Ok(());
        }
        for (mesh, track) in &next.channels.sequences {
            let before = old
                .and_then(|m| m.channels.sequences.get(mesh))
                .filter(|t| t.id == track.id);
            if before == Some(track) {
                continue;
            }
            self.authoring_unlocked(mesh)?;
            let previous = before
                .into_iter()
                .flat_map(|t| &t.keys)
                .map(|k| (&k.id, k))
                .collect::<HashMap<_, _>>();
            let mut changed = track
                .keys
                .iter()
                .filter(|key| {
                    previous.get(&key.id).is_none_or(|k| {
                        k.mode != key.mode || k.index != key.index || k.delay != key.delay
                    })
                })
                .peekable();
            if before.is_some() && changed.peek().is_none() {
                continue;
            }
            let (source, table) = self.sequence_source(mesh)?;
            if source != mesh {
                return Err(Status::error("INVALID_SEQUENCE_SOURCE", mesh));
            }
            for key in changed {
                validate_key(table.frames.len(), key)?
            }
        }
        Ok(())
    }

    pub fn edit_mesh_sequence(&mut self, mesh: &str, edit: MeshSequenceEdit) -> Result<(), Status> {
        self.write(|this| {
            this.authoring_unlocked(mesh)?;
            if let Some((slot, _)) = this.slot_member(mesh) {
                this.authoring_unlocked(&slot.id)?;
            }
            let geometry = this
                .mesh(mesh)
                .ok_or_else(|| Status::error("MISSING_MESH", mesh))?;
            let previous = geometry.sequence.as_ref();
            let old = previous.map_or(&[][..], |s| s.frames.as_slice());
            let mut map = vec![None; old.len()];
            let mut frames = Vec::with_capacity(edit.frames.len());
            let invalid = || Status::error("INVALID_SEQUENCE_FRAME", mesh);
            for (i, input) in edit.frames.into_iter().enumerate() {
                let old_positions = match &input {
                    MeshSequenceFrame::Existing { index, .. } => {
                        old.get(*index).and_then(|f| f.positions.as_ref())
                    }
                    _ => None,
                };
                let frame = match input {
                    MeshSequenceFrame::Existing { index, replacement } => {
                        if map.get_mut(index).ok_or_else(invalid)?.replace(i).is_some() {
                            return Err(invalid());
                        }
                        replacement.unwrap_or_else(|| old[index].clone())
                    }
                    MeshSequenceFrame::Image {
                        asset,
                        uvs,
                        positions,
                    } => SequenceFrame {
                        asset,
                        uvs: uvs.unwrap_or_else(|| geometry.uvs.clone()),
                        positions,
                    },
                };
                if !matches!(
                    this.asset(&frame.asset).map(|a| &a.content),
                    Some(AssetContent::Image { .. })
                ) {
                    return Err(Status::error("MISSING_SEQUENCE_IMAGE", &frame.asset));
                }
                let valid = |v: &[crate::Vec2]| {
                    v.len() == geometry.vertex_ids.len()
                        && v.iter().all(|p| p.x.is_finite() && p.y.is_finite())
                };
                if geometry.skinning.is_some()
                    && frame.positions.is_some()
                    && frame.positions.as_ref() != old_positions
                {
                    return Err(invalid());
                }
                if !valid(&frame.uvs) || frame.positions.as_deref().is_some_and(|p| !valid(p)) {
                    return Err(invalid());
                }
                frames.push(frame);
            }
            for r in edit.redirects {
                if r.destination >= frames.len()
                    || map
                        .get_mut(r.previous)
                        .ok_or_else(invalid)?
                        .replace(r.destination)
                        .is_some()
                {
                    return Err(invalid());
                }
            }
            let next = if frames.is_empty() {
                if edit.setup.is_some() {
                    return Err(invalid());
                }
                None
            } else {
                let setup = match (edit.setup, previous) {
                    (Some(index), _) => index,
                    (None, None) => 0,
                    (None, Some(seq)) => map
                        .get(seq.setup)
                        .copied()
                        .flatten()
                        .ok_or_else(|| Status::error("SEQUENCE_SETUP_IN_USE", mesh))?,
                };
                if setup >= frames.len() {
                    return Err(invalid());
                }
                Some(AttachmentSequence { frames, setup })
            };
            let remap = map.iter().enumerate().any(|(i, j)| Some(i) != *j);
            if previous.is_some() && remap {
                this.remap_sequence_readers(mesh, &map, next.is_none())?;
            }
            this.set_mesh_sequence(mesh, next)
        })
    }

    fn remap_sequence_readers(
        &mut self,
        mesh: &str,
        map: &[Option<usize>],
        removing: bool,
    ) -> Result<(), Status> {
        let doc = self.preview()?;
        let program = doc.function_snapshot()?;
        let (source, _) = doc
            .sequence_binding(mesh)
            .ok_or_else(|| Status::error("MISSING_MESH_SEQUENCE", mesh))?;
        let linked = doc.rig().is_some_and(|rig| {
            rig.members().any(|m| {
                m.target_id() != mesh
                    && m.deform_source() == source
                    && doc.mesh_sequence(m.target_id()).is_some()
            })
        });
        if removing && source == mesh && linked {
            return Err(Status::error("SEQUENCE_SOURCE_IN_USE", mesh));
        }
        let mut owners = BTreeMap::new();
        let mut affected = BTreeSet::new();
        let mut others = BTreeSet::new();
        for instance in program.instances().values() {
            for app in &instance.applications {
                let (Target::Timeline {
                    channel: TimelineTarget::Sequence { attachment },
                }
                | Target::Steps {
                    property: crate::function::StepTarget::Sequence { mesh: attachment },
                }) = &app.target
                else {
                    continue;
                };
                let path = program.output_path(&instance.function_id, &app.output_id)?;
                let leaf = program.definition_at(&instance.function_id, &path)?;
                if attachment == source && !removing && (linked || source != mesh) {
                    // A linked table cannot move a shared Hold independently.
                    others.insert(leaf);
                    affected.insert(leaf);
                }
                if attachment == mesh {
                    if removing {
                        return Err(Status::error("SEQUENCE_IN_USE", &app.id));
                    }
                    affected.insert(leaf);
                } else {
                    others.insert(leaf);
                }
            }
        }
        for id in doc.motion_order() {
            if let Some(s) = doc.motion_source(id).and_then(|m| m.skeletal.as_ref()) {
                for t in s.timelines.iter() {
                    if matches!(&*t.definition, Timeline::Sequence(_)) {
                        owners.insert(t.call.function_id.as_str(), (id, &t.application.id));
                    }
                }
            }
        }
        let mut library = Vec::new();
        for leaf in affected {
            if let Some(FunctionDef::Steps(track)) = program.definition(leaf) {
                let mut next = track.clone();
                for k in &mut next.keys {
                    let crate::function::StepValue::Sequence { frame } = &mut k.value else {
                        return Err(Status::error("INVALID_SEQUENCE_SOURCE", leaf));
                    };
                    let Some(dest) = map.get(*frame) else {
                        continue;
                    };
                    let index =
                        dest.ok_or_else(|| Status::error("SEQUENCE_FRAME_IN_USE", &k.id))?;
                    if index != *frame {
                        if others.contains(leaf) {
                            return Err(Status::error("SHARED_SEQUENCE_CONFLICT", leaf));
                        }
                        self.authoring_unlocked(&k.id)?;
                        *frame = index;
                    }
                }
                if next != *track {
                    library.push((leaf, FunctionDef::Steps(next)))
                }
                continue;
            }
            let Some(FunctionDef::Timeline(Timeline::Sequence(keys))) = program.definition(leaf)
            else {
                return Err(Status::error("INVALID_SEQUENCE_SOURCE", leaf));
            };
            let mut next = keys.clone();
            for (i, key) in keys
                .iter()
                .enumerate()
                .filter(|(_, k)| k.mode == SequenceMode::Hold)
            {
                let Some(dest) = map.get(key.index) else {
                    continue;
                };
                let index = dest.ok_or_else(|| Status::error("SEQUENCE_FRAME_IN_USE", &key.id))?;
                if index != key.index {
                    if others.contains(leaf) {
                        return Err(Status::error("SHARED_SEQUENCE_CONFLICT", leaf));
                    }
                    self.authoring_unlocked(&key.id)?;
                    next[i].index = index;
                }
            }
            if &next == keys {
                continue;
            }
            if let Some((motion, track)) = owners.get(leaf) {
                self.authoring_unlocked(track)?;
                let mut clip = self.motion(motion).unwrap().clone();
                let channels = Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
                channels
                    .sequences
                    .get_mut(mesh)
                    .ok_or_else(|| Status::error("INVALID_SEQUENCE_SOURCE", mesh))?
                    .keys = next;
                self.replace_authored_motion(clip)?;
            } else {
                library.push((leaf, FunctionDef::Timeline(Timeline::Sequence(next))));
            }
        }
        if !library.is_empty() {
            self.edit_functions(|graph, _| {
                for (leaf, keys) in library {
                    graph.functions.insert(leaf.into(), keys);
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}
