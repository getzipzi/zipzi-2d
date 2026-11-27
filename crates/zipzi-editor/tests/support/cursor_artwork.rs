pub fn hotspot(name: &str) -> gpui_kit::Point<u32> {
    let coordinate = if matches!(name, "rotate" | "scale-axis") {
        12
    } else {
        7
    };
    gpui_kit::point(coordinate, coordinate)
}

pub const ARTWORK: [(&str, &[u8]); 19] = [
    (
        "box-select",
        include_bytes!("../../assets/cursors/box-select.svg"),
    ),
    (
        "box-add",
        include_bytes!("../../assets/cursors/box-add.svg"),
    ),
    (
        "box-remove",
        include_bytes!("../../assets/cursors/box-remove.svg"),
    ),
    (
        "box-toggle",
        include_bytes!("../../assets/cursors/box-toggle.svg"),
    ),
    (
        "mesh-add",
        include_bytes!("../../assets/cursors/mesh-add.svg"),
    ),
    (
        "mesh-delete",
        include_bytes!("../../assets/cursors/mesh-delete.svg"),
    ),
    (
        "mesh-connect",
        include_bytes!("../../assets/cursors/mesh-connect.svg"),
    ),
    (
        "mesh-connect-new",
        include_bytes!("../../assets/cursors/mesh-connect-new.svg"),
    ),
    (
        "mesh-fix",
        include_bytes!("../../assets/cursors/mesh-fix.svg"),
    ),
    ("rotate", include_bytes!("../../assets/cursors/rotate.svg")),
    (
        "bone-length-0",
        include_bytes!("../../assets/cursors/bone-length-0.svg"),
    ),
    (
        "scale-axis",
        include_bytes!("../../assets/cursors/scale-axis.svg"),
    ),
    ("lasso", include_bytes!("../../assets/cursors/lasso.svg")),
    (
        "lasso-add",
        include_bytes!("../../assets/cursors/lasso-add.svg"),
    ),
    (
        "lasso-remove",
        include_bytes!("../../assets/cursors/lasso-remove.svg"),
    ),
    (
        "lasso-toggle",
        include_bytes!("../../assets/cursors/lasso-toggle.svg"),
    ),
    (
        "brush-select",
        include_bytes!("../../assets/cursors/brush-select.svg"),
    ),
    (
        "brush-add",
        include_bytes!("../../assets/cursors/brush-add.svg"),
    ),
    (
        "brush-remove",
        include_bytes!("../../assets/cursors/brush-remove.svg"),
    ),
];
