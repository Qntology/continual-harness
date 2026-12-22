//! Shared enums, coordinates, plans and report types for Raon-PokePilot (no platform / model deps).

pub mod action;
pub mod coord;
pub mod report;
pub mod screen;
pub mod situation_router;

pub use action::*;
pub use coord::*;
pub use report::*;
pub use screen::*;
pub use situation_router::*;

/// Diagnostic split seed (development / tuning only).
pub const UI_NN_DIAG_SEED: u64 = 20260501;
/// Sealed hold-out seed; only reachable with `--release-seal`.
pub const UI_NN_HOLDOUT_SEED: u64 = 20261126;
/// Expected SHA-1 of the user's Emerald ROM (used only for identification, never embedded).
pub const EMERALD_ROM_SHA1: &str = "f3ae088181bf583e55daf962a92bb46f4f1d07b7";
