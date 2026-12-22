//! NMS: spatial dedup + pre-check/detour, tactical assignment, dependency DAGs, generation rules.

pub mod batch_accel;
pub mod dag;
pub mod engine;
pub mod ruleset;
pub mod spatial;
pub mod tactical;

pub use batch_accel::*;
pub use dag::*;
pub use engine::*;
pub use ruleset::*;
pub use spatial::*;
pub use tactical::*;
