//! A tiny HTTP/1.1 fixture server that imitates the GitHub Releases API and
//! serves release assets.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};

type Routes = Arc<Mutex<HashMap<String, (u16, Vec<u8>)>>>;
/// Path → the `Authorization` header of each request to it (`None` when absent).
type Seen = Arc<Mutex<HashMap<String, Vec<Option<String>>>>>;

pub struct Server {
    pub base: String,
    routes: Routes,
    seen: Seen,
    releases: Mutex<Vec<serde_json::Value>>,
}

fn handle(mut stream: TcpStream, routes: &Routes, seen: &Seen) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    let mut authorization = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("authorization")
        {
            authorization = Some(value.trim().to_string());
        }
    }
    let target = request.split_whitespace().nth(1).unwrap_or("/");
    let path = target.split('?').next().unwrap_or("/").to_string();
    seen.lock()
        .unwrap()
        .entry(path.clone())
        .or_default()
        .push(authorization);
    let (status, body) = routes
        .lock()
        .unwrap()
        .get(&path)
        .cloned()
        .unwrap_or((404, b"{\"message\":\"Not Found\"}".to_vec()));
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body);
}

impl Server {
    pub fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let routes: Routes = Arc::default();
        let seen: Seen = Arc::default();
        let (r, w) = (routes.clone(), seen.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (r, w) = (r.clone(), w.clone());
                std::thread::spawn(move || handle(stream, &r, &w));
            }
        });
        let s = Server {
            base,
            routes,
            seen,
            releases: Mutex::new(Vec::new()),
        };
        s.set(
            "/repos/armansarvardin/handforge/releases",
            200,
            b"[]".to_vec(),
        );
        s
    }

    /// The `Authorization` header of every request to `path` so far.
    #[allow(dead_code)]
    pub fn authorizations(&self, path: &str) -> Vec<Option<String>> {
        self.seen
            .lock()
            .unwrap()
            .get(path)
            .cloned()
            .unwrap_or_default()
    }

    pub fn set(&self, path: &str, status: u16, body: Vec<u8>) {
        self.routes
            .lock()
            .unwrap()
            .insert(path.to_string(), (status, body));
    }

    /// Publishes a content release built from `content` as version `version`.
    /// `schema` overrides the schema in `content-index.json`; `tamper` changes a
    /// file inside the tarball without updating the manifest.
    pub fn publish(&self, content: &Path, version: &str, schema: Option<u32>, tamper: bool) {
        let out = tempfile::tempdir().unwrap();
        let built = handforge_content::bundle::build(content, version, out.path()).unwrap();
        let mut tarball = std::fs::read(&built.tarball).unwrap();
        if tamper {
            tarball = tampered(&built.tarball, out.path());
        }
        let mut index: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&built.index).unwrap()).unwrap();
        if let Some(s) = schema {
            index["schema"] = s.into();
        }
        let name = handforge_content::bundle::tarball_name(version);
        let dl = format!("/dl/{version}");
        self.set(&format!("{dl}/{name}"), 200, tarball);
        self.set(
            &format!("{dl}/content-index.json"),
            200,
            serde_json::to_vec(&index).unwrap(),
        );
        let mut rel = self.releases.lock().unwrap();
        rel.retain(|r| r["tag_name"] != format!("content-v{version}"));
        rel.push(serde_json::json!({
            "tag_name": format!("content-v{version}"),
            "draft": false,
            "prerelease": false,
            "assets": [
                {"name": name, "browser_download_url": format!("{}{dl}/{name}", self.base)},
                {"name": "content-index.json", "browser_download_url": format!("{}{dl}/content-index.json", self.base)},
            ]
        }));
        // A CLI release in the same repository must be ignored.
        let mut list = rel.clone();
        list.push(serde_json::json!({"tag_name": "v9.9.9", "draft": false, "assets": []}));
        self.set(
            "/repos/armansarvardin/handforge/releases",
            200,
            serde_json::to_vec(&list).unwrap(),
        );
    }
}

/// Repacks a bundle with one file changed and the manifest left as it was.
fn tampered(tarball: &Path, work: &Path) -> Vec<u8> {
    let dir = work.join("tamper");
    handforge_content::bundle::unpack(tarball, &dir).unwrap();
    let victim = dir.join("systems/challenges/alpha/guide.md");
    std::fs::write(&victim, "tampered\n").unwrap();
    let out = work.join("tampered.tar.gz");
    let f = std::fs::File::create(&out).unwrap();
    let gz = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
    let mut b = tar::Builder::new(gz);
    b.append_dir_all(".", &dir).unwrap();
    b.into_inner().unwrap().finish().unwrap();
    std::fs::read(out).unwrap()
}

/// A URL where nothing listens (an "offline" network).
pub fn dead_url() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    format!("http://{addr}")
}
