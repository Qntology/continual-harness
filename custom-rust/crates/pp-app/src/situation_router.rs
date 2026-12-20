//! Compatibility shim: the pure domain-neutral router lives in `pp-types` so
//! both the runtime (`pp-app`) and the static canary bench (`pp-bench`) can
//! share one implementation (no drift between gate and runtime).

pub use pp_types::situation_router::*;
