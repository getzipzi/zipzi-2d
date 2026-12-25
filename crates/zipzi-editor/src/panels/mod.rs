pub(crate) mod bone_binding;
mod group_header;
mod hierarchy_tree;
pub(crate) use hierarchy_tree::RevealKind;
pub mod parameters;
pub mod properties;
mod sorting;
pub(crate) use sorting::open_resource_destination;
pub mod timeline;
pub(crate) mod toolbar;

pub use hierarchy_tree::HierarchyTreePanel;
pub use parameters::ParametersPanel;
pub use properties::PropertiesPanel;

pub mod document_panel;
pub use document_panel::DocumentPanel;

pub(crate) mod animation_feedback;
pub mod animation_panel;
