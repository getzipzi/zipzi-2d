//! Workspace panel catalog shared by commands, menus and layout validation.
use crate::{CommandId, LayoutTemplate};

pub struct PanelSpec {
    pub kind: PanelKind,
    pub name: &'static str,
    pub command: Option<CommandId>,
    pub workspace: Option<LayoutTemplate>,
}

macro_rules! panels {
    ($(($kind:ident, $command:expr, $workspace:expr)),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum PanelKind { $($kind),* }
        pub const PANELS: &[PanelSpec] = &[$(PanelSpec {
            kind: PanelKind::$kind, name: stringify!($kind), command: $command,
            workspace: $workspace,
        }),*];
    };
}
use CommandId as C;
use LayoutTemplate::{Animation, Modeling};
panels! {
    (ModelingViewport, None, Some(Modeling)),
    (AnimationViewport, None, Some(Animation)),
    (PartsTree, Some(C::PartsTree), None),
    (DrawOrder, Some(C::DrawOrder), None),
    (Deformers, Some(C::Deformers), None),
    (BoneTree, Some(C::BoneTree), None),
    (Skins, Some(C::Skins), Some(Modeling)),
    (Constraints, Some(C::Constraints), None),
    (Properties, Some(C::Properties), None),
    (Relations, Some(C::Relations), Some(Modeling)),
    (Parameters, Some(C::Parameters), None),
    (Keyforms, Some(C::Keyforms), Some(Modeling)),
    (BlendShapes, Some(C::BlendShapes), Some(Modeling)),
    (Glue, Some(C::Glue), Some(Modeling)),
    (Pose, Some(C::Pose), Some(Modeling)),
    (Resources, Some(C::Resources), Some(Modeling)),
    (Assets, Some(C::Assets), None),
    (AnimationMotions, Some(C::Motions), Some(Animation)),
    (FunctionEditor, Some(C::FunctionEditor), None),
    (AnimationExpressions, Some(C::Expressions), Some(Animation)),
    (AnimationPhysics, Some(C::Physics), Some(Animation)),
    (AnimationPose, Some(C::Pose), Some(Animation)),
}
impl PanelSpec {
    pub fn available_in_layout(&self, workspace: LayoutTemplate) -> bool {
        // The dock factory retains two compatibility slot names. Both mount
        // the same surface, which is bound to the document's editing target.
        self.available(workspace) || !self.kind.is_viewport()
    }

    pub fn available(&self, workspace: LayoutTemplate) -> bool {
        self.workspace.is_none_or(|kind| kind == workspace)
    }
}
impl PanelKind {
    pub fn primary_viewport(workspace: LayoutTemplate) -> Self {
        match workspace {
            LayoutTemplate::Modeling => Self::ModelingViewport,
            LayoutTemplate::Animation => Self::AnimationViewport,
        }
    }
    pub fn is_viewport(self) -> bool {
        matches!(self, Self::ModelingViewport | Self::AnimationViewport)
    }

    pub const DOCUMENT_PANELS: [Self; 9] = [
        Self::DrawOrder,
        Self::Relations,
        Self::Keyforms,
        Self::BlendShapes,
        Self::Glue,
        Self::Pose,
        Self::Resources,
        Self::Skins,
        Self::Constraints,
    ];

    pub fn name(self) -> &'static str {
        self.spec().name
    }

    pub fn label(self) -> &'static str {
        self.spec().command.map_or(
            match self {
                Self::ModelingViewport => "dock.modeling_viewport",
                Self::AnimationViewport => "dock.animation_viewport",
                _ => "dock.canvas",
            },
            |command| command.spec().label,
        )
    }

    pub fn spec(self) -> &'static PanelSpec {
        PANELS.iter().find(|spec| spec.kind == self).unwrap()
    }
    pub fn from_name(name: &str) -> Option<Self> {
        PANELS
            .iter()
            .find(|spec| spec.name == name)
            .map(|spec| spec.kind)
    }
    pub fn for_command(command: CommandId, workspace: LayoutTemplate) -> Option<Self> {
        PANELS
            .iter()
            .find(|spec| spec.command == Some(command) && spec.available(workspace))
            .map(|spec| spec.kind)
    }
}

impl crate::Editor {
    pub fn panel_for_command(&self, command: CommandId) -> Option<PanelKind> {
        PanelKind::for_command(command, self.workspace()).or_else(|| {
            PANELS
                .iter()
                .find(|spec| {
                    spec.command == Some(command) && spec.available_in_layout(self.workspace())
                })
                .map(|spec| spec.kind)
        })
    }
}
