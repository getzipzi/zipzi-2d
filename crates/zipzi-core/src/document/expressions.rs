use super::{ExpressionEntry, MotionClipView};
use crate::Status;
use serde::{ser::SerializeMap, Serialize, Serializer};
use serde_json::Value;
use std::{borrow::Cow, collections::BTreeMap, sync::Arc};
use zipzi_contract::document::ExpressionAsset as ExpressionPayload;

/// The expression owns its retained scene. Only parameter entries contribute to playback.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionAsset {
    pub id: String,
    pub name: String,
    pub file_type: Option<String>,
    pub fade_in: Option<f32>,
    pub fade_out: Option<f32>,
    pub entries: Vec<ExpressionEntry>,
    pub source_scene: Option<Arc<MotionClipView>>,
    pub extensions: BTreeMap<String, Value>,
    pub opaque_source_ids: Option<BTreeMap<String, String>>,
    pub opaque_source_content_hash: Option<String>,
}

impl ExpressionAsset {
    pub(crate) const SOURCE_SCENE_KEY: &'static str = "ZipziSourceScene";

    pub fn source_scene(&self) -> Option<&MotionClipView> {
        self.source_scene.as_deref()
    }

    pub fn source_scene_mut(&mut self) -> Option<&mut MotionClipView> {
        self.source_scene.as_mut().map(Arc::make_mut)
    }

    pub(crate) fn shares_source_scene(&self, other: &Self) -> bool {
        match (&self.source_scene, &other.source_scene) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    pub fn has_exp3_version_marker(&self) -> bool {
        self.extensions.get("Version").and_then(Value::as_u64) == Some(3)
    }

    pub fn has_extensions(&self) -> bool {
        self.extensions
            .iter()
            .any(|(key, value)| !(key == "Version" && value.as_u64() == Some(3)))
            || self
                .entries
                .iter()
                .any(|entry| !entry.extensions.is_empty())
    }
}

impl ExpressionAsset {
    /// Read the public authoring payload, including its optional embedded scene.
    pub fn from_authoring_payload(payload: ExpressionPayload) -> Result<Self, Status> {
        Self::decode_payload(payload, |id, value| {
            let clip=serde_json::from_value(value)
                .map_err(|_| Status::error("INVALID_EXPRESSION_SOURCE_SCENE", id))?;
            crate::state::project_motion(clip)
        })
    }

    /// Promote the reserved member to a typed scene using the file version's decoder.
    pub fn decode_payload(
        mut payload: ExpressionPayload,
        decode_scene: impl FnOnce(&str, Value) -> Result<MotionClipView, Status>,
    ) -> Result<Self, Status> {
        let source_scene = payload
            .extensions
            .remove(Self::SOURCE_SCENE_KEY)
            .map(|value| decode_scene(&payload.id, value).map(Arc::new))
            .transpose()?;
        Ok(Self::from_parts(payload, source_scene))
    }

    pub fn from_parts(payload: ExpressionPayload, source_scene: Option<Arc<MotionClipView>>) -> Self {
        Self {
            id: payload.id,
            name: payload.name,
            file_type: payload.file_type,
            fade_in: payload.fade_in,
            fade_out: payload.fade_out,
            entries: payload.entries,
            source_scene,
            extensions: payload.extensions,
            opaque_source_ids: payload.opaque_source_ids,
            opaque_source_content_hash: payload.opaque_source_content_hash,
        }
    }

    /// Encode the scene at the file boundary using the current native track layout.
    pub fn encode_payload(
        &self,
        encode_scene: impl FnOnce(&MotionClipView) -> Result<Value, Status>,
    ) -> Result<ExpressionPayload, Status> {
        let mut extensions = self.extensions.clone();
        if let Some(scene) = self.source_scene() {
            extensions.insert(Self::SOURCE_SCENE_KEY.into(), encode_scene(scene)?);
        }
        Ok(ExpressionPayload {
            id: self.id.clone(),
            name: self.name.clone(),
            file_type: self.file_type.clone(),
            fade_in: self.fade_in,
            fade_out: self.fade_out,
            entries: self.entries.clone(),
            extensions,
            opaque_source_ids: self.opaque_source_ids.clone(),
            opaque_source_content_hash: self.opaque_source_content_hash.clone(),
        })
    }

    /// Borrow the public payload so bounded queries can count it before allocating JSON.
    pub fn authoring_payload(&self) -> impl Serialize + '_ {
        #[derive(Serialize)]
        struct Payload<'a> {
            id: &'a str,
            name: &'a str,
            file_type: &'a Option<String>,
            fade_in: Option<f32>,
            fade_out: Option<f32>,
            entries: &'a [ExpressionEntry],
            extensions: PayloadExtensions<'a>,
            opaque_source_ids: &'a Option<BTreeMap<String, String>>,
            #[serde(skip_serializing_if = "Option::is_none")]
            opaque_source_content_hash: &'a Option<String>,
        }
        Payload {
            id: &self.id,
            name: &self.name,
            file_type: &self.file_type,
            fade_in: self.fade_in,
            fade_out: self.fade_out,
            entries: &self.entries,
            extensions: self.payload_extensions(),
            opaque_source_ids: &self.opaque_source_ids,
            opaque_source_content_hash: &self.opaque_source_content_hash,
        }
    }

    /// Retain the legacy JSON representation and map ordering for opaque content hashes.
    pub fn authoring_extensions(
        &self,
    ) -> Result<Cow<'_, BTreeMap<String, Value>>, serde_json::Error> {
        let Some(scene) = self.source_scene() else {
            return Ok(Cow::Borrowed(&self.extensions));
        };
        let mut fields = self.extensions.clone();
        fields.insert(Self::SOURCE_SCENE_KEY.into(), serde_json::to_value(scene)?);
        Ok(Cow::Owned(fields))
    }

    fn payload_extensions(&self) -> PayloadExtensions<'_> {
        PayloadExtensions {
            fields: &self.extensions,
            scene: self.source_scene(),
        }
    }
}

struct PayloadExtensions<'a> {
    fields: &'a BTreeMap<String, Value>,
    scene: Option<&'a MotionClipView>,
}

impl Serialize for PayloadExtensions<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_map(None)?;
        for (key, value) in self.fields {
            if key != ExpressionAsset::SOURCE_SCENE_KEY || self.scene.is_none() {
                fields.serialize_entry(key, value)?;
            }
        }
        if let Some(scene) = self.scene {
            fields.serialize_entry(ExpressionAsset::SOURCE_SCENE_KEY, &crate::state::authoring_motion(scene))?;
        }
        fields.end()
    }
}
