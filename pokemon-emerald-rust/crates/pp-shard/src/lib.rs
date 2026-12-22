//! Binary shard codecs (little endian, 32-byte section aligned), bit-compatible with the
//! `premium-discount-distill` layout and the offline Python writer (`tools/distill/shard_io.py`).

pub mod audit;
pub mod codec;
pub mod mrl;

pub use audit::*;
pub use codec::*;
pub use mrl::*;
