//! Continuous tracks keep execution order independently of timeline display
//! order. A use owns channel and fade metadata. Its curve owns the keys.
use super::*;
use crate::function::{Application, Call, Curve, Export, Target};
use crate::SharedVec;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct MotionCurveUse {
    pub call: Call,
    pub application: Application,
    pub definition: Arc<Curve>,
    pub fade_in: Option<f32>,
    pub fade_out: Option<f32>,
    pub extensions: BTreeMap<String, serde_json::Value>,
}

impl MotionCurveUse {
    pub fn export(&self) -> Export {
        Export {
            id: self.application.output_id.clone(),
            call_id: self.call.id.clone(),
            output_id: self.definition.output_id.clone(),
        }
    }

    fn from_track(track: MotionTrack, previous: Option<&Self>) -> Self {
        let target = match track.target {
            MotionTrackTarget::Parameter { parameter_id } => Target::Control {
                instance_id: crate::function::CHARACTER_INSTANCE.into(),
                input_id: parameter_id,
            },
            channel => Target::Motion { channel },
        };
        let call = previous.map(|p| p.call.clone()).unwrap_or_else(|| Call {
            id: track.id.clone(),
            function_id: format!("curve/{}", track.id),
            arguments: BTreeMap::from([("t".into(), "time".into())]),
            weights: None,
        });
        let definition = match previous {
            Some(p)
                if p.definition.initial == track.initial
                    && Arc::ptr_eq(&p.definition.segments, &track.segments) =>
            {
                p.definition.clone()
            }
            _ => Arc::new(Curve {
                input_id: "t".into(),
                output_id: "value".into(),
                initial: track.initial,
                segments: track.segments,
            }),
        };
        Self {
            call,
            definition,
            application: Application {
                id: track.id.clone(),
                output_id: track.id,
                target,
            },
            fade_in: track.fade_in,
            fade_out: track.fade_out,
            extensions: track.extensions,
        }
    }

    fn project(&self) -> MotionTrack {
        let target = match &self.application.target {
            Target::Control { input_id, .. } => MotionTrackTarget::Parameter {
                parameter_id: input_id.clone(),
            },
            Target::Motion { channel } => channel.clone(),
            _ => unreachable!("validated continuous channel"),
        };
        MotionTrack {
            id: self.application.id.clone(),
            target,
            initial: self.definition.initial.clone(),
            segments: self.definition.segments.clone(),
            fade_in: self.fade_in,
            fade_out: self.fade_out,
            extensions: self.extensions.clone(),
        }
    }
}

#[derive(Debug, Default)]
pub struct MotionCurves {
    pub(super) uses: Vec<MotionCurveUse>,
    projection: OnceLock<SharedVec<MotionTrack>>,
}
impl PartialEq for MotionCurves {
    fn eq(&self, other: &Self) -> bool {
        self.uses == other.uses
    }
}

impl MotionCurves {
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &MotionCurveUse> {
        self.uses.iter()
    }

    pub fn get(&self, id: &str) -> Option<&MotionCurveUse> {
        self.uses.iter().find(|u| u.application.id == id)
    }

    pub(super) fn project(&self) -> SharedVec<MotionTrack> {
        self.projection
            .get_or_init(|| self.iter().map(MotionCurveUse::project).collect())
            .clone()
    }

    pub(super) fn from_tracks(
        tracks: SharedVec<MotionTrack>,
        previous: Option<Arc<Self>>,
    ) -> Arc<Self> {
        // Fade and registration edits keep the entire shared block. A point
        // edit may detach the track list and just one segment allocation.
        if let Some(old) = &previous {
            if old
                .projection
                .get()
                .is_some_and(|v| std::ptr::eq(&**v, &*tracks))
            {
                return old.clone();
            }
        }
        let by_id: HashMap<_, _> = previous
            .iter()
            .flat_map(|set| set.iter())
            .map(|u| (u.application.id.as_str(), u))
            .collect();
        let uses = tracks
            .into_iter()
            .map(|track| {
                let old = by_id.get(track.id.as_str()).copied();
                MotionCurveUse::from_track(track, old)
            })
            .collect();
        Arc::new(Self {
            uses,
            projection: OnceLock::new(),
        })
    }
}
