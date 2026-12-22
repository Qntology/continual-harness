use anyhow::Result;
use pp_types::Button;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Frame {
    pub seq: u64,
    pub w: u32,
    pub h: u32,
    pub rgb: Vec<u8>,
}

pub trait FrameSource {
    fn next_frame(&mut self) -> Result<Frame>;
}

pub trait InputSink {
    /// Queue buttons (already strictly validated). Returns raw server acknowledgement.
    fn send(&mut self, buttons: &[Button], source: &str) -> Result<Value>;
}

pub trait StateOracle {
    /// Privileged state: development oracle / evaluation only, never a pure-pixel runtime input.
    fn state(&mut self) -> Result<Value>;
}
