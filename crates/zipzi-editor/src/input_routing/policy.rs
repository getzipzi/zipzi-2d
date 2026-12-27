//! Routing policy over an immutable snapshot. No window/entity mutation or command execution.
use super::{CaptureCancelKey, InputTarget, LocalTarget};
use zipzi_editor_core::{CommandId, CommandScope, EffectiveBinding};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeyboardOwner {
    Editor,
    Text,
    Control,
}

#[derive(Clone, Copy, Default)]
pub(super) struct FocusFacts {
    pub blocked: bool,
    pub text_focused: bool,
    pub editor_focused: bool,
}
impl FocusFacts {
    fn owner(self) -> KeyboardOwner {
        if self.blocked {
            KeyboardOwner::Control
        } else if self.text_focused {
            KeyboardOwner::Text
        } else if self.editor_focused {
            KeyboardOwner::Editor
        } else {
            KeyboardOwner::Control
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct CaptureFacts {
    pub target: LocalTarget,
    pub cancel_key: CaptureCancelKey,
}

pub(super) struct KeyFacts {
    pub focus: FocusFacts,
    pub prefer_character_input: bool,
    pub held: bool,
    pub escape: bool,
    pub unmodified: bool,
    pub capture: Option<CaptureFacts>,
    pub hovered: Option<InputTarget>,
    pub focused: Option<InputTarget>,
}
impl KeyFacts {
    fn target(&self) -> Option<InputTarget> {
        self.capture
            .map(|capture| InputTarget::new(capture.target))
            .or(self.hovered)
            .or(self.focused)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum KeyDecision {
    Ignore,
    CancelCapture,
    Consume,
    Invoke {
        id: CommandId,
        target: Option<LocalTarget>,
    },
}

/// Key matching uses the host mapper. Scope filtering precedes matching;
/// the first applicable binding wins, including disabled commands and held non-repeat keys.
pub(super) fn decide(
    facts: &KeyFacts,
    bindings: &[EffectiveBinding],
    mut matches: impl FnMut(&EffectiveBinding) -> bool,
) -> KeyDecision {
    let keyboard = facts.focus.owner();
    if facts.prefer_character_input || keyboard == KeyboardOwner::Control {
        return KeyDecision::Ignore;
    }
    if facts.escape {
        if let Some(capture) = facts.capture {
            if capture.cancel_key == CaptureCancelKey::Escape {
                return KeyDecision::CancelCapture;
            }
        }
    }
    let target = facts.target();
    let text = keyboard == KeyboardOwner::Text;
    let object_target = facts
        .capture
        .map(|c| InputTarget::new(c.target))
        .or(facts.focused)
        .or(facts.hovered);
    // Keying writes to the focused selection only. Resolve it before a
    // disjoint shortcut under the pointer, even when the operation is disabled.
    if !text
        && facts.capture.is_none()
        && let Some(focused) = facts.focused
    {
        let id = match focused.local {
            LocalTarget::Viewport(_) => Some(CommandId::ViewportKeySelection),
            LocalTarget::Timeline(_) => Some(CommandId::TimelineKeySelection),
            LocalTarget::Panel(_) => None,
        };
        if let Some(id) = id
            && bindings.iter().any(|b| b.command == id && matches(b))
        {
            return if facts.held {
                KeyDecision::Consume
            } else {
                KeyDecision::Invoke {
                    id,
                    target: Some(focused.local),
                }
            };
        }
    }
    // Palette bindings are dispatched by GPUI at list focus. Reserve a matching
    // local key before the hovered viewport can take its disjoint binding.
    if !text
        && facts.capture.is_none()
        && matches!(
            facts.focused.map(|target| target.local),
            Some(LocalTarget::Panel(
                zipzi_editor_core::PanelKind::PartsTree
                    | zipzi_editor_core::PanelKind::Deformers
                    | zipzi_editor_core::PanelKind::Parameters
                    | zipzi_editor_core::PanelKind::Assets
                    | zipzi_editor_core::PanelKind::AnimationPose
            ))
        )
        && bindings.iter().any(|binding| {
            binding.command.spec().scope == CommandScope::Palette && matches(binding)
        })
    {
        return KeyDecision::Ignore;
    }
    // Entering a mode from the bone tree transfers focus, not the pointer.
    // Both exits must return that viewport to direct manipulation.
    if !text
        && facts.capture.is_none()
        && let Some(focused) = facts.focused.filter(|target| target.bone_transform)
    {
        let exit = if facts.escape && facts.unmodified {
            Some(CommandId::CancelGesture)
        } else {
            bindings
                .iter()
                .find(|b| b.command == CommandId::SelectTool && matches(b))
                .map(|b| b.command)
        };
        if let Some(id) = exit {
            return if facts.held {
                KeyDecision::Consume
            } else {
                KeyDecision::Invoke {
                    id,
                    target: Some(focused.local),
                }
            };
        }
    }
    let idle_escape = (facts.escape && facts.unmodified && !text)
        .then(|| target.and_then(|target| target.idle_escape))
        .flatten();
    let command = idle_escape.or_else(|| {
        bindings
            .iter()
            .find(|binding| {
                if matches!(
                    binding.command,
                    CommandId::ViewportKeySelection | CommandId::TimelineKeySelection
                ) {
                    return false;
                }
                if binding.command.draw_order_step().is_some() {
                    return !text
                        && facts.capture.is_none()
                        && object_target.is_some_and(|t| match t.local {
                            LocalTarget::Viewport(v) => {
                                v.kind == zipzi_editor_core::ViewportKind::Modeling
                            }
                            LocalTarget::Panel(
                                zipzi_editor_core::PanelKind::PartsTree
                                | zipzi_editor_core::PanelKind::BoneTree
                                | zipzi_editor_core::PanelKind::DrawOrder,
                            ) => true,
                            _ => false,
                        })
                        && matches(binding);
                }
                // Select All follows keyboard focus across the canvas and timeline.
                // A pointer parked over the other surface must not redirect it.
                let applicable = match binding.command.spec().scope {
                    CommandScope::Viewport
                        if binding.command.bone_transform().is_some()
                            || binding.command == CommandId::BoneKeyTransform =>
                    {
                        !text
                            && facts.capture.is_none()
                            && match object_target.map(|t| t.local) {
                                Some(LocalTarget::Viewport(_)) => {
                                    binding.command != CommandId::BoneKeyTransform
                                        || facts.focused.is_some()
                                }
                                Some(LocalTarget::Panel(
                                    zipzi_editor_core::PanelKind::BoneTree,
                                )) => binding.command.bone_transform().is_some(),
                                _ => false,
                            }
                    }
                    CommandScope::Viewport if binding.command == CommandId::SelectAll => {
                        !text
                            && matches!(
                                object_target.map(|t| t.local),
                                Some(LocalTarget::Viewport(_))
                            )
                    }
                    CommandScope::Window => true,
                    CommandScope::Document => !text,
                    CommandScope::Viewport => {
                        !text
                            && matches!(
                                target.map(|target| target.local),
                                Some(LocalTarget::Viewport(_))
                            )
                    }
                    CommandScope::Timeline => {
                        let timeline_target = if matches!(
                            binding.command,
                            CommandId::TimelineCopy
                                | CommandId::TimelinePaste
                                | CommandId::TimelineSelectAll
                        ) {
                            object_target
                        } else {
                            target
                        };
                        !text
                            && matches!(
                                timeline_target.map(|target| target.local),
                                Some(LocalTarget::Timeline(_))
                            )
                    }
                    CommandScope::Objects
                        if matches!(
                            binding.command,
                            CommandId::SetBoneParent | CommandId::StartIk
                        ) =>
                    {
                        !text
                            && facts.capture.is_none()
                            && matches!(
                                object_target.map(|t| t.local),
                                Some(
                                    LocalTarget::Viewport(_)
                                        | LocalTarget::Panel(
                                            zipzi_editor_core::PanelKind::BoneTree
                                        )
                                )
                            )
                    }
                    CommandScope::Objects => {
                        !text
                            && object_target.is_some_and(|t| match t.local {
                                LocalTarget::Viewport(_) => true,
                                LocalTarget::Panel(panel) => super::target::object_panel(panel),
                                _ => false,
                            })
                    }
                    CommandScope::Property | CommandScope::Palette => false,
                };
                applicable && matches(binding)
            })
            .map(|binding| binding.command)
    });
    match command {
        None => KeyDecision::Ignore,
        Some(id) if facts.held && !id.spec().repeat => KeyDecision::Consume,
        Some(id) => KeyDecision::Invoke {
            id,
            target: if id.spec().scope == CommandScope::Objects
                || id.bone_transform().is_some()
                || id == CommandId::BoneKeyTransform
                || matches!(
                    id,
                    CommandId::TimelineCopy
                        | CommandId::TimelinePaste
                        | CommandId::SelectAll
                        | CommandId::TimelineSelectAll
                ) {
                object_target
            } else {
                target
            }
            .map(|target| target.local),
        },
    }
}
