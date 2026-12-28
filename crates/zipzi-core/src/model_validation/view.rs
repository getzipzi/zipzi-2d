use super::*;
pub(crate) enum RecordView<'a, T, S = T> {
    Projected(&'a HashMap<String, Arc<S>>, fn(&S) -> &Arc<T>),
    Shared(&'a HashMap<String, Arc<T>>),
}
impl<'a, T: 'a, S: 'a> RecordView<'a, T, S> {
    pub fn stored(&self, id: &str) -> Option<&'a S> {
        match self {
            Self::Projected(records, _) => records.get(id).map(AsRef::as_ref),
            Self::Shared(_) => None,
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Self::Shared(records) => records.len(),
            Self::Projected(records, _) => records.len(),
        }
    }

    pub fn get(&self, id: &str) -> Option<&'a T> {
        match self {
            Self::Shared(m) => m.get(id).map(Arc::as_ref),
            Self::Projected(m, view) => m.get(id).map(|v| view(v).as_ref()),
        }
    }
    pub fn contains_key(&self, id: &str) -> bool {
        match self {
            Self::Shared(m) => m.contains_key(id),
            Self::Projected(m, _) => m.contains_key(id),
        }
    }
    pub fn iter(&self) -> Box<dyn Iterator<Item = (&'a String, &'a T)> + 'a> {
        match self {
            Self::Shared(m) => Box::new(m.iter().map(|(id, v)| (id, v.as_ref()))),
            Self::Projected(m, view) => {
                let view = *view;
                Box::new(m.iter().map(move |(id, v)| (id, view(v).as_ref())))
            }
        }
    }
    pub fn values(&self) -> impl Iterator<Item = &'a T> + 'a {
        self.iter().map(|(_, v)| v)
    }
    pub fn keys(&self) -> Box<dyn Iterator<Item = &'a String> + 'a> {
        match self {
            Self::Shared(m) => Box::new(m.keys()),
            Self::Projected(m, _) => Box::new(m.keys()),
        }
    }
}
impl<'a, T: 'a, S: 'a> IntoIterator for &RecordView<'a, T, S> {
    type Item = (&'a String, &'a T);
    type IntoIter = Box<dyn Iterator<Item = Self::Item> + 'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
#[derive(Clone, Copy)]
pub(crate) struct AssetIds<'a>(pub &'a [String]);
impl AssetIds<'_> {
    pub fn contains_key(&self, id: &str) -> bool {
        self.0.iter().any(|v| v == id)
    }
}
#[derive(Clone)]
pub(crate) struct ModelContent<'a> {
    pub rig: Option<&'a Arc<crate::skeleton::Skeleton>>,
    pub bones: RecordView<'a, crate::skeleton::BoneRecord>,
    pub slots: RecordView<'a, crate::skeleton::Slot>,
    pub slot_owner_ids: &'a OnceLock<HashMap<String, String>>,
    pub source_canvas: Option<Canvas>,
    pub id: &'a String,
    pub image_availability: ImageAvailability<'a>,
    pub assets: AssetIds<'a>,
    pub parameter_order: &'a Vec<String>,
    pub part_order: &'a Vec<String>,
    pub transform_order: &'a Vec<String>,
    pub offscreen_order: &'a Vec<String>,
    pub blend_binding_order: &'a Vec<String>,
    pub hierarchy_order: &'a HierarchyOrder,
    pub character_inputs: RecordView<'a, crate::state::CharacterInput>,
    pub parts: RecordView<'a, Part>,
    pub transforms: RecordView<'a, Transform>,
    pub meshes: RecordView<'a, Mesh>,
    pub mesh_order: &'a Vec<String>,
    pub bindings: RecordView<'a, MeshBinding, crate::state::FunctionRecord<MeshBinding>>,
    pub binding_order: &'a Vec<String>,
    pub scene_bindings: RecordView<'a, SceneBinding, crate::state::FunctionRecord<SceneBinding>>,
    pub scene_binding_order: &'a Vec<String>,
    pub blend_key_tables:
        RecordView<'a, BlendShapeKeyTable, crate::state::FunctionRecord<BlendShapeKeyTable>>,
    pub blend_key_table_order: &'a Vec<String>,
    pub blend_constraints:
        RecordView<'a, BlendShapeConstraint, crate::state::FunctionRecord<BlendShapeConstraint>>,
    pub blend_constraint_order: &'a Vec<String>,
    pub blend_bindings:
        RecordView<'a, BlendShapeBinding, crate::state::FunctionRecord<BlendShapeBinding>>,
    pub glues: RecordView<'a, Glue, crate::state::FunctionRecord<Glue>>,
    pub glue_order: &'a Vec<String>,
    pub offscreens: RecordView<'a, Offscreen, crate::state::FunctionRecord<Offscreen>>,
    pub expression_order: &'a Vec<String>,
    pub draw_order_groups: &'a Option<Vec<crate::draw_order::DrawOrderGroup>>,
    pub expressions: RecordView<'a, ExpressionAsset, crate::state::FunctionRecord<ExpressionAsset>>,
    pub wiring: &'a crate::state::function_data::FunctionWiring,
    pub motion_order: &'a Vec<String>,
    pub motions: RecordView<'a, MotionClipView, crate::state::FunctionRecord<MotionClipView>>,
    pub motion_index: Option<&'a OnceLock<motion_authoring::MotionLookup>>,
    pub display_info: &'a DisplayInfo,
    pub editor_state: &'a EditorState,
    pub motion_groups: &'a Vec<MotionGroup>,
    pub motion_roots: &'a Vec<MotionRegistration>,
    pub pose: &'a Option<Arc<PoseAsset>>,
    pub physics: &'a Option<Arc<PhysicsAsset>>,
    pub model3_settings: &'a Model3Settings,
    pub package_attachments: &'a Vec<PackageAttachment>,
}

impl<T, S> Clone for RecordView<'_, T, S> {
    fn clone(&self) -> Self {
        match self {
            Self::Shared(m) => Self::Shared(m),
            Self::Projected(m, view) => Self::Projected(m, *view),
        }
    }
}
impl<T: Clone, S> RecordView<'_, T, S> {
    pub fn shared_clones(&self) -> HashMap<String, Arc<T>> {
        match self {
            Self::Shared(m) => (*m).clone(),
            Self::Projected(m, view) => m
                .iter()
                .map(|(id, v)| (id.clone(), view(v).clone()))
                .collect(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ImageAvailability<'a> {
    Shared(&'a HashMap<String, Arc<zipzi_contract::kernel::AssetRecord>>),
}
impl ImageAvailability<'_> {
    pub fn contains(&self, id: &str) -> bool {
        match self {
            Self::Shared(m) => m.get(id).is_some_and(|a| {
                matches!(
                    a.content,
                    zipzi_contract::kernel::AssetContent::Image { .. }
                )
            }),
        }
    }
}
