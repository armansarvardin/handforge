//! A toy rate-limiting proxy for the `ratelimit.burst` probe tests: a single
//! global counter that allows `--limit` requests per `--window-ms` (a fixed
//! window starting at the first request, no keys, one request per connection) and forwards them to
//! `--upstream`.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn handle(
    stream: TcpStream,
    upstream: String,
    state: Arc<Mutex<(Option<Instant>, u32)>>,
    limit: u32,
    window: Duration,
) {
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        if line == "\r\n" {
            break;
        }
        if !line.to_ascii_lowercase().starts_with("connection:") {
            head.push_str(&line);
        }
    }
    let allowed = {
        let mut s = state.lock().unwrap();
        if s.0.is_none_or(|start| start.elapsed() >= window) {
            *s = (Some(Instant::now()), 0);
        }
        s.1 += 1;
        s.1 <= limit
    };
    if !allowed {
        let _ = writer.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    let Ok(mut up) = TcpStream::connect(&upstream) else {
        let _ = writer.write_all(
            b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return;
    };
    head.push_str("Connection: close\r\n\r\n");
    let _ = up.write_all(head.as_bytes());
    let mut resp = Vec::new();
    let _ = up.read_to_end(&mut resp);
    let _ = writer.write_all(&resp);
}

fn main() {
    let upstream = toys::arg("--upstream").expect("--upstream");
    let limit: u32 = toys::arg("--limit")
        .unwrap_or_else(|| "5".into())
        .parse()
        .unwrap();
    let window = Duration::from_millis(
        toys::arg("--window-ms")
            .unwrap_or_else(|| "60000".into())
            .parse()
            .unwrap(),
    );
    let state = Arc::new(Mutex::new((None, 0u32)));
    let listener = toys::listen();
    toys::record_pid(&format!("upstream {upstream}"));
    for stream in listener.incoming().flatten() {
        let (upstream, state) = (upstream.clone(), Arc::clone(&state));
        std::thread::spawn(move || handle(stream, upstream, state, limit, window));
    }
}
