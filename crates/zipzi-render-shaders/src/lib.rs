//! Renderer sources assembled at build time. Backends opt into their own language.

/// wgpu entry points and shared blend equations.
#[cfg(feature = "wgsl")]
pub const WGSL: &str = concat!(
    include_str!(concat!(env!("OUT_DIR"), "/blend.wgsl")),
    "\n",
    include_str!("zipzi.wgsl"),
);

/// Native Metal entry points and translated blend equations.
#[cfg(feature = "msl")]
pub const MSL: &str = concat!(
    include_str!(concat!(env!("OUT_DIR"), "/blend.metal")),
    "\n",
    include_str!("zipzi.metal"),
);

/// Direct3D 11 entry points and translated blend equations.
#[cfg(feature = "hlsl")]
pub const HLSL: &str = concat!(
    include_str!(concat!(env!("OUT_DIR"), "/blend.hlsl")),
    "\n",
    include_str!("model.hlsl"),
);
