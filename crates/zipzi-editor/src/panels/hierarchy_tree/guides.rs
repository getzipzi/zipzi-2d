use super::filter::VisibleRow;
use crate::ui::compact::rem;
use gpui_kit::{component::ActiveTheme, prelude::*, *};
use std::rc::Rc;
use zipzi_editor_core::{ObjectKind, TreeNodeKind};

pub(super) const DISCLOSURE: f32 = 16.;

pub(super) fn indent(depth: usize) -> Rems {
    rem(4. + 8. * depth as f32)
}

pub(super) fn lines(rows: Rc<Vec<VisibleRow>>, index: usize) -> impl IntoElement {
    let depth = rows[index].depth;
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let theme = cx.theme();
            let rem_size = window.rem_size();
            let joint_x = |depth| {
                bounds.left()
                    + indent(depth).to_pixels(rem_size)
                    + rem(DISCLOSURE / 2.).to_pixels(rem_size)
            };
            let color = |row: &VisibleRow| {
                if row.node.kind == TreeNodeKind::Skeletal(ObjectKind::Bone) {
                    row.node
                        .bone_color
                        .map_or_else(
                            || crate::theme::object_icon(row.node.kind, theme),
                            |color| rgba(color).into(),
                        )
                        .opacity(0.8)
                } else {
                    theme.muted_foreground.opacity(0.6)
                }
            };
            let mid = bounds.center().y;
            let stroke = px(1.);
            let gap = rem(4.).to_pixels(rem_size);
            let row = &rows[index];
            let x = joint_x(depth);
            // Leave room for the disclosure chevron at the start of an open branch.
            if row.last_child.is_some() {
                window.paint_quad(fill(
                    Bounds::from_corners(point(x, mid + gap), point(x + stroke, bounds.bottom())),
                    color(row),
                ));
            }
            let mut child = index;
            while let Some(parent) = rows[child].parent {
                let ancestor = &rows[parent];
                let spine = joint_x(ancestor.depth);
                let continues = ancestor.last_child != Some(child);
                if child == index || continues {
                    let end = if continues {
                        bounds.bottom()
                    } else {
                        mid + stroke
                    };
                    window.paint_quad(fill(
                        Bounds::from_corners(
                            point(spine, bounds.top()),
                            point(spine + stroke, end),
                        ),
                        color(ancestor),
                    ));
                }
                if child == index {
                    let end = if row.has_children { x - gap } else { x };
                    window.paint_quad(fill(
                        Bounds::from_corners(point(spine + stroke, mid), point(end, mid + stroke)),
                        color(row),
                    ));
                }
                child = parent;
            }
        },
    )
    .absolute()
    .left_0()
    // Rows have a one-pixel focus border. Meet the next row across that border.
    .top(-px(1.))
    .bottom(-px(1.))
    .w(indent(depth) + rem(DISCLOSURE))
}
