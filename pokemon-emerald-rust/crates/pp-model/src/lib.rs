//! Model layer: metric head (q768 . k_ui), dense patch head, Reflex / Cognitive resolution with safe fallbacks, VRAM budgeting.

pub mod budget;
pub mod candle_gpu;
pub mod dense_patch_head;
pub mod metric_head;
pub mod traits;

pub use budget::*;
pub use candle_gpu::*;
pub use dense_patch_head::*;
pub use metric_head::*;
pub use traits::*;
