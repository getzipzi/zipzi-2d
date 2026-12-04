pub const CURRENT_DOCUMENT_VERSION: u64 = 47;

mod decode;
mod encode;
mod legacy_layout;
mod motion_tracks;
mod types;
mod v22;
mod validation;

pub use validation::validate_json_syntax;

mod state_decode;
mod view;
pub(crate) use encode::encode_state;
pub(crate) use state_decode::{DecodedState, decode_state};
