//! One persistent entry per character port. The declaration and the corresponding
//! instance driver travel together in history, keyed by the original parameter ID.
use crate::function::{ControlDomain, Domain, Driver, Input};
use crate::Parameter;
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub(crate) struct CharacterInput {
    input: Input,
    driver: Driver,
    // Existing clients borrow &Parameter. A read cannot change the source,
    // net writes or identity of a frozen record.
    projection: OnceLock<Parameter>,
}

impl PartialEq for CharacterInput {
    fn eq(&self, other: &Self) -> bool {
        self.input == other.input && self.driver == other.driver
    }
}

impl From<Parameter> for CharacterInput {
    fn from(parameter: Parameter) -> Self {
        let (input, driver) = Input::from_parameter(parameter);
        Self {
            input,
            driver,
            projection: OnceLock::new(),
        }
    }
}

impl CharacterInput {
    pub(crate) fn parts(&self) -> (&Input, &Driver) {
        (&self.input, &self.driver)
    }

    pub(crate) fn id(&self) -> &str {
        &self.input.id
    }

    pub(crate) fn domain(&self) -> &ControlDomain {
        let Domain::Control(domain) = &self.input.domain else {
            unreachable!("character ports are constructed from controls")
        };
        domain
    }

    fn control(&self) -> (&String, crate::ParameterKind) {
        let Driver::Control {
            runtime_id,
            classification,
        } = &self.driver
        else {
            unreachable!("character ports are constructed from controls")
        };
        (runtime_id, *classification)
    }

    pub(crate) fn runtime_id(&self) -> &str {
        self.control().0
    }

    pub(crate) fn same_binding_domain(&self, other: &Self) -> bool {
        self.domain().minimum == other.domain().minimum
            && self.domain().maximum == other.domain().maximum
            && self.control().1 == other.control().1
    }

    pub(super) fn strings(&self) -> [&String; 3] {
        [&self.input.id, &self.input.name, self.control().0]
    }

    pub(crate) fn parameter(&self) -> &Parameter {
        self.projection.get_or_init(|| {
            self.input
                .parameter(&self.driver)
                .expect("character ports are constructed from controls")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{DocumentState, OwnedDocument, RecordChange, RecordDomain};
    use crate::{ParameterKind, PreviewValues};

    const ID: &str = "00000000-0000-4000-8000-000000000002";

    fn control() -> Parameter {
        Parameter {
            id: ID.into(),
            name: "Eye".into(),
            runtime_id: "EyeOpen".into(),
            minimum: 0.,
            maximum: 1.,
            default_value: 0.75,
            decimal_places: 7,
            repeat: true,
            ..Default::default()
        }
    }

    fn document() -> DocumentState {
        DocumentState::from_owned(OwnedDocument {
            id: "00000000-0000-4000-8000-000000000001".into(),
            parameters: vec![control()],
            ..Default::default()
        })
        .unwrap()
    }

    #[test]
    fn evaluation_reads_the_domain_without_constructing_a_parameter() {
        let doc = document();
        let source = doc.content.character_inputs.get(ID).unwrap();
        let mut frame = crate::DrawableFrame::default();
        for (pose, expected) in [
            (PreviewValues::new(), 0.75),
            (PreviewValues::from([(ID.into(), -0.75)]), 0.25),
        ] {
            assert!(crate::evaluate_frame(&doc, &pose, &mut frame).is_ok());
            assert_eq!(frame.parameters[0].value, expected);
        }
        assert!(source.projection.get().is_none());
        let projection = doc.parameter_by_runtime_id("EyeOpen").unwrap();
        assert_eq!(projection, &control());
        assert!(std::ptr::eq(projection, doc.parameter(ID).unwrap()));
        let mut builder = doc.builder();
        builder.replace_parameter(control()).unwrap();
        let unchanged = builder.freeze().unwrap();
        assert!(unchanged.writes.is_empty());
        assert_eq!(unchanged.state.content_id(), doc.content_id());
        assert!(std::ptr::eq(
            source,
            unchanged.state.content.character_inputs.get(ID).unwrap()
        ));
    }

    #[test]
    fn replacing_a_control_changes_one_record_and_preserves_older_snapshots() {
        let before = document();
        let mut builder = before.builder();
        let next = Parameter {
            kind: ParameterKind::BlendShape,
            runtime_id: "EyeClose".into(),
            name: "Close".into(),
            repeat: false,
            ..control()
        };
        builder.replace_parameter(next.clone()).unwrap();
        let frozen = builder.freeze().unwrap();
        let [write] = frozen.writes.records() else {
            panic!("expected one record")
        };
        assert_eq!(write.domain, RecordDomain::Parameter);
        assert_eq!(write.change, RecordChange::Replaced);
        assert_eq!(write.id, ID);
        let after = frozen.state;
        let (input, driver) = after.character_input(ID).unwrap();
        assert_eq!(input.name, "Close");
        assert_eq!(input.parameter(driver), Some(next.clone()));
        assert_eq!(after.parameter_by_runtime_id("EyeClose"), Some(&next));
        assert!(after.parameter_by_runtime_id("EyeOpen").is_none());
        assert_eq!(before.parameter_by_runtime_id("EyeOpen"), Some(&control()));
        let mut builder = after.builder();
        builder.remove_parameter(ID).unwrap();
        let removed = builder.freeze().unwrap().state;
        assert!(removed.character_input(ID).is_none());
        assert!(removed.parameter_by_runtime_id("EyeClose").is_none());
        assert!(removed.parameter_order().is_empty());
        assert_eq!(after.parameter_order(), [ID]);
    }
}
