//! A toy key-value server speaking a small subset of the memcached text
//! protocol (`set`, `get`, `delete`) over a shared map, for the
//! `memcached.text` probe tests. No expiry, eviction or memory limit.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};

type Store = Arc<Mutex<HashMap<String, (u32, Vec<u8>)>>>;

fn handle(stream: TcpStream, store: Store) {
    let mut w = stream.try_clone().unwrap();
    let mut r = BufReader::new(stream);
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let reply = match parts.as_slice() {
            ["set", key, flags, _exptime, len] => {
                let mut data = vec![0u8; len.parse::<usize>().unwrap_or(0) + 2];
                if r.read_exact(&mut data).is_err() {
                    return;
                }
                data.truncate(data.len() - 2);
                store
                    .lock()
                    .unwrap()
                    .insert(key.to_string(), (flags.parse().unwrap_or(0), data));
                b"STORED\r\n".to_vec()
            }
            ["get", keys @ ..] => {
                let map = store.lock().unwrap();
                let mut out = Vec::new();
                for k in keys {
                    if let Some((flags, data)) = map.get(*k) {
                        out.extend(format!("VALUE {k} {flags} {}\r\n", data.len()).into_bytes());
                        out.extend(data);
                        out.extend(b"\r\n");
                    }
                }
                out.extend(b"END\r\n");
                out
            }
            ["delete", key] => match store.lock().unwrap().remove(*key) {
                Some(_) => b"DELETED\r\n".to_vec(),
                None => b"NOT_FOUND\r\n".to_vec(),
            },
            _ => b"ERROR\r\n".to_vec(),
        };
        if w.write_all(&reply).is_err() {
            return;
        }
    }
}

fn main() {
    let store: Store = Arc::default();
    let listener = toys::listen();
    for stream in listener.incoming().flatten() {
        let store = Arc::clone(&store);
        std::thread::spawn(move || handle(stream, store));
    }
}
