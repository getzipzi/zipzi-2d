use super::*;
use crate::document::OriginalShapeTarget;
use crate::{DeformerOriginal, DeformerOriginalSource as Source};
impl DocumentBuilder {
    /// Wait for the complete graph so forward references never expose an incomplete pose.
    pub(super) fn finish_scene_initializations(&mut self) -> Result<bool, Status> {
        let created = std::mem::take(&mut self.scene_initializations);
        let mut targets = created.clone();
        for domain in [RecordDomain::Transform, RecordDomain::Bone] {
            if let Some(ids) = self.touched.get(&domain) {
                targets.extend(ids.iter().cloned());
            }
        }
        if let Some(ids) = self.touched.get(&RecordDomain::SceneBinding) {
            targets.extend(
                ids.iter()
                    .filter_map(|id| self.scene_binding(id).map(|b| b.target_id().to_owned())),
            );
        }
        let mut changed = false;
        for id in targets {
            // Raw decoding preserves supplied metadata, including absent originals.
            let Some(previous) = self
                .transform(&id)
                .map(|t| t.original_shape.as_ref())
                .or_else(|| self.bone(&id).map(|b| b.original_shape.as_deref()))
            else {
                continue;
            };
            if !created.contains(&id)
                && (previous.is_none()
                    || (self.base.transform(&id).is_none() && self.base.bone(&id).is_none()))
            {
                continue;
            }
            if previous.is_some_and(|v| v.first_key_seen) {
                continue;
            }
            let model = self.content.model();
            let first = model.bindings_for_scene(&id).any(|b| {
                b.track.properties().is_some_and(|g| g.has_geometry())
                    && b.axes.iter().any(|a| !a.parameter_id.is_empty())
            });
            if !first && previous.is_some() {
                continue;
            }
            let mut record = previous.cloned().unwrap_or_default();
            record.first_key_seen = first;
            if previous.is_none() || record.auto_update {
                let source = if first {
                    Source::FirstKey
                } else {
                    Source::Created
                };
                let data = model.original_shape_data(&id, &OriginalShapeTarget::Base)?;
                match model.capture_deformer_original(&id, &data, source, &Default::default()) {
                    Ok(snapshot) => {
                        record.snapshot = Some(snapshot);
                        record.capture_error = None;
                    }
                    Err(status) => record.capture_error = Some(status.code),
                }
            }
            self.set_original(&id, record)?;
            changed = true;
        }
        Ok(changed)
    }

    fn set_original(&mut self, id: &str, record: DeformerOriginal) -> Result<(), Status> {
        if let Some(mut t) = self.transform(id).cloned() {
            t.original_shape = Some(record);
            self.replace_transform(t)
        } else {
            let mut b = self.bone(id).unwrap().clone();
            b.original_shape = Some(record.into());
            self.update_spatial_bone(b)
        }
    }
}
