use super::*;
use crate::model_validation::motion_authoring::renew_motion_ids;
use zipzi_contract::document::NumericBinding;

impl ObjectClipboard {
    pub(super) fn copy_tracks(
        &self,
        builder: &mut DocumentBuilder,
        target: &str,
        out: &mut PasteOutcome,
    ) -> Result<(), Status> {
        let (source, _) = self.source.motion_track(&self.objects[0]).unwrap();
        let mut dest = builder
            .motion(target)
            .cloned()
            .ok_or_else(|| Status::error("MISSING_MOTION", target))?;
        builder.authoring_unlocked(target)?;
        let conflict = || Status::error("MOTION_TRACK_CONFLICT", &dest.name);
        let wanted: HashSet<_> = self.objects.iter().map(String::as_str).collect();
        for track in source.all_tracks().filter(|t| wanted.contains(t.id())) {
            if track
                .keys()
                .any(|key| key.time < 0. || key.time > dest.duration)
            {
                return Err(Status::error("MOTION_TRACK_DURATION", &dest.name));
            }
            if let MotionTrackView::Numeric(NumericBinding::Motion(t)) = track {
                if source.restricted_beziers != dest.restricted_beziers {
                    return Err(Status::error("MOTION_CURVE_MODE", &dest.name));
                }
                match &t.target {
                    MotionTrackTarget::Property {
                        key:
                            crate::function::PropertyKey::Parameter {
                                parameter: parameter_id,
                            },
                    } if builder.parameter(parameter_id).is_none() => {
                        return Err(Status::error("MISSING_PARAMETER", parameter_id))
                    }
                    MotionTrackTarget::Property {
                        key: crate::function::PropertyKey::PartOpacity { part: part_id },
                    } if builder.part(part_id).is_none() => {
                        return Err(Status::error("MISSING_PART", part_id))
                    }
                    MotionTrackTarget::Property {
                        key: crate::function::PropertyKey::MeshAppearance { mesh: mesh_id, .. },
                    } if builder.mesh(mesh_id).is_none() => {
                        return Err(Status::error("MISSING_MESH", mesh_id))
                    }
                    MotionTrackTarget::Unresolved { .. } => {
                        return Err(Status::error("INCOMPATIBLE_PASTE_TARGET", &t.id))
                    }
                    _ => {}
                }
                if t.target != MotionTrackTarget::Unspecified
                    && dest
                        .tracks
                        .iter()
                        .any(|existing| existing.target == t.target)
                {
                    return Err(conflict());
                }
            }
        }
        // Keep native payloads intact, including deform interpolation, then
        // renew the exact identity graph using the same path as whole clips.
        let mut fragment = source.clone();
        fragment.events = Default::default();
        fragment.tracks.retain(|t| wanted.contains(t.id.as_str()));
        fragment
            .track_order
            .retain(|id| wanted.contains(id.as_str()));
        if let Some(s) = &mut fragment.skeletal {
            let channels = Arc::make_mut(&mut s.channels);
            channels.scalars.retain(|t| wanted.contains(t.id.as_str()));
            channels
                .attachments
                .retain(|t| wanted.contains(t.id.as_str()));
            channels
                .physics_resets
                .retain(|_, t| wanted.contains(t.id.as_str()));
            channels
                .sequences
                .retain(|_, t| wanted.contains(t.id.as_str()));
            channels.warps.retain(|_, t| wanted.contains(t.id.as_str()));
            channels
                .deforms
                .retain(|_, t| wanted.contains(t.id.as_str()));
            channels
                .source_deforms
                .retain(|_, t| wanted.contains(t.id.as_str()));
            if !wanted.contains(channels.draw_order.id.as_str()) {
                channels.draw_order = Default::default();
            }
            if channels.timeline_ids().next().is_none() {
                fragment.skeletal = None;
            }
        }
        let original = fragment.child_ids().map(str::to_owned).collect::<Vec<_>>();
        renew_motion_ids(&mut fragment, dest.id.clone(), dest.name.clone(), |name| {
            builder
                .content
                .motions
                .ordered()
                .any(|c| c.skeletal.as_ref().is_some_and(|s| s.binding_name == name))
        });
        out.copied_ids.extend(
            original
                .into_iter()
                .zip(fragment.child_ids().map(str::to_owned)),
        );
        let order: Vec<_> = dest
            .all_tracks()
            .chain(fragment.all_tracks())
            .map(|t| t.id().to_owned())
            .collect();
        if !dest.track_order.is_empty() || !fragment.track_order.is_empty() {
            dest.track_order = dest.display_track_ids();
            dest.track_order.extend(fragment.display_track_ids());
        }
        dest.tracks.extend(fragment.tracks);
        if let Some(s) = fragment.skeletal {
            if let Some(existing) = &mut dest.skeletal {
                let channels = Arc::make_mut(&mut existing.channels);
                let incoming = Arc::unwrap_or_clone(s.channels);
                for t in incoming.scalars {
                    if channels
                        .scalars
                        .iter()
                        .any(|x| x.target == t.target && x.channel == t.channel)
                    {
                        return Err(conflict());
                    }
                    channels.scalars.push(t);
                }
                for t in incoming.attachments {
                    if channels.attachments.iter().any(|x| x.slot == t.slot) {
                        return Err(conflict());
                    }
                    channels.attachments.push(t);
                }
                if !incoming.draw_order.id.is_empty() {
                    if !channels.draw_order.id.is_empty() {
                        return Err(conflict());
                    }
                    channels.draw_order = incoming.draw_order;
                }
                macro_rules! append_tracks {
                    ($($field:ident),*)=>{$(
                        for (id,t) in incoming.$field {
                            if channels.$field.insert(id,t).is_some(){return Err(conflict());}
                        }
                    )*}
                }
                append_tracks!(physics_resets, sequences, warps, deforms, source_deforms);
            } else {
                dest.skeletal = Some(s);
            }
        }
        dest.set_execution_order(order.into_iter());
        builder.replace_authored_motion(dest)
    }
}
