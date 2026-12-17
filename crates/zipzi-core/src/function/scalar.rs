//! Scalar operators have no implicit drivers. Validate literals when linking,
//! and check the same bounds on computed operands before using them.
use super::*;

pub(super) const MAX_OPERANDS: usize = 5;

pub(super) fn validate(id: &str, op: ScalarOp) -> Result<(), Status> {
    match op {
        ScalarOp::Add { unit } | ScalarOp::Subtract { unit } | ScalarOp::Multiply { unit }
            if matches!(unit, Unit::Seconds | Unit::Weight) =>
        {
            Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", id))
        }
        ScalarOp::Periodic { preset } if !preset.valid() => {
            Err(Status::error("INVALID_FUNCTION_PERIOD", id))
        }
        ScalarOp::Constant { unit, value } if !unit.accepts(value) => {
            Err(Status::error("INVALID_FUNCTION_CONSTANT", id))
        }
        _ => Ok(()),
    }
}

pub(super) fn validate_call(call: &Call, op: ScalarOp) -> Result<(), Status> {
    let literal = |key: &str| match &call.arguments[key] {
        Argument::Constant { value, .. } => Some(*value),
        _ => None,
    };
    for (port, unit) in op.ports() {
        if literal(port).is_some_and(|x| !unit.accepts(x)) {
            return Err(Status::error(
                "INVALID_FUNCTION_CONSTANT",
                format!("{}/{}", call.id, port),
            ));
        }
    }
    match op {
        ScalarOp::Clamp { .. }
            if literal("min")
                .zip(literal("max"))
                .is_some_and(|(a, b)| a > b) =>
        {
            Err(interval(&call.id, "min/max"))
        }
        ScalarOp::Remap { .. }
            if literal("from")
                .zip(literal("to"))
                .is_some_and(|(a, b)| a == b) =>
        {
            Err(interval(&call.id, "from/to"))
        }
        _ => Ok(()),
    }
}

fn interval(id: &str, ports: &str) -> Status {
    Status::error("INVALID_FUNCTION_RANGE", format!("{id}/{ports}"))
}

fn lerp(a: f32, b: f32, k: f64) -> f32 {
    if k == 0. {
        a
    } else if k == 1. {
        b
    } else {
        // Avoid overflowing b-a for finite endpoints of opposite signs.
        (f64::from(a) + (f64::from(b) - f64::from(a)) * k) as f32
    }
}

pub(super) fn sample(
    id: &str,
    op: ScalarOp,
    input: impl Fn(usize) -> f32,
) -> Result<SampleValue, Status> {
    for (i, (name, unit)) in op.ports().enumerate() {
        if !unit.accepts(input(i)) {
            return Err(Status::error(
                "INVALID_FUNCTION_VALUE",
                format!("{id}/{name}"),
            ));
        }
    }
    let value = match op {
        ScalarOp::Periodic { preset } => preset.sample(input(0)),
        ScalarOp::Identity { .. } => input(0),
        ScalarOp::Constant { value, .. } => value,
        ScalarOp::Add { .. } => input(0) + input(1),
        ScalarOp::Subtract { .. } => input(0) - input(1),
        ScalarOp::Multiply { .. } => input(0) * input(1),
        ScalarOp::Min { .. } => input(0).min(input(1)),
        ScalarOp::Max { .. } => input(0).max(input(1)),
        ScalarOp::Lerp { .. } => lerp(input(0), input(1), f64::from(input(2))),
        ScalarOp::Clamp { .. } => {
            let (lo, hi) = (input(1), input(2));
            if lo > hi {
                return Err(interval(id, "min/max"));
            }
            input(0).clamp(lo, hi)
        }
        ScalarOp::Remap { .. } => {
            let (from, to) = (f64::from(input(1)), f64::from(input(2)));
            if from == to {
                return Err(interval(id, "from/to"));
            }
            let k = ((f64::from(input(0)) - from) / (to - from)).clamp(0., 1.);
            lerp(input(3), input(4), k)
        }
    };
    if !value.is_finite() {
        return Err(Status::error("NON_FINITE", id));
    }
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
