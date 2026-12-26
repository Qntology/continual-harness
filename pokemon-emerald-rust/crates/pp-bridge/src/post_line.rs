//! POST requests in one piece, over a connection that is kept.
//!
//! The general client sends the head and the body of a request separately. On the way into
//! WSL the second part waits until the first is acknowledged, which takes 40 ms or more:
//! 51 ms for a request that is answered in one. Every button press and every look at the
//! map paid for it, about a quarter of the time of a stage.

use anyhow::{anyhow, bail, Context, Result};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// The server closes a quiet connection after five seconds. A request must not meet that:
/// buttons cannot be sent twice, so there is no second try after a failure.
const IDLE_LIMIT: Duration = Duration::from_secs(2);
const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct PostLine {
    kept: Option<(TcpStream, Instant)>,
}

impl PostLine {
    /// Sends `body` to `path` on `host` (`address:port`); returns status and answer.
    pub fn send(&mut self, host: &str, path: &str, body: &str) -> Result<(u16, String)> {
        let mut stream = match self.kept.take() {
            Some((stream, used)) if used.elapsed() < IDLE_LIMIT => stream,
            _ => {
                let stream = TcpStream::connect(host).with_context(|| format!("connect {host}"))?;
                stream.set_nodelay(true)?;
                stream.set_read_timeout(Some(TIMEOUT))?;
                stream.set_write_timeout(Some(TIMEOUT))?;
                stream
            }
        };
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes())?;
        let (status, answer, keep) = read_answer(&mut stream)?;
        if keep {
            self.kept = Some((stream, Instant::now()));
        }
        Ok((status, answer))
    }
}

/// Status, body, and whether the connection stays open.
fn read_answer(stream: &mut impl Read) -> Result<(u16, String, bool)> {
    let mut got = Vec::new();
    let mut part = [0u8; 16 * 1024];
    let head_end = loop {
        if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        match stream.read(&mut part)? {
            0 => bail!("the server closed the connection"),
            n => got.extend_from_slice(&part[..n]),
        }
    };
    let head = String::from_utf8_lossy(&got[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow!("no HTTP status in {head:?}"))?;
    let field = |name: &str| {
        head.split("\r\n").skip(1).find_map(|l| {
            let (key, value) = l.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim().to_string())
        })
    };
    let length: usize = field("content-length")
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| anyhow!("answer without a length"))?;
    let mut body = got.split_off(head_end + 4);
    while body.len() < length {
        match stream.read(&mut part)? {
            0 => bail!("answer cut off after {} of {length} bytes", body.len()),
            n => body.extend_from_slice(&part[..n]),
        }
    }
    body.truncate(length);
    let keep = !field("connection").is_some_and(|v| v.eq_ignore_ascii_case("close"));
    Ok((status, String::from_utf8(body)?, keep))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_request_arrives_in_one_piece_and_the_connection_is_reused() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut seen = Vec::new();
            for answer in ["{\"n\": 1}", "{\"n\": 22}"] {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap();
                seen.push(String::from_utf8_lossy(&buf[..n]).to_string());
                // The answer may well come in pieces.
                let text = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{answer}", answer.len());
                let (a, b) = text.split_at(20);
                s.write_all(a.as_bytes()).unwrap();
                s.flush().unwrap();
                std::thread::sleep(Duration::from_millis(5));
                s.write_all(b.as_bytes()).unwrap();
            }
            seen
        });
        let mut line = PostLine::default();
        assert_eq!(line.send(&host, "/action", "{\"buttons\": [\"A\"]}").unwrap(), (200, "{\"n\": 1}".into()));
        assert_eq!(line.send(&host, "/x", "{}").unwrap(), (200, "{\"n\": 22}".into()));
        let seen = server.join().unwrap();
        assert!(seen[0].starts_with("POST /action HTTP/1.1\r\n") && seen[0].ends_with("{\"buttons\": [\"A\"]}"));
        assert!(seen[1].starts_with("POST /x "));
    }

    #[test]
    fn errors_are_reported_and_a_closed_connection_is_not_kept() {
        let mut answer: &[u8] = b"HTTP/1.1 500 Internal\r\nContent-Length: 2\r\nConnection: close\r\n\r\nno";
        assert_eq!(read_answer(&mut answer).unwrap(), (500, "no".into(), false));
        let mut cut: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nhalf";
        assert!(read_answer(&mut cut).is_err());
        let mut gone: &[u8] = b"";
        assert!(read_answer(&mut gone).is_err());
    }
}
