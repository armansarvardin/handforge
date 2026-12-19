//! A TCP echo server. `--sequential` serves one connection at a time.

use std::io::{Read, Write};
use std::net::TcpStream;

fn echo(mut s: TcpStream) {
    let mut buf = [0u8; 4096];
    loop {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                if s.write_all(&buf[..n]).is_err() {
                    return;
                }
            }
        }
    }
}

fn main() {
    let sequential = toys::flag("--sequential");
    let listener = toys::listen();
    for stream in listener.incoming().flatten() {
        if sequential {
            echo(stream);
        } else {
            std::thread::spawn(move || echo(stream));
        }
    }
}
