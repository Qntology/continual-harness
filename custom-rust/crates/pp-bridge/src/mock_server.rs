//! In-process loopback mock of the `server/app.py` surface used by the bridge (tests / `original-bridge` bench).
//! Simulates a 16px-tile world: a white tile (the player) moves on direction buttons, an invisible wall
//! blocks one cell (frame stays unchanged), other buttons never change the frame.

use base64::Engine;
use pp_types::GameTitle;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Debug)]
struct MockState {
    title: GameTitle,
    queue: VecDeque<String>,
    current: Option<String>,
    px: u32,
    py: u32,
    wall: (u32, u32),
    frame_count: u64,
    received: Vec<String>,
}

pub struct MockServer {
    pub addr: String,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<MockState>>,
    handles: Vec<JoinHandle<()>>,
}

fn dims(t: GameTitle) -> (u32, u32) {
    match t {
        GameTitle::Red => (160, 144),
        _ => (240, 160),
    }
}

fn render_png(st: &MockState) -> Vec<u8> {
    let (w, h) = dims(st.title);
    let mut img = image::RgbImage::from_pixel(w, h, image::Rgb([60, 60, 60]));
    // a faint checker so luma deltas are measurable
    for y in 0..h {
        for x in 0..w {
            if ((x / 16) + (y / 16)) % 2 == 0 {
                img.put_pixel(x, y, image::Rgb([70, 70, 70]));
            }
        }
    }
    for y in st.py * 16..(st.py * 16 + 16).min(h) {
        for x in st.px * 16..(st.px * 16 + 16).min(w) {
            img.put_pixel(x, y, image::Rgb([250, 250, 250]));
        }
    }
    let mut out = vec![];
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn apply(st: &mut MockState, b: &str) {
    let (cols, rows) = {
        let (w, h) = dims(st.title);
        (w / 16, h / 16)
    };
    let (mut nx, mut ny) = (st.px as i32, st.py as i32);
    match b {
        "UP" => ny -= 1,
        "DOWN" => ny += 1,
        "LEFT" => nx -= 1,
        "RIGHT" => nx += 1,
        _ => return,
    }
    if nx < 0
        || ny < 0
        || nx as u32 >= cols
        || ny as u32 >= rows
        || (nx as u32, ny as u32) == st.wall
    {
        return;
    }
    st.px = nx as u32;
    st.py = ny as u32;
}

impl MockServer {
    pub fn start(title: GameTitle) -> MockServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(MockState {
            title,
            queue: VecDeque::new(),
            current: None,
            px: 3,
            py: 4,
            wall: (6, 4),
            frame_count: 1,
            received: vec![],
        }));
        let mut handles = vec![];

        // emulator tick
        {
            let (stop, state) = (stop.clone(), state.clone());
            handles.push(thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    {
                        let mut s = state.lock().unwrap();
                        s.frame_count += 1;
                        if s.current.is_some() {
                            s.current = None; // button finished on this tick
                        } else if let Some(b) = s.queue.pop_front() {
                            apply(&mut s, &b);
                            s.current = Some(b);
                        }
                    }
                    thread::sleep(Duration::from_millis(8));
                }
            }));
        }
        // acceptor
        {
            let (stop, state) = (stop.clone(), state.clone());
            handles.push(thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let (st, stp) = (state.clone(), stop.clone());
                            thread::spawn(move || {
                                let _ = handle(stream, st, stp);
                            });
                        }
                        Err(_) => thread::sleep(Duration::from_millis(5)),
                    }
                }
            }));
        }
        MockServer {
            addr,
            stop,
            state,
            handles,
        }
    }

    pub fn received_buttons(&self) -> Vec<String> {
        self.state.lock().unwrap().received.clone()
    }
    pub fn player_cell(&self) -> (u32, u32) {
        let s = self.state.lock().unwrap();
        (s.px, s.py)
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
    }
}

fn read_request(stream: &mut TcpStream) -> std::io::Result<(String, String, Vec<u8>, bool)> {
    let mut buf = vec![];
    let mut tmp = [0u8; 2048];
    let header_end;
    loop {
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = p + 4;
            break;
        }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("").to_string();
    let mut it = first.split_whitespace();
    let method = it.next().unwrap_or("").to_string();
    let path = it.next().unwrap_or("").to_string();
    let lower = head.to_ascii_lowercase();
    let is_ws = lower.contains("upgrade: websocket");
    let clen = lower
        .lines()
        .find_map(|l| {
            l.strip_prefix("content-length:")
                .and_then(|v| v.trim().parse::<usize>().ok())
        })
        .unwrap_or(0);
    let mut body = buf[header_end..].to_vec();
    while body.len() < clen {
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    Ok((method, path, body, is_ws))
}

fn respond(stream: &mut TcpStream, code: u16, v: &Value) -> std::io::Result<()> {
    let body = v.to_string();
    let reason = if code == 200 { "OK" } else { "Error" };
    write!(stream, "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())?;
    stream.flush()
}

fn handle(
    mut stream: TcpStream,
    state: Arc<Mutex<MockState>>,
    stop: Arc<AtomicBool>,
) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    // WebSocket upgrade: peek so tungstenite sees the whole handshake.
    let mut peek = [0u8; 1024];
    let n = stream.peek(&mut peek)?;
    let head = String::from_utf8_lossy(&peek[..n]).to_ascii_lowercase();
    if head.contains("upgrade: websocket") {
        stream.set_read_timeout(None)?;
        if let Ok(mut ws) = tungstenite::accept(stream) {
            for _ in 0..200 {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let (png, fc) = {
                    let s = state.lock().unwrap();
                    (render_png(&s), s.frame_count)
                };
                let msg = json!({"frame": base64::engine::general_purpose::STANDARD.encode(png), "frame_count": fc}).to_string();
                if ws.send(tungstenite::Message::Text(msg.into())).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(30));
            }
        }
        return Ok(());
    }
    let (method, path, body, _) = read_request(&mut stream)?;
    match (method.as_str(), path.as_str()) {
        ("GET", "/health") => respond(&mut stream, 200, &json!({"status": "healthy"})),
        ("GET", "/status") => respond(
            &mut stream,
            200,
            &json!({"status": "running", "step_count": state.lock().unwrap().frame_count}),
        ),
        ("GET", "/queue_status") => {
            let s = state.lock().unwrap();
            let empty = s.queue.is_empty() && s.current.is_none();
            respond(
                &mut stream,
                200,
                &json!({"queue_empty": empty, "queue_length": s.queue.len(), "current_action": s.current, "action_frames_remaining": 0, "release_frames_remaining": 0}),
            )
        }
        ("GET", "/api/frame") => {
            let (png, fc) = {
                let s = state.lock().unwrap();
                (render_png(&s), s.frame_count)
            };
            respond(
                &mut stream,
                200,
                &json!({"frame": base64::engine::general_purpose::STANDARD.encode(png), "frame_count": fc}),
            )
        }
        ("POST", "/action") => {
            let v: Value = serde_json::from_slice(&body).unwrap_or(json!({}));
            let mut s = state.lock().unwrap();
            let mut added = 0;
            if let Some(arr) = v.get("buttons").and_then(|b| b.as_array()) {
                for b in arr.iter().filter_map(|b| b.as_str()) {
                    s.queue.push_back(b.to_string());
                    s.received.push(b.to_string());
                    added += 1;
                }
            }
            respond(
                &mut stream,
                200,
                &json!({"success": true, "actions_added": added, "queue_length": s.queue.len()}),
            )
        }
        ("POST", "/mcp/get_game_state") => {
            let s = state.lock().unwrap();
            respond(
                &mut stream,
                200,
                &json!({"success": true, "player": {"position": {"x": s.px, "y": s.py}}}),
            )
        }
        _ => respond(&mut stream, 404, &json!({"error": "not found"})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ContinualHarnessClient, FrameSource, InputSink};
    use pp_types::Button;
    use pp_vision::{frame_luma_delta, luma_from_rgb};
    use std::time::Instant;

    fn wait_empty(c: &ContinualHarnessClient) {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(3) {
            if c.queue_status().unwrap().queue_empty {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("queue never drained");
    }

    #[test]
    fn health_frame_action_and_invisible_wall() {
        let srv = MockServer::start(GameTitle::Red);
        let mut c = ContinualHarnessClient::new(&srv.addr, GameTitle::Red);
        assert_eq!(c.health().unwrap()["status"], "healthy");
        let f0 = c.frame_once().unwrap();
        assert_eq!((f0.w, f0.h), (160, 144));
        // move right once: frame must change
        c.send(&[Button::Right], "test").unwrap();
        wait_empty(&c);
        let f1 = c.frame_once().unwrap();
        assert!(frame_luma_delta(&luma_from_rgb(&f0.rgb), &luma_from_rgb(&f1.rgb)) > 0.002);
        assert_eq!(srv.player_cell(), (4, 4));
        // walk into the invisible wall at (6,4): third RIGHT does nothing
        c.send(&[Button::Right, Button::Right, Button::Right], "test")
            .unwrap();
        wait_empty(&c);
        assert_eq!(srv.player_cell(), (5, 4));
        let f2 = c.frame_once().unwrap();
        c.send(&[Button::Right], "test").unwrap();
        wait_empty(&c);
        let f3 = c.frame_once().unwrap();
        assert!(
            frame_luma_delta(&luma_from_rgb(&f2.rgb), &luma_from_rgb(&f3.rgb)) < 0.002,
            "wall bump leaves frame unchanged"
        );
        assert_eq!(srv.received_buttons().len(), 5);
    }

    #[test]
    fn strict_buttons_and_websocket_frames() {
        let srv = MockServer::start(GameTitle::Red);
        let mut c = ContinualHarnessClient::new(&srv.addr, GameTitle::Red);
        assert!(
            c.send(&[Button::L], "t").is_err(),
            "Red rejects L/R before hitting the server"
        );
        assert!(c.send(&[], "t").is_err());
        assert!(srv.received_buttons().is_empty());
        let a = c.next_frame().unwrap();
        let b = c.next_frame().unwrap();
        assert!(b.seq > a.seq && a.w == 160);
        let e = MockServer::start(GameTitle::Emerald);
        let ec = ContinualHarnessClient::new(&e.addr, GameTitle::Emerald);
        let f = ec.frame_once().unwrap();
        assert_eq!((f.w, f.h), (240, 160));
        assert!(ec.post_action(&[Button::L], "t", None).is_ok());
    }
}
