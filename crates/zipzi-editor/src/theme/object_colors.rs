use super::*;
use zipzi_editor_core::{Document, ObjectKind, ObjectRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ObjectColorKind {
    Part,
    Mesh,
    Warp,
    Rotation,
    Bone,
    Slot,
    Placeholder,
    ControlShape,
    ParameterGroup,
}

impl ObjectColorKind {
    pub const ALL: [Self; 9] = [
        Self::Part,
        Self::Mesh,
        Self::Warp,
        Self::Rotation,
        Self::Bone,
        Self::Slot,
        Self::Placeholder,
        Self::ControlShape,
        Self::ParameterGroup,
    ];

    pub fn tree(kind: TreeNodeKind) -> Option<Self> {
        match kind {
            TreeNodeKind::Part => Some(Self::Part),
            TreeNodeKind::Mesh => Some(Self::Mesh),
            TreeNodeKind::WarpDeformer => Some(Self::Warp),
            TreeNodeKind::RotationDeformer => Some(Self::Rotation),
            TreeNodeKind::Skeletal(ObjectKind::Bone) => Some(Self::Bone),
            TreeNodeKind::Skeletal(ObjectKind::Slot) => Some(Self::Slot),
            TreeNodeKind::Skeletal(ObjectKind::Placeholder) => Some(Self::Placeholder),
            TreeNodeKind::Skeletal(ObjectKind::ControlShape) => Some(Self::ControlShape),
            _ => None,
        }
    }

    pub fn object(document: &Document, object: &ObjectRef) -> Option<Self> {
        use TreeNodeKind as T;
        Self::tree(match object.kind {
            ObjectKind::Part => T::Part,
            ObjectKind::Mesh => T::Mesh,
            ObjectKind::ParameterGroup => return Some(Self::ParameterGroup),
            ObjectKind::Deformer => {
                if document
                    .skeletal_document()
                    .transform(&object.id)
                    .is_some_and(|transform| transform.rotation().is_some())
                {
                    T::RotationDeformer
                } else {
                    T::WarpDeformer
                }
            }
            kind => T::Skeletal(kind),
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Part => "properties.type_Part",
            Self::Mesh => "properties.type_Mesh",
            Self::Warp => "properties.warp_deformer",
            Self::Rotation => "properties.rotation_deformer",
            Self::Bone => "properties.type_Bone",
            Self::Slot => "properties.type_Slot",
            Self::Placeholder => "properties.type_Placeholder",
            Self::ControlShape => "properties.type_ControlShape",
            Self::ParameterGroup => "properties.type_ParameterGroup",
        }
    }

    pub fn preference(self, cx: &App) -> Option<[u8; 3]> {
        cx.try_global::<crate::settings::Settings>()?
            .object_colors
            .get(&self)
            .copied()
    }

    pub fn swatch(self, cx: &App) -> Rgba {
        if let Some(color) = self.preference(cx) {
            return rgb8(color);
        }
        let theme = cx.theme();
        let colors = zipzi_editor_render::canvas_overlay::CanvasPalette::new(theme.is_dark());
        let [r, g, b, a] = match self {
            Self::Mesh | Self::Warp | Self::Rotation => colors.mesh,
            Self::Bone => return gpui_kit::rgba(zipzi_core::skeleton::BoneDisplay::DEFAULT_RGBA),
            Self::Part => return object_icon(TreeNodeKind::Part, theme).into(),
            Self::ParameterGroup => return theme.muted.into(),
            Self::Slot | Self::Placeholder | Self::ControlShape => {
                return object_icon(TreeNodeKind::Skeletal(ObjectKind::Slot), theme).into();
            }
        };
        Rgba { r, g, b, a }
    }
}

pub(crate) fn rgb8([r, g, b]: [u8; 3]) -> Rgba {
    rgb(u32::from_be_bytes([0, r, g, b]))
}

pub(crate) fn overlay_object_colors(
    cx: &App,
) -> zipzi_editor_render::canvas_overlay::ObjectOverlayColors {
    use ObjectColorKind as Kind;
    let color = |kind: Kind| {
        kind.preference(cx).map(|value| {
            let c = rgb8(value);
            [c.r, c.g, c.b, c.a]
        })
    };
    zipzi_editor_render::canvas_overlay::ObjectOverlayColors {
        mesh: color(Kind::Mesh),
        warp: color(Kind::Warp),
        rotation: color(Kind::Rotation),
        bone: color(Kind::Bone),
    }
}

pub(crate) fn to_rgb8(color: Rgba) -> [u8; 3] {
    [color.r, color.g, color.b].map(|channel| (channel * 255.).round() as u8)
}

pub(crate) fn tree_object_color(
    node: &zipzi_editor_core::TreeNode,
    model: Option<&zipzi_core::state::DocumentState>,
    cx: &App,
) -> Option<Hsla> {
    let (authored, opacity) = model.map_or((node.display_color, node.display_opacity), |model| {
        node.display_color_and_opacity(model)
    });
    let color = authored
        .or_else(|| ObjectColorKind::tree(node.kind)?.preference(cx))
        .or_else(|| {
            (node.kind == TreeNodeKind::Skeletal(ObjectKind::Bone) && opacity < 255).then(|| {
                let [r, g, b, _] = zipzi_core::skeleton::BoneDisplay::DEFAULT_RGBA.to_be_bytes();
                [r, g, b]
            })
        })?;
    let [r, g, b] = color;
    Some(gpui_kit::rgba(u32::from_be_bytes([r, g, b, opacity])).into())
}
