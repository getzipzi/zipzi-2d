//! Retained expression scenes are private motion instances. They are never
//! registered for playback. The ordered entries remain the expression result.
use super::*;
use zipzi_contract::document::ExpressionAsset as Payload;

#[derive(Debug, PartialEq)]
pub(crate) struct ExpressionSource {
    pub(super) payload: Payload,
    pub(super) scene: Option<Arc<FunctionRecord<MotionClip>>>,
}

impl FunctionPayload for ExpressionAsset {
    type Source = ExpressionSource;
    type Layout = Option<Arc<FunctionRecord<MotionClip>>>;

    fn into_source(self, previous: Self::Layout) -> ExpressionSource {
        let scene = self.source_scene.map(|value| {
            if let Some(old) = &previous {
                if Arc::ptr_eq(old.view(), &value) {
                    return old.clone();
                }
            }
            let old = previous.as_ref().and_then(|p| p.source_handle()).cloned();
            // A private scene's track IDs are local to its expression. Only
            // fresh definitions derive a scoped ID. Native IDs survive edits.
            let source = MotionSource::from_clip(Arc::unwrap_or_clone(value), old, Some(&self.id));
            Arc::new(FunctionRecord::Published {
                source: Arc::new(source),
                view: Default::default(),
            })
        });
        ExpressionSource {
            payload: Payload {
                id: self.id,
                name: self.name,
                file_type: self.file_type,
                fade_in: self.fade_in,
                fade_out: self.fade_out,
                entries: self.entries,
                extensions: self.extensions,
                opaque_source_ids: self.opaque_source_ids,
                opaque_source_content_hash: self.opaque_source_content_hash,
            },
            scene,
        }
    }

    fn project(source: &Self::Source) -> Self {
        Self::from_parts(
            source.payload.clone(),
            source.scene.as_ref().map(|s| s.view().clone()),
        )
    }
}

impl DocumentState {
    pub fn expression_motion_source(&self, id: &str) -> Option<&MotionSource> {
        self.content
            .expressions
            .get(id)?
            .source()?
            .scene
            .as_ref()?
            .source()
    }

    /// Expression fields without the private motion or legacy extension.
    pub fn expression_payload(&self, id: &str) -> Option<&Payload> {
        Some(&self.content.expressions.get(id)?.source()?.payload)
    }
}
