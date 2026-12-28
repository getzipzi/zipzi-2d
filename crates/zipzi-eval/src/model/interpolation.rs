use super::*;

fn average(a: f32, b: f32) -> f32 {
    0.5 * a + 0.5 * b
}

fn rgb(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| average(a[i], b[i]))
}

fn commands(dst: &mut Vec<Command>, left: &[Command], right: &[Command]) -> bool {
    dst.clear();
    if left.len() != right.len() {
        return false;
    }
    for (a, b) in left.iter().zip(right) {
        if a.mesh != b.mesh || a.image != b.image || a.range != b.range {
            return false;
        }
        dst.push(Command {
            mesh: a.mesh,
            image: a.image,
            range: a.range.clone(),
            clipped: None,
            appearance: Appearance {
                opacity: average(a.appearance.opacity, b.appearance.opacity),
                multiply: rgb(a.appearance.multiply, b.appearance.multiply),
                screen: rgb(a.appearance.screen, b.appearance.screen),
            },
            dark: rgb(a.dark, b.dark),
        });
    }
    true
}

impl Output {
    // Both endpoints come from the same actor. Only publish the scratch
    // buffer if every draw and mask has the same vertex correspondence.
    pub(in crate::model) fn midpoint(&mut self, model: &CompiledModel, a: &Self, b: &Self) -> bool {
        if a.positions.len() != b.positions.len() || !a.clipped.is_empty() || !b.clipped.is_empty()
        {
            return false;
        }
        match (&a.fixed, &b.fixed) {
            (Some(left), Some(right)) if Arc::ptr_eq(left, right) && a.images == b.images => {
                self.fixed = Some(left.clone());
                self.images.clone_from(&a.images);
            }
            (None, None) => {
                self.fixed = None;
                if !commands(&mut self.commands, &a.commands, &b.commands) {
                    return false;
                }
            }
            _ => return false,
        }
        if !commands(&mut self.dependencies, &a.dependencies, &b.dependencies) {
            return false;
        }
        match (&a.controls, &b.controls) {
            (None, None) => self.controls = None,
            (Some(left), Some(right))
                if left.scene.groups == right.scene.groups
                    && left.scene.parents == right.scene.parents =>
            {
                let v = self.controls.get_or_insert_with(Default::default);
                // Held keys and pulses can move geometry without a layout change.
                // Allow small deviations from clamping and physics rounding.
                const STEP_TOLERANCE: f32 = 0.05;
                if v.parameters.len() != model.parameters().len() {
                    return false;
                }
                if model.parameters().iter().enumerate().any(|(i, p)| {
                    let (a, m, b) = (left.parameters[i], v.parameters[i], right.parameters[i]);
                    (a == b || m == a || m == b)
                        && (m - average(a, b)).abs() > (p.maximum - p.minimum) * STEP_TOLERANCE
                }) {
                    return false;
                }
                v.model = average(left.model, right.model);
                v.scene.groups.clone_from(&left.scene.groups);
                v.scene.parents.clone_from(&left.scene.parents);
            }
            _ => return false,
        }
        self.positions.clear();
        self.positions.extend(
            a.positions
                .iter()
                .zip(&b.positions)
                .map(|(a, b)| Vec2::new(average(a.x, b.x), average(a.y, b.y))),
        );
        true
    }
}
