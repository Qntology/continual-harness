//! Vision front-end: integer-aligned tiles, 1-hop halo, capture guard, surface signatures.

pub mod align;
pub mod extractor;
pub mod guard;
pub mod halo;
pub mod patch_taps;
pub mod surface;

pub use align::*;
pub use extractor::*;
pub use guard::*;
pub use halo::*;
pub use patch_taps::*;
pub use surface::*;
