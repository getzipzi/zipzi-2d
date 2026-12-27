//! Stable destinations for property-level ordinary samples. Unbound
//! members write setup, independently of the other members' sample axes.
use super::{PropertyKey, PropertyScope};
use anyhow::{Result, anyhow, ensure};
use zipzi_core::{
    SceneKeyform, ShapeSamples, ShapeValue,
    function::{GridLayout, PropertyKey as Key},
    state::DocumentState,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShapeGroup {
    pub binding: String,
    pub samples: Option<Vec<String>>,
    pub fields: Vec<String>,
    /// Editing these fields requires reviewing every reader or isolating
    /// the application in the parameter timeline first.
    pub shared: Vec<String>,
}

impl PropertyScope {
    pub fn groups(&self) -> &[ShapeGroup] {
        match self {
            Self::Shape { groups } => groups,
            _ => &[],
        }
    }
    pub fn group(&self, field: &str) -> Option<&ShapeGroup> {
        self.groups()
            .iter()
            .find(|g| g.fields.iter().any(|s| s == field))
    }
    pub fn member_shared(&self, field: &str) -> bool {
        self.group(field)
            .is_some_and(|g| g.shared.iter().any(|f| f == field))
    }
    pub fn member_editable(&self, field: &str) -> bool {
        if matches!(self, Self::Shape { .. }) {
            self.group(field)
                .is_none_or(|g| g.samples.is_some() && !g.shared.iter().any(|f| f == field))
        } else {
            self.shape_editable()
        }
    }
    pub fn field_editable(&self, key: PropertyKey) -> bool {
        let name = key.name();
        match name {
            "multiply" | "screen" => ["r", "g", "b"]
                .iter()
                .any(|s| self.member_editable(&format!("{name}_{s}"))),
            "model_opacity" => self.member_editable("opacity"),
            _ => self.member_editable(name),
        }
    }
    pub(crate) fn read_groups(
        &self,
        model: &DocumentState,
        id: &str,
        mut read: impl FnMut(&ShapeSamples, usize) -> Result<()>,
    ) -> Result<()> {
        for group in self.groups() {
            let Some(samples) = &group.samples else {
                continue;
            };
            let changed = || anyhow!("Ordinary sample changed");
            let binding = model
                .scene_binding(&group.binding)
                .filter(|b| b.target_id() == id)
                .ok_or_else(changed)?;
            let slot = GridLayout::new(&binding.axes)
                .scene_slot(samples, &binding.track)
                .ok_or_else(changed)?;
            read(binding.track.properties().ok_or_else(changed)?, slot)?;
        }
        Ok(())
    }
    /// Return true for a stored sample, false for a setup write.
    pub(crate) fn stage(
        &self,
        forms: &mut Vec<(String, SceneKeyform)>,
        key: Key,
        value: ShapeValue,
    ) -> Result<bool> {
        let field = key
            .shape_field()
            .ok_or_else(|| anyhow!("Missing property field"))?;
        ensure!(
            !self.member_shared(field),
            "Review the shared output or isolate {field} in the parameter timeline"
        );
        ensure!(
            self.member_editable(field),
            "Select a stored sample for {field}"
        );
        let Some(g) = self.group(field) else {
            return Ok(false);
        };
        let samples = g
            .samples
            .clone()
            .ok_or_else(|| anyhow!("Missing sample for {field}"))?;
        forms.push((
            g.binding.clone(),
            SceneKeyform::Property {
                samples,
                key,
                value,
            },
        ));
        Ok(true)
    }
}
