/// Highest version that stores the original binding and motion records.
/// Advancing the writer must not widen the legacy decoder's accepted range.
pub(crate) const LAST_LEGACY_DOCUMENT_VERSION: u64 = 48;
pub const FUNCTION_DOCUMENT_VERSION: u64 = 53;
pub const CALLABLE_DOCUMENT_VERSION: u64 = 54;
pub const CONTROL_DOCUMENT_VERSION: u64 = 55;
pub const STAGE_DOCUMENT_VERSION: u64 = 56;
pub const SCALAR_DOCUMENT_VERSION: u64 = 57;
pub const GRID_DOCUMENT_VERSION: u64 = 58;
pub const DELTA_MIX_DOCUMENT_VERSION: u64 = 59;
pub const CONSTRAINT_INPUT_DOCUMENT_VERSION: u64 = 60;
pub const AUTO_DRIVE_DOCUMENT_VERSION: u64 = 61;
pub const CURRENT_DOCUMENT_VERSION: u64 = AUTO_DRIVE_DOCUMENT_VERSION;

mod decode;
mod functions;
pub(crate) use functions::encode as encode_functions;
mod legacy_layout;
mod legacy_skeleton;
mod motion_tracks;
mod types;
mod v22;
mod validation;

pub use validation::validate_json_syntax;

mod state_decode;
// Only tests construct legacy archives for historical decoder coverage.
#[cfg(test)]
#[path = "../../tests/support/v48/encode.rs"]
mod encode;
#[cfg(test)]
#[path = "../../tests/support/v48/view.rs"]
mod view;
#[cfg(test)]
pub(crate) use encode::encode_state;
pub(crate) use state_decode::{decode_state, DecodedState};
