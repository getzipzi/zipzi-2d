/// Highest version that stores the original binding and motion records.
/// Advancing the writer must not widen the legacy decoder's accepted range.
pub(crate) const LAST_LEGACY_DOCUMENT_VERSION: u64 = 48;
pub const FUNCTION_DOCUMENT_VERSION: u64 = 53;
pub const CURRENT_DOCUMENT_VERSION: u64 = LAST_LEGACY_DOCUMENT_VERSION;

mod decode;
mod encode;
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
mod view;
pub(crate) use encode::encode_state;
pub(crate) use state_decode::{decode_state, DecodedState};
