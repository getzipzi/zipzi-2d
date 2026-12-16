use serde::{Deserialize, Serialize};

/// Factory defaults and persisted viewport slot names. A template can be
/// shared by any number of independently saved layouts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutTemplate {
    Modeling,
    #[default]
    Animation,
}

impl LayoutTemplate {
    pub const ALL: [Self; 2] = [Self::Modeling, Self::Animation];
}

/// A window owns the layout. Editing targets and history belong to documents.
/// Keep the built-in string representation compatible with existing dock files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LayoutId {
    BuiltIn(LayoutTemplate),
    Named {
        id: uuid::Uuid,
        template: LayoutTemplate,
    },
}

impl Default for LayoutId {
    fn default() -> Self {
        Self::BuiltIn(LayoutTemplate::default())
    }
}

impl LayoutId {
    pub fn named(template: LayoutTemplate) -> Self {
        Self::Named {
            id: uuid::Uuid::new_v4(),
            template,
        }
    }
    pub fn template(self) -> LayoutTemplate {
        match self {
            Self::BuiltIn(template) | Self::Named { template, .. } => template,
        }
    }
}
