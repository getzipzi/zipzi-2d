//! Host-selected keyboard policy. Expand semantic modifiers before using a
//! platform keyboard mapper, so pure tests do not depend on GPUI's build target.
use crate::CommandId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutPlatform {
    Macos,
    Windows,
    Linux,
}

#[derive(Clone, Copy, Debug)]
pub struct KeyboardPolicy {
    pub platform: ShortcutPlatform,
    pub secondary: &'static str,
    pub reserved: &'static [&'static str],
    pub text_editing: &'static [&'static str],
    pub additional_defaults: &'static [(CommandId, &'static str)],
}

impl KeyboardPolicy {
    pub const fn for_platform(platform: ShortcutPlatform) -> Self {
        use ShortcutPlatform::*;
        match platform {
            Macos => Self {
                platform,
                secondary: "cmd",
                reserved: &["cmd-h", "cmd-alt-h", "cmd-m"],
                text_editing: &[
                    "secondary-z",
                    "secondary-shift-z",
                    "secondary-c",
                    "secondary-v",
                    "secondary-x",
                    "secondary-a",
                    "ctrl-a",
                    "ctrl-e",
                    "ctrl-b",
                    "ctrl-f",
                    "ctrl-p",
                    "ctrl-n",
                    "ctrl-d",
                    "ctrl-h",
                    "ctrl-k",
                    "ctrl-y",
                    "ctrl-t",
                ],
                additional_defaults: &[],
            },
            Windows => Self {
                platform,
                secondary: "ctrl",
                reserved: &["alt-f4", "cmd-l", "ctrl-alt-delete"],
                text_editing: &[
                    "secondary-z",
                    "secondary-shift-z",
                    "secondary-c",
                    "secondary-v",
                    "secondary-x",
                    "secondary-a",
                    "ctrl-y",
                    "ctrl-left",
                    "ctrl-right",
                    "ctrl-backspace",
                    "ctrl-delete",
                    "ctrl-home",
                    "ctrl-end",
                ],
                additional_defaults: &[(CommandId::Redo, "ctrl-y")],
            },
            Linux => Self {
                platform,
                secondary: "ctrl",
                reserved: &["alt-f4", "cmd-l", "ctrl-alt-delete"],
                text_editing: &[
                    "secondary-z",
                    "secondary-shift-z",
                    "secondary-c",
                    "secondary-v",
                    "secondary-x",
                    "secondary-a",
                    "ctrl-left",
                    "ctrl-right",
                    "ctrl-backspace",
                    "ctrl-delete",
                    "ctrl-home",
                    "ctrl-end",
                ],
                additional_defaults: &[],
            },
        }
    }

    /// Canonicalize modifier aliases only. Key names, symbols and keyboard
    /// layout normalization are still the host mapper's responsibility.
    pub fn expand(&self, source: &str) -> String {
        let mut remaining = source;
        let mut flags = [false; 5]; // fn, control, alt, platform, shift
        while let Some((prefix, rest)) = remaining.split_once('-') {
            let prefix = prefix.to_ascii_lowercase();
            let modifier = if prefix == "secondary" {
                self.secondary
            } else {
                &prefix
            };
            let index = match modifier {
                "fn" => 0,
                "ctrl" => 1,
                "alt" => 2,
                "cmd" | "super" | "win" => 3,
                "shift" => 4,
                _ => break,
            };
            flags[index] = true;
            remaining = rest;
        }
        let mut result = String::new();
        for (flag, name) in flags
            .into_iter()
            .zip(["fn-", "ctrl-", "alt-", "cmd-", "shift-"])
        {
            if flag {
                result.push_str(name);
            }
        }
        result.push_str(remaining);
        result
    }
}

/// Local actions are owned by a gesture or a focused control. They are not
/// remappable commands. Only reserve keys where the two routes can compete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalShortcut {
    Nudge,
    NudgeShift,
    NudgeAlt,
    NudgeBoth,
    ConfirmBones,
    FinishPath,
    Cancel,
    TreeNavigation,
    TreeExtend,
    InputStep,
    InputConfirm,
    ContextMenu,
}

impl LocalShortcut {
    pub const ALL: &[Self] = &[
        Self::Nudge,
        Self::NudgeShift,
        Self::NudgeAlt,
        Self::NudgeBoth,
        Self::ConfirmBones,
        Self::FinishPath,
        Self::Cancel,
        Self::TreeNavigation,
        Self::TreeExtend,
        Self::InputStep,
        Self::InputConfirm,
        Self::ContextMenu,
    ];

    pub fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Nudge => &["left", "right", "up", "down"],
            Self::NudgeShift => &["shift-left", "shift-right", "shift-up", "shift-down"],
            Self::NudgeAlt => &["alt-left", "alt-right", "alt-up", "alt-down"],
            Self::NudgeBoth => &[
                "alt-shift-left",
                "alt-shift-right",
                "alt-shift-up",
                "alt-shift-down",
            ],
            Self::ConfirmBones => &["enter", "space"],
            Self::FinishPath => &["enter"],
            Self::Cancel => &["escape"],
            Self::TreeNavigation => &["up", "down", "left", "right", "home", "end", "enter"],
            Self::TreeExtend => &[
                "shift-up",
                "shift-down",
                "shift-home",
                "shift-end",
                "shift-enter",
            ],
            Self::InputStep => &["up", "down", "shift-up", "shift-down"],
            Self::InputConfirm => &["enter", "escape"],
            Self::ContextMenu => &["shift-f10"],
        }
    }

    pub(crate) fn competes_with(self, id: CommandId) -> bool {
        use crate::CommandScope::*;
        let scope = id.spec().scope;
        match self {
            Self::Nudge | Self::NudgeShift | Self::NudgeAlt | Self::NudgeBoth => {
                matches!(scope, Viewport | Objects | Document | Window)
            }
            // During bone picking Space confirms in the viewport before playback.
            Self::ConfirmBones => {
                id != CommandId::PlayPause
                    && matches!(scope, Viewport | Objects | Document | Window)
            }
            Self::FinishPath => scope != Property,
            Self::Cancel => !matches!(id, CommandId::CancelGesture | CommandId::CancelProperty),
            Self::TreeNavigation | Self::TreeExtend => {
                matches!(scope, Palette | Objects | Document | Window)
                    || id.bone_transform().is_some()
            }
            Self::InputStep | Self::InputConfirm => {
                scope == Window
                    || (scope == Property
                        && !matches!(id, CommandId::CommitProperty | CommandId::CancelProperty))
            }
            Self::ContextMenu => true,
        }
    }

    pub(crate) fn normalized_keys(
        normalize: &impl Fn(&str) -> anyhow::Result<String>,
    ) -> anyhow::Result<Vec<(String, LocalShortcut)>> {
        let mut keys = Vec::new();
        for &action in LocalShortcut::ALL {
            for key in action.keys() {
                keys.push((normalize(key)?, action));
            }
        }
        Ok(keys)
    }
}

impl crate::NudgeDirection {
    pub fn from_key(key: &str) -> Option<Self> {
        LocalShortcut::Nudge
            .keys()
            .iter()
            .zip([Self::Left, Self::Right, Self::Up, Self::Down])
            .find_map(|(&name, direction)| (key == name).then_some(direction))
    }
}

/// An invalid binding. Unlike a skipped preset default, it rejects the config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutCollision {
    Local {
        key: String,
        command: CommandId,
        local: LocalShortcut,
    },
    Commands {
        key: String,
        first: CommandId,
        second: CommandId,
    },
}

impl std::fmt::Display for ShortcutCollision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Local {
                key,
                command,
                local,
            } => write!(f, "Shortcut conflict: {key} ({command:?}, {local:?})"),
            Self::Commands { key, first, second } => {
                write!(f, "Shortcut conflict: {key} ({first:?}, {second:?})")
            }
        }
    }
}
impl std::error::Error for ShortcutCollision {}
