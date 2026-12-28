//! Icons and actions shared by object-valued inspector fields.
use crate::{EditorView, authoring::AuthoringContext, t, ui::compact};
use gpui_kit::{
    assets::IconName,
    component::{Disableable, Icon, Sizable, button::Button},
    prelude::*,
    *,
};
use zipzi_editor_core::{ObjectKind as K, ObjectRef, PropertyKey};

pub(crate) fn target_kinds(key: PropertyKey) -> &'static [K] {
    match (key.object_kind(), key.name()) {
        (K::Mesh, "attached_to") => &[K::Bone, K::Slot, K::Deformer],
        (K::Deformer, "parent_id") => &[K::Bone, K::Deformer],
        (K::Bone, "parent_id") => &[K::Bone],
        (K::Mesh | K::Deformer, "part_id") | (K::PoseEntry | K::PoseLink, "target") => &[K::Part],
        (K::Parameter, "group_id") => &[K::ParameterGroup],
        (K::Slot, "setup_placeholder") => &[K::Placeholder],
        (K::ExpressionEntry, "target")
        | (K::PhysicsGroup, "input_parameter" | "output_parameter") => &[K::Parameter],
        (K::PhysicsGroup, "output_node") => &[K::PhysicsNode],
        (K::MotionRegistration, "registration_sound") => &[K::Attachment],
        _ => &[],
    }
}

pub(crate) fn bone_icon() -> Icon {
    Icon::default().data(include_bytes!("../../assets/icons/bone.svg"))
}

pub(crate) fn object_icon(kind: K) -> Icon {
    Icon::new(match kind {
        K::Bone => return bone_icon(),
        K::Slot => IconName::CircleDot,
        K::Part | K::ParameterGroup => IconName::Folder,
        K::Mesh => IconName::Grid2x2,
        K::RigConstraint => IconName::Link,
        K::Placeholder => IconName::SquareDashed,
        K::Parameter | K::ExpressionEntry => IconName::SlidersHorizontal,
        K::Expression => IconName::Shapes,
        K::Texture => IconName::Image,
        K::Deformer => {
            return Icon::default().data(include_bytes!("../../assets/icons/warp-visible.svg"));
        }
        _ => IconName::Layers,
    })
}

pub(crate) fn locate_button(
    key: &str,
    owner: WeakEntity<EditorView>,
    context: AuthoringContext,
    object: ObjectRef,
) -> Button {
    let label = t!("properties.locate_object");
    compact::field_action(Button::new(SharedString::from(format!("{key}-locate"))))
        .icon(IconName::Focus)
        .tooltip(label.clone())
        .accessibility_label(label)
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            _ = owner.update(cx, |v, cx| {
                v.locate_property_reference(context, object.clone(), w, cx)
            });
        })
}
pub(crate) fn clear_button(key: &str, disabled: bool) -> Button {
    let label = t!("properties.clear_reference");
    compact::field_action(Button::new(SharedString::from(format!("{key}-remove"))))
        .icon(IconName::X)
        .disabled(disabled)
        .tooltip(label.clone())
        .accessibility_label(label)
}

pub(crate) fn prefix(kind: K) -> AnyElement {
    object_icon(kind).xsmall().into_any_element()
}

pub(crate) fn suffix(locate: Option<Button>, clear: Option<Button>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .when_some(locate, |row, button| row.child(button))
        .when_some(clear, |row, button| row.child(button))
        .into_any_element()
}
