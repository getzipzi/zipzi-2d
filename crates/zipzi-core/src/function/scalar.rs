use super::*;
pub(super) use zipzi_eval::scalar::{validate, validate_call, MAX_OPERANDS};
pub(super) fn sample(
    id: &str,
    op: ScalarOp,
    input: impl Fn(usize) -> f32,
) -> Result<SampleValue, Status> {
    let value = zipzi_eval::scalar::sample(id, op, input)?;
    Ok(SampleValue::Scalar {
        unit: op.unit(),
        value,
    })
}
/// The sampler already identifies the leaf and (when relevant) its port.
pub(super) fn at(error: Status, path: &[String]) -> Status {
    if path.len() <= 1 {
        return error;
    }
    Status::error(
        &error.code,
        format!("{}/{}", path[..path.len() - 1].join("/"), error.message),
    )
}
