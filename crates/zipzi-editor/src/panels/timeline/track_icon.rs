use super::*;
use crate::{authoring::constraints::Solver, ui::object_reference::object_icon};
use gpui_kit::component::Icon;
use zipzi_core::{
    document::MeshAppearanceChannel as Appearance,
    function::{FunctionDef, PropertyKey as Property, RotationChannel},
    skeleton::{BoneChannel, SlotColorChannel},
};
use zipzi_editor_core::{MeshColumn, ObjectKind, ParameterGridKind as Grid};

macro_rules! svg {
    ($name:literal) => {
        Icon::default().data(include_bytes!(concat!(
            "../../../assets/icons/",
            $name,
            ".svg"
        )))
    };
}

pub(super) fn badge(icon: Icon) -> Div {
    icon_slot(icon.xsmall())
}

fn icon_slot(icon: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(compact::rem(14.))
        .child(icon)
}

pub(super) fn curve() -> Icon {
    svg!("bezier-curve")
}

impl FunctionEditor {
    pub(super) fn track_color(&self, object: &zipzi_editor_core::ObjectRef, cx: &App) -> Hsla {
        use crate::theme::{self, ObjectColorKind as Kind};
        use zipzi_editor_core::TreeNodeKind as Tree;
        let host = self.owner.upgrade();
        let doc = host
            .as_ref()
            .and_then(|host| host.read(cx).editor.document());
        let kind = doc.and_then(|doc| Kind::object(doc, object));
        if let Some(color) = doc
            .and_then(|doc| doc.display_color(object))
            .or_else(|| kind?.preference(cx))
        {
            return theme::rgb8(color).into();
        }
        let node = match kind {
            Some(Kind::Mesh) => Tree::Mesh,
            Some(Kind::Warp) => Tree::WarpDeformer,
            Some(Kind::Rotation) => Tree::RotationDeformer,
            Some(Kind::Part | Kind::ParameterGroup) => return theme::modified(cx.theme()),
            Some(_) => Tree::Skeletal(object.kind),
            None => return cx.theme().primary,
        };
        theme::object_icon(node, cx.theme())
    }

    pub(super) fn timeline_icon(
        &self,
        id: &TimelineRowId,
        channel_id: Option<&TimelineChannelId>,
        cx: &App,
    ) -> AnyElement {
        use TimelineCategory as C;
        use TimelineRowId as R;
        let object = match id {
            R::Object(o) | R::Channel(TimelineChannelId::ObjectTrack { owner: o, .. }) => Some(o),
            R::Track(_) => match channel_id {
                Some(TimelineChannelId::ObjectTrack { owner, .. }) => Some(owner),
                _ => None,
            },
            _ => None,
        };
        if let Some(object) = object
            && let Some(host) = self.owner.upgrade()
            && let Some(node) = host
                .read(cx)
                .editor
                .document()
                .and_then(|doc| doc.tree_icon_node(object))
        {
            return icon_slot(crate::panels::hierarchy_tree::object_row_icon(&node, cx))
                .into_any_element();
        }
        let color = match id {
            R::Object(o) => self.track_color(o, cx),
            R::Group(Some(id)) => self.track_color(
                &zipzi_editor_core::ObjectRef::new(ObjectKind::ParameterGroup, id),
                cx,
            ),
            R::Category(C::Unresolved) | R::Channel(TimelineChannelId::Unresolved { .. }) => {
                cx.theme().danger
            }
            R::Events | R::Group(None) | R::Category(C::Parts) => {
                crate::theme::modified(cx.theme())
            }
            R::Channel(c) => c
                .object()
                .map_or(cx.theme().primary, |o| self.track_color(&o, cx)),
            R::Track(_) => channel_id
                .and_then(TimelineChannelId::object)
                .map_or(cx.theme().primary, |o| self.track_color(&o, cx)),
            _ => cx.theme().primary,
        };
        badge(timeline(id, channel_id).text_color(color)).into_any_element()
    }
}

fn timeline(id: &TimelineRowId, channel_id: Option<&TimelineChannelId>) -> Icon {
    use TimelineCategory as C;
    use TimelineRowId as R;
    match id {
        R::Parameters => object_icon(ObjectKind::Parameter),
        R::Object(o) => object_icon(o.kind),
        R::Group(_) | R::Category(C::Parts) => Icon::new(IconName::Folder),
        R::Category(C::Model) => Icon::new(IconName::Layers),
        R::Category(C::Unresolved) => Icon::new(IconName::TriangleAlert),
        R::Category(C::Skeletal) => Icon::new(IconName::Bone),
        R::Category(C::MeshDeforms) => svg!("mesh-edit"),
        R::Channel(c) => channel(c),
        R::Track(_) => channel_id.map_or_else(curve, channel),
        R::Events => svg!("track-event"),
    }
}

pub(super) fn channel(id: &TimelineChannelId) -> Icon {
    use TimelineChannelId as C;
    match id {
        C::Property(key) => property(key),
        C::PhysicsReset(_) => Solver::Physics.icon(),
        C::Model(_) => Icon::new(IconName::Layers),
        C::Skeletal(_) => Icon::new(IconName::Bone),
        C::ObjectTrack { owner, .. } => object_icon(owner.kind),
        C::Unresolved { .. } => Icon::new(IconName::TriangleAlert),
    }
}
fn appearance(c: &Appearance) -> Icon {
    match c {
        Appearance::Opacity => svg!("track-opacity"),
        _ => Icon::new(IconName::Blend),
    }
}

pub(super) fn property(key: &Property) -> Icon {
    use Property::*;
    match key {
        PartOrder { .. } | MeshOrder { .. } => Icon::new(IconName::ListOrdered),
        GlueIntensity { .. } | Constraint { .. } => Icon::new(IconName::Link),
        DeformerAppearance { channel, .. } | MeshAppearance { channel, .. } => appearance(channel),
        Rotation { channel, .. } => match channel {
            RotationChannel::OriginX => svg!("track-position-x"),
            RotationChannel::OriginY => svg!("track-position-y"),
            RotationChannel::Angle => Icon::new(IconName::RotateCcw),
            RotationChannel::Scale => Icon::new(IconName::Maximize),
            RotationChannel::ReflectX | RotationChannel::ReflectY => Icon::new(IconName::Repeat),
        },
        WarpPoints { .. } => svg!("warp-visible"),
        Parameter { .. } => object_icon(ObjectKind::Parameter),
        MeshGeometry { .. } => svg!("mesh-edit"),
        Bone { channel, .. } => match channel {
            BoneChannel::X => svg!("track-position-x"),
            BoneChannel::Y => svg!("track-position-y"),
            BoneChannel::Rotation => Icon::new(IconName::RotateCcw),
            BoneChannel::ScaleX | BoneChannel::ScaleY => Icon::new(IconName::Maximize),
            BoneChannel::ShearX | BoneChannel::ShearY => svg!("track-shear"),
            BoneChannel::ReflectX | BoneChannel::ReflectY => Icon::new(IconName::Repeat),
            channel => appearance(&channel.appearance().unwrap()),
        },
        SlotColor {
            channel: SlotColorChannel::Alpha,
            ..
        }
        | PartOpacity { .. }
        | ModelOpacity => svg!("track-opacity"),
        SlotColor { .. } => Icon::new(IconName::Blend),
        Selection { .. } => svg!("track-steps"),
    }
}

pub(super) fn grid(kind: &Grid) -> Icon {
    match kind {
        Grid::Ordinary => svg!("track-keyform"),
        Grid::Steps => svg!("track-steps"),
        Grid::Deform | Grid::Column(MeshColumn::Geometry) => svg!("mesh-edit"),
        Grid::Column(MeshColumn::DrawOrder) => Icon::new(IconName::ListOrdered),
        Grid::Appearance(c) | Grid::Column(MeshColumn::Appearance(c)) => appearance(c),
    }
}

pub(super) fn definition(def: &FunctionDef) -> Icon {
    use FunctionDef::*;
    match def {
        Curve(_) | Mapping(_) => curve(),
        Timeline(_) => Icon::new(IconName::Film),
        Composite(_) => Icon::new(IconName::GitBranch),
        Constant(_) => Icon::new(IconName::CircleDot),
        ScalarOp(_) => Solver::Function.icon(),
        Table(_) | SampleWeights(_) => Icon::new(IconName::Grid2x2),
        AutoEyeBlink(_) => Icon::new(IconName::Eye),
        RigSolver(_) | WeightConstraint(_) => Icon::new(IconName::Link),
        PhysicsRig(_) => Solver::Physics.icon(),
        PoseGroup(_) => Icon::new(IconName::Shapes),
        Steps(_) => svg!("track-steps"),
        PartGrid(_) | GlueGrid(_) | WarpGrid(_) | RotationGrid(_) | BoneGrid(_) => {
            svg!("track-keyform")
        }
        MappedAppearance(_) => Icon::new(IconName::Blend),
        Delta(_) => svg!("mesh-edit"),
    }
}
