//! Built-in fixture upstream services, started in-process on free ports.
//!
//! - `echo_http`: `200 OK` with body `"<METHOD> <target>\n"` followed by the
//!   request body. Every request header comes back as `x-echo-<name>`, and
//!   `x-upstream: <name>` names the service. `GET /status/<code>` answers
//!   with that status instead.
//! - `slow_http`: the same after `delay_ms` (default 1000 ms).
//! - `static_files`: serves files under `root` (`GET` and `HEAD`), `404` otherwise.
//!
//! Each service counts the requests it received, so checks can assert that a
//! proxy forwarded (or did not forward) requests.

use std::collections::BTreeMap;
use std::io::{self, BufReader, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::dsl::{UpstreamService, UpstreamSpec};
use crate::net::{StreamSource, read_request};
use crate::subst::Subst;

struct Shared {
    stop: AtomicBool,
    hits: AtomicU64,
    conns: Mutex<Vec<TcpStream>>,
}

/// A running fixture service.
pub(crate) struct Upstream {
    addr: SocketAddr,
    shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
}

#[derive(Clone)]
struct Behavior {
    name: String,
    service: UpstreamService,
    delay: Duration,
    root: PathBuf,
}

impl Upstream {
    pub(crate) fn start(name: &str, spec: &UpstreamSpec, subst: &Subst) -> io::Result<Upstream> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            hits: AtomicU64::new(0),
            conns: Mutex::new(Vec::new()),
        });
        let behavior = Behavior {
            name: name.to_string(),
            service: spec.service,
            delay: Duration::from_millis(spec.delay_ms.unwrap_or(1_000)),
            root: PathBuf::from(subst.apply(spec.root.as_deref().unwrap_or(""))),
        };
        let sh = Arc::clone(&shared);
        let accept = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if sh.stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                if let Ok(clone) = stream.try_clone() {
                    let mut conns = sh.conns.lock().unwrap_or_else(|e| e.into_inner());
                    conns.push(clone);
                }
                let (sh, b) = (Arc::clone(&sh), behavior.clone());
                std::thread::spawn(move || serve(stream, &sh, &b));
            }
        });
        Ok(Upstream {
            addr,
            shared,
            accept: Some(accept),
        })
    }

    pub(crate) fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Requests received so far.
    pub(crate) fn hits(&self) -> u64 {
        self.shared.hits.load(Ordering::SeqCst)
    }
}

impl Drop for Upstream {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        // Wake the accept loop, then close every connection.
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
        for c in self
            .shared
            .conns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..)
        {
            let _ = c.shutdown(Shutdown::Both);
        }
        if let Some(h) = self.accept.take() {
            let _ = h.join();
        }
    }
}

fn serve(stream: TcpStream, shared: &Shared, b: &Behavior) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut src = StreamSource {
        reader: BufReader::new(stream),
    };
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(req) = read_request(&mut src) else {
            return;
        };
        shared.hits.fetch_add(1, Ordering::SeqCst);
        if b.service == UpstreamService::SlowHttp {
            let mut left = b.delay;
            while !left.is_zero() && !shared.stop.load(Ordering::SeqCst) {
                let nap = left.min(Duration::from_millis(20));
                std::thread::sleep(nap);
                left -= nap;
            }
        }
        let close = req.wants_close();
        let mut headers: Vec<(String, String)> = vec![("x-upstream".into(), b.name.clone())];
        let (status, body, ctype) = match b.service {
            UpstreamService::EchoHttp | UpstreamService::SlowHttp => {
                for (k, v) in &req.headers {
                    headers.push((format!("x-echo-{}", k.to_ascii_lowercase()), v.clone()));
                }
                match req
                    .target
                    .strip_prefix("/status/")
                    .and_then(|c| c.parse::<u16>().ok())
                {
                    Some(code) if (100..=999).contains(&code) => {
                        (code, format!("{code}\n").into_bytes(), "text/plain")
                    }
                    _ => {
                        let mut body = format!("{} {}\n", req.method, req.target).into_bytes();
                        body.extend_from_slice(&req.body);
                        (200, body, "text/plain")
                    }
                }
            }
            UpstreamService::StaticFiles => static_file(&b.root, &req.target),
        };
        let head_only = req.method == "HEAD";
        let mut out = format!("HTTP/1.1 {status} {}\r\n", reason(status));
        for (k, v) in &headers {
            out.push_str(&format!("{k}: {v}\r\n"));
        }
        out.push_str(&format!(
            "content-type: {ctype}\r\ncontent-length: {}\r\n",
            body.len()
        ));
        if close {
            out.push_str("connection: close\r\n");
        }
        out.push_str("\r\n");
        let mut bytes = out.into_bytes();
        if !head_only {
            bytes.extend_from_slice(&body);
        }
        if writer.write_all(&bytes).is_err() || close {
            let _ = writer.shutdown(Shutdown::Both);
            return;
        }
    }
}

fn static_file(root: &Path, target: &str) -> (u16, Vec<u8>, &'static str) {
    let path = target.split(['?', '#']).next().unwrap_or("/");
    let rel = Path::new(path.trim_start_matches('/'));
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return (404, b"not found\n".to_vec(), "text/plain");
    }
    let full = root.join(rel);
    match std::fs::read(&full) {
        Ok(bytes) if full.is_file() => {
            let ctype = match full.extension().and_then(|e| e.to_str()) {
                Some("html") | Some("htm") => "text/html",
                Some("txt") => "text/plain",
                Some("json") => "application/json",
                Some("css") => "text/css",
                Some("js") => "text/javascript",
                _ => "application/octet-stream",
            };
            (200, bytes, ctype)
        }
        _ => (404, b"not found\n".to_vec(), "text/plain"),
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        304 => "Not Modified",
        400 => "Bad Request",
        404 => "Not Found",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

/// The upstreams of one case. Dropping the set stops them.
#[derive(Default)]
pub(crate) struct UpstreamSet {
    map: BTreeMap<String, Upstream>,
}

impl UpstreamSet {
    pub(crate) fn start(
        specs: &BTreeMap<String, UpstreamSpec>,
        subst: &Subst,
    ) -> io::Result<UpstreamSet> {
        let mut map = BTreeMap::new();
        for (name, spec) in specs {
            map.insert(name.clone(), Upstream::start(name, spec, subst)?);
        }
        Ok(UpstreamSet { map })
    }

    pub(crate) fn addrs(&self) -> BTreeMap<String, SocketAddr> {
        self.map
            .iter()
            .map(|(k, v)| (k.clone(), v.addr()))
            .collect()
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Upstream> {
        self.map.get(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{build_request, one_shot};
    use std::time::Instant;

    fn spec(service: UpstreamService, delay_ms: Option<u64>, root: Option<&str>) -> UpstreamSpec {
        UpstreamSpec {
            service,
            delay_ms,
            root: root.map(Into::into),
        }
    }

    #[test]
    fn echo_counts_and_echoes() {
        let u = Upstream::start(
            "api",
            &spec(UpstreamService::EchoHttp, None, None),
            &Subst::default(),
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let req = build_request(
            "POST",
            "/x",
            "h",
            &[("X-Key".into(), "abc".into())],
            b"hi",
            true,
        );
        let r = one_shot(u.addr(), &req, false, deadline).unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.body, b"POST /x\nhi");
        assert_eq!(crate::net::header(&r.headers, "x-echo-x-key"), Some("abc"));
        assert_eq!(crate::net::header(&r.headers, "x-upstream"), Some("api"));
        let r = one_shot(
            u.addr(),
            &build_request("GET", "/status/503", "h", &[], b"", true),
            false,
            deadline,
        )
        .unwrap();
        assert_eq!(r.status, 503);
        assert_eq!(u.hits(), 2);
        let addr = u.addr();
        drop(u);
        assert!(TcpListener::bind(addr).is_ok(), "the port is released");
    }

    #[test]
    fn slow_and_static() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("www")).unwrap();
        std::fs::write(dir.path().join("www/a.txt"), "A\n").unwrap();
        let subst = Subst {
            fixtures: dir.path().to_path_buf(),
            ..Subst::default()
        };
        let s = Upstream::start(
            "files",
            &spec(UpstreamService::StaticFiles, None, Some("{fixtures}/www")),
            &subst,
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let get = |p: &str| {
            one_shot(
                s.addr(),
                &build_request("GET", p, "h", &[], b"", true),
                false,
                deadline,
            )
            .unwrap()
        };
        assert_eq!(get("/a.txt").body, b"A\n");
        assert_eq!(get("/missing").status, 404);
        assert_eq!(get("/../etc/passwd").status, 404);

        let slow = Upstream::start(
            "slow",
            &spec(UpstreamService::SlowHttp, Some(150), None),
            &subst,
        )
        .unwrap();
        let t = Instant::now();
        let r = one_shot(
            slow.addr(),
            &build_request("GET", "/", "h", &[], b"", true),
            false,
            deadline,
        )
        .unwrap();
        assert_eq!(r.status, 200);
        assert!(t.elapsed() >= Duration::from_millis(150));
    }
}
