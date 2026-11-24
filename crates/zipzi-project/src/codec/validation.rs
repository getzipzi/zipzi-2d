use zipzi_core::Status;

pub fn validate_json_syntax(text: &str) -> Result<(), Status> {
    zipzi_contract::json::validate_json_syntax(text)
        .map_err(|e| Status::error("INVALID_PROJECT", e.to_string()))
}
