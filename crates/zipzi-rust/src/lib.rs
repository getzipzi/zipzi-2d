//! CPU skeletal playback for games. Build clips offline with the authoring
//! feature and share them between independent players. Frames borrow storage.
#![forbid(unsafe_code)]
#[cfg(feature = "authoring")]
mod authoring;
mod clip;
mod geometry;
mod rig;
mod tracks;
mod wire;

#[cfg(feature = "authoring")]
pub use authoring::*;
pub use clip::{RigClip, RigPlayer};
pub use geometry::{Draw, Frame};
pub use zipzi_contract::{
    document::MotionEvent,
    model::{Appearance, BlendMode, Status, Vec2},
};
pub use zipzi_eval::BoneWorld;
