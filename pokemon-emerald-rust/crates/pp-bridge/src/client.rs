use crate::traits::*;
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use pp_types::{Button, GameTitle};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct QueueStatus {
    pub queue_empty: bool,
    pub queue_length: u64,
    #[serde(default)]
    pub action_frames_remaining: u64,
    #[serde(default)]
    pub release_frames_remaining: u64,
}

pub fn decode_png_rgb(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .context("decode png")?;
    let rgb = img.to_rgb8();
    Ok((rgb.width(), rgb.height(), rgb.into_raw()))
}

pub fn decode_b64_png(b64: &str) -> Result<(u32, u32, Vec<u8>)> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .context("base64")?;
    decode_png_rgb(&bytes)
}

/// Client for the unmodified `server/app.py` contract.
pub struct ContinualHarnessClient {
    pub base: String,
    pub title: GameTitle,
    agent: ureq::Agent,
    post_line: std::sync::Mutex<crate::post_line::PostLine>,
    ws: Option<tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>>,
}

impl ContinualHarnessClient {
    pub fn new(base: &str, title: GameTitle) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(30))
            .build();
        ContinualHarnessClient {
            base: base.trim_end_matches('/').to_string(),
            title,
            agent,
            post_line: Default::default(),
            ws: None,
        }
    }

    fn get_json(&self, path: &str) -> Result<Value> {
        let _span = crate::perf::span(path);
        let r = self
            .agent
            .get(&format!("{}{}", self.base, path))
            .call()
            .map_err(|e| anyhow!("GET {path}: {e}"))?;
        Ok(serde_json::from_str(&r.into_string()?)?)
    }

    fn post_json(&self, path: &str, body: &Value) -> Result<Value> {
        let _span = crate::perf::span(path);
        if let Some(host) = self.base.strip_prefix("http://") {
            let mut line = self.post_line.lock().map_err(|_| anyhow!("post line"))?;
            let (status, answer) = line
                .send(host, path, &body.to_string())
                .map_err(|e| anyhow!("POST {path}: {e:#}"))?;
            if status >= 400 {
                bail!("POST {path}: status code {status}: {answer}");
            }
            return Ok(serde_json::from_str(&answer)?);
        }
        let r = self
            .agent
            .post(&format!("{}{}", self.base, path))
            .set("Content-Type", "application/json")
            .send_string(&body.to_string())
            .map_err(|e| anyhow!("POST {path}: {e}"))?;
        Ok(serde_json::from_str(&r.into_string()?)?)
    }

    pub fn health(&self) -> Result<Value> {
        self.get_json("/health")
    }
    pub fn status(&self) -> Result<Value> {
        self.get_json("/status")
    }
    pub fn get_state(&self) -> Result<Value> {
        self.get_json("/state")
    }
    pub fn get_milestones(&self) -> Result<Value> {
        self.get_json("/milestones")
    }
    pub fn reset_milestones(&self) -> Result<Value> {
        self.post_json("/debug/reset_milestones", &json!({}))
    }
    pub fn queue_status(&self) -> Result<QueueStatus> {
        Ok(serde_json::from_value(self.get_json("/queue_status")?)?)
    }

    pub fn wait_queue_empty(&self, max_wait_ms: u64) -> Result<()> {
        let start = std::time::Instant::now();
        let mut empty_streak = 0u8;
        loop {
            let q = self.queue_status()?;
            if q.queue_empty
                && q.queue_length == 0
                && q.action_frames_remaining == 0
                && q.release_frames_remaining == 0
            {
                empty_streak += 1;
                if empty_streak >= 2 {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(12));
                continue;
            }
            empty_streak = 0;
            if start.elapsed().as_millis() as u64 >= max_wait_ms {
                bail!(
                    "queue wait timeout after {max_wait_ms}ms (len={})",
                    q.queue_length
                );
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn wait_queue_empty_hint(&self, max_wait_ms: u64, _expected_frames: u64) -> Result<()> {
        let _span = crate::perf::span("queue");
        let start = std::time::Instant::now();
        loop {
            let q = self.queue_status()?;
            if q.queue_empty
                && q.queue_length == 0
                && q.action_frames_remaining == 0
                && q.release_frames_remaining == 0
            {
                return Ok(());
            }
            if start.elapsed().as_millis() as u64 >= max_wait_ms {
                bail!(
                    "queue wait timeout after {max_wait_ms}ms (len={})",
                    q.queue_length
                );
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn get_frame_count(&self) -> Result<u64> {
        let v = self.get_json("/api/frame")?;
        Ok(v.get("frame_count").and_then(|c| c.as_u64()).unwrap_or(0))
    }

    /// `GET /api/frame` -> `{"frame": "<base64 png>"}`.
    pub fn frame_once(&self) -> Result<Frame> {
        let v = self.get_json("/api/frame")?;
        let b64 = v.get("frame").and_then(|f| f.as_str()).unwrap_or("");
        if b64.is_empty() {
            bail!("server returned an empty frame");
        }
        let (w, h, rgb) = decode_b64_png(b64)?;
        Ok(Frame {
            seq: v.get("frame_count").and_then(|c| c.as_u64()).unwrap_or(0),
            w,
            h,
            rgb,
        })
    }

    /// Strict validation: unknown strings and L/R on Red are errors, never rewritten.
    pub fn validate_buttons(&self, buttons: &[Button]) -> Result<()> {
        if buttons.is_empty() {
            bail!("no buttons");
        }
        for b in buttons {
            b.check_for(self.title).map_err(|e| anyhow!("{e}"))?;
        }
        Ok(())
    }

    /// `POST /action` (queues only; completion must be tracked separately).
    pub fn post_action(
        &self,
        buttons: &[Button],
        source: &str,
        speed: Option<&str>,
    ) -> Result<Value> {
        self.post_action_timed(buttons, source, speed, None, None)
    }

    /// `POST /action` with optional explicit `hold_frames` / `release_frames` overrides.
    pub fn post_action_timed(
        &self,
        buttons: &[Button],
        source: &str,
        speed: Option<&str>,
        hold_frames: Option<u32>,
        release_frames: Option<u32>,
    ) -> Result<Value> {
        self.validate_buttons(buttons)?;
        let names: Vec<&str> = buttons.iter().map(|b| b.as_str()).collect();
        let mut body = json!({
            "buttons": names,
            "speed": speed.unwrap_or("normal"),
            "source": source,
            "metadata": {}
        });
        if let Some(h) = hold_frames {
            body["hold_frames"] = json!(h);
        }
        if let Some(r) = release_frames {
            body["release_frames"] = json!(r);
        }
        self.post_json("/action", &body)
    }

    pub fn mcp_get_map_data(&self) -> Result<Value> {
        self.post_json("/mcp/get_map_data", &json!({}))
    }

    pub fn mcp_press_buttons(&self, buttons: &[Button], reasoning: &str) -> Result<Value> {
        self.validate_buttons(buttons)?;
        let names: Vec<&str> = buttons.iter().map(|b| b.as_str()).collect();
        self.post_json(
            "/mcp/press_buttons",
            &json!({"buttons": names, "reasoning": reasoning}),
        )
    }

    pub fn mcp_get_game_state(&self) -> Result<Value> {
        self.post_json("/mcp/get_game_state", &json!({}))
    }

    pub fn mcp_navigate_to(&self, x: i32, y: i32, reason: &str) -> Result<Value> {
        self.post_json(
            "/mcp/navigate_to",
            &json!({"x": x, "y": y, "reason": reason}),
        )
    }

    pub fn load_state(&self, filepath: &str) -> Result<Value> {
        self.post_json("/load_state", &json!({"filepath": filepath}))
    }

    pub fn save_state(&self, filepath: &str) -> Result<Value> {
        self.post_json("/save_state", &json!({"filepath": filepath}))
    }

    fn ws_url(&self) -> String {
        self.base.replacen("http://", "ws://", 1) + "/ws/frames"
    }

    fn ensure_ws(&mut self) -> Result<()> {
        if self.ws.is_none() {
            let (ws, _resp) =
                tungstenite::connect(self.ws_url()).map_err(|e| anyhow!("ws connect: {e}"))?;
            self.ws = Some(ws);
        }
        Ok(())
    }
}

impl FrameSource for ContinualHarnessClient {
    fn next_frame(&mut self) -> Result<Frame> {
        self.ensure_ws()?;
        loop {
            let msg = self
                .ws
                .as_mut()
                .unwrap()
                .read()
                .map_err(|e| anyhow!("ws read: {e}"))?;
            if let tungstenite::Message::Text(t) = msg {
                let v: Value = serde_json::from_str(t.as_str())?;
                let b64 = v.get("frame").and_then(|f| f.as_str()).unwrap_or("");
                if b64.is_empty() {
                    continue;
                }
                let (w, h, rgb) = decode_b64_png(b64)?;
                return Ok(Frame {
                    seq: v.get("frame_count").and_then(|c| c.as_u64()).unwrap_or(0),
                    w,
                    h,
                    rgb,
                });
            }
        }
    }
}

impl InputSink for ContinualHarnessClient {
    fn send(&mut self, buttons: &[Button], source: &str) -> Result<Value> {
        self.post_action(buttons, source, None)
    }
}

impl StateOracle for ContinualHarnessClient {
    fn state(&mut self) -> Result<Value> {
        self.mcp_get_game_state()
    }
}
