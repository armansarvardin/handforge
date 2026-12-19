//! A tiny HTTP/1.1 file server (one thread per connection) for the HTTP
//! executor tests. `--broken-404` answers 500 instead of 404 for missing files.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;

fn handle(stream: TcpStream, root: PathBuf, broken: bool) {
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    loop {
        let mut start = String::new();
        if reader.read_line(&mut start).unwrap_or(0) == 0 {
            return;
        }
        let mut parts = start.split_whitespace();
        let (method, path) = (
            parts.next().unwrap_or("").to_string(),
            parts.next().unwrap_or("/").to_string(),
        );
        let (mut len, mut close) = (0usize, false);
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            let lower = line.to_ascii_lowercase();
            if let Some(v) = lower.strip_prefix("content-length:") {
                len = v.trim().parse().unwrap_or(0);
            }
            if lower.starts_with("connection:") && lower.contains("close") {
                close = true;
            }
        }
        let mut body = vec![0u8; len];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        let file = root.join(path.trim_start_matches('/'));
        let (status, content) = match std::fs::read(&file) {
            Ok(c) if !path.contains("..") && file.is_file() => ("200 OK", c),
            _ if broken => ("500 Internal Server Error", b"oops\n".to_vec()),
            _ => ("404 Not Found", b"not found\n".to_vec()),
        };
        let mut resp = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n",
            content.len()
        );
        if close {
            resp.push_str("Connection: close\r\n");
        }
        resp.push_str("\r\n");
        let mut bytes = resp.into_bytes();
        if method != "HEAD" {
            bytes.extend_from_slice(&content);
        }
        if writer.write_all(&bytes).is_err() || close {
            return;
        }
    }
}

fn main() {
    let root = PathBuf::from(toys::arg("--root").unwrap_or_else(|| ".".into()));
    let broken = toys::flag("--broken-404");
    let listener = toys::listen();
    for stream in listener.incoming().flatten() {
        let root = root.clone();
        std::thread::spawn(move || handle(stream, root, broken));
    }
}
