//! Helpers shared by the toy fixture programs.

use std::io::Write;
use std::net::TcpListener;

/// The value after `--name`, if present.
pub fn arg(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

/// Whether `--name` is present.
pub fn flag(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}

/// Binds 127.0.0.1 on the port from `--port` or `PORT`, and records
/// `<pid> <port> <cwd>` in `--pidfile` when given.
pub fn listen() -> TcpListener {
    let port: u16 = arg("--port")
        .or_else(|| std::env::var("PORT").ok())
        .and_then(|p| p.parse().ok())
        .expect("--port or PORT");
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind");
    let cwd = std::env::current_dir()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    record_pid(&format!("{} {port} {cwd}", std::process::id()));
    listener
}

/// Appends a line to `--pidfile`, if given.
pub fn record_pid(line: &str) {
    if let Some(path) = arg("--pidfile") {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("pidfile");
        writeln!(f, "{line}").expect("write pidfile");
    }
}
