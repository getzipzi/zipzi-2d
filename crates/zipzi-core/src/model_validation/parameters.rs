use super::*;
impl Model<'_> {
    pub(crate) fn check_parameter_runtime_id(
        &self,
        except: Option<&str>,
        runtime_id: &str,
    ) -> Result<(), Status> {
        if runtime_id.is_empty() {
            return Err(Status::error("INVALID_ID", "runtime_id is empty"));
        }
        if let Some((id, _)) = self
            .content
            .character_inputs
            .iter()
            .find(|(id, p)| Some(id.as_str()) != except && p.runtime_id() == runtime_id)
        {
            return Err(Status::error(
                "DUPLICATE_RUNTIME_ID",
                format!("runtime_id duplicates {id}"),
            ));
        }
        if self.content.display_info.parameters.iter().flatten().any(|row| {
            matches!(row, CdiParameterEntry::Unresolved { runtime_id: id, .. } if id == runtime_id)
        }) {
            return Err(Status::error("DUPLICATE_RUNTIME_ID", "runtime_id collides with unresolved CDI parameter"));
        }
        Ok(())
    }
    pub(crate) fn validate_parameter(&self, p: &Parameter) -> Status {
        let status = Self::validate_parameter_record(p);
        if !status.is_ok() {
            return status;
        }
        self.check_parameter_runtime_id(Some(&p.id), &p.runtime_id)
            .err()
            .unwrap_or_else(Status::ok)
    }

    pub(crate) fn validate_parameter_record(p: &Parameter) -> Status {
        Self::validate_control(&p.id, &p.runtime_id, &p.into())
    }

    pub(crate) fn validate_control(
        id: &str,
        runtime_id: &str,
        p: &crate::function::ControlDomain,
    ) -> Status {
        if !valid_uuid(id) {
            return Status::error(
                "INVALID_ID",
                format!("{}: parameter requires a canonical UUID", id),
            );
        }
        if runtime_id.is_empty() {
            return Status::error("INVALID_ID", "runtime_id is empty");
        }
        if validate_parameter_range(p.minimum, p.maximum, p.default_value).is_err() {
            return Status::error(
                "INVALID_PARAMETER",
                format!(
                    "{}: require finite minimum < maximum and default in range",
                    id
                ),
            );
        }
        if p.decimal_places < 0 || p.decimal_places > 9 {
            return Status::error(
                "INVALID_PARAMETER",
                format!("{}.decimal_places must be 0..9", id),
            );
        }
        Status::ok()
    }
}
