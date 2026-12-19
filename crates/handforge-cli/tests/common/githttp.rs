//! A local git smart-HTTP server for submission tests: a tiny HTTP/1.1 front
//! end that hands every request to `git http-backend` (CGI). Repositories
//! are bare repositories under a temporary root. Each one is public
//! (anonymous fetch and push), private (every request answers 401 with a
//! Basic challenge, as GitHub does for private repositories), or gone.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    Public,
    Private,
}

type Modes = Arc<Mutex<HashMap<String, Access>>>;

pub struct GitServer {
    pub base: String,
    pub root: PathBuf,
    modes: Modes,
    _tmp: tempfile::TempDir,
}

impl GitServer {
    pub fn start() -> GitServer {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("repos");
        std::fs::create_dir_all(&root).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let modes: Modes = Arc::default();
        let (r, m) = (root.clone(), modes.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (r, m) = (r.clone(), m.clone());
                std::thread::spawn(move || {
                    let _ = handle(stream, &r, &m);
                });
            }
        });
        GitServer {
            base,
            root,
            modes,
            _tmp: tmp,
        }
    }

    /// Creates the empty bare repository `name` (such as `alice/kv.git`),
    /// public, and returns its URL.
    pub fn create(&self, name: &str) -> String {
        init_bare(&self.root.join(name));
        self.set_access(name, Access::Public);
        self.url(name)
    }

    pub fn url(&self, name: &str) -> String {
        format!("{}/{name}", self.base)
    }

    pub fn set_access(&self, name: &str, access: Access) {
        self.modes.lock().unwrap().insert(repo_key(name), access);
    }

    /// Deletes the repository.
    pub fn delete(&self, name: &str) {
        std::fs::remove_dir_all(self.root.join(name)).unwrap();
    }
}

/// Initializes a bare repository that accepts anonymous pushes and filters.
pub fn init_bare(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for args in [
        &["init", "--bare", "-q", "-b", "main"][..],
        &["config", "http.receivepack", "true"],
        &["config", "uploadpack.allowFilter", "true"],
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    ] {
        let st = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .status()
            .unwrap();
        assert!(st.success(), "git {args:?}");
    }
}

/// `alice/kv.git/info/refs` and `alice/kv` both map to `alice/kv`.
fn repo_key(path: &str) -> String {
    let p = path.trim_start_matches('/');
    let cut = [
        "/info/refs",
        "/git-upload-pack",
        "/git-receive-pack",
        "/HEAD",
        "/objects/",
    ]
    .iter()
    .filter_map(|s| p.find(s))
    .min()
    .unwrap_or(p.len());
    p[..cut].trim_end_matches(".git").to_string()
}

fn handle(stream: TcpStream, root: &Path, modes: &Modes) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut out = stream;
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut headers: HashMap<String, String> = HashMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let body = if headers
        .get("transfer-encoding")
        .is_some_and(|t| t.eq_ignore_ascii_case("chunked"))
    {
        read_chunked(&mut reader)?
    } else {
        let n: usize = headers
            .get("content-length")
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let mut b = vec![0; n];
        reader.read_exact(&mut b)?;
        b
    };
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let access = modes.lock().unwrap().get(&repo_key(path)).copied();
    if access == Some(Access::Private) {
        let msg = b"Authentication required\n";
        write!(
            out,
            "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"GitHub\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            msg.len()
        )?;
        return out.write_all(msg);
    }

    let mut cmd = Command::new("git");
    cmd.arg("http-backend")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_PROJECT_ROOT", root)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("PATH_INFO", path)
        .env("QUERY_STRING", query)
        .env("REQUEST_METHOD", &method)
        .env("REMOTE_ADDR", "127.0.0.1")
        .env("CONTENT_LENGTH", body.len().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (h, var) in [
        ("content-type", "CONTENT_TYPE"),
        ("git-protocol", "HTTP_GIT_PROTOCOL"),
        ("content-encoding", "HTTP_CONTENT_ENCODING"),
    ] {
        if let Some(v) = headers.get(h) {
            cmd.env(var, v);
        }
    }
    let mut child = cmd.spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&body);
    });
    let mut cgi = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut cgi)?;
    let _ = writer.join();
    child.wait()?;

    // CGI output: headers, a blank line, then the body.
    let split = cgi
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| (i, 4))
        .or_else(|| cgi.windows(2).position(|w| w == b"\n\n").map(|i| (i, 2)));
    let (head, payload) = match split {
        Some((i, n)) => (
            String::from_utf8_lossy(&cgi[..i]).into_owned(),
            &cgi[i + n..],
        ),
        None => (String::new(), &cgi[..]),
    };
    let mut status = "200 OK".to_string();
    let mut lines = Vec::new();
    for l in head.lines() {
        if let Some(s) = l.strip_prefix("Status:") {
            status = s.trim().to_string();
        } else if !l.trim().is_empty() {
            lines.push(l.trim().to_string());
        }
    }
    write!(out, "HTTP/1.1 {status}\r\n")?;
    for l in lines {
        write!(out, "{l}\r\n")?;
    }
    write!(
        out,
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    )?;
    out.write_all(payload)?;
    out.flush()
}

fn read_chunked(r: &mut impl BufRead) -> std::io::Result<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let mut size = String::new();
        r.read_line(&mut size)?;
        let n =
            usize::from_str_radix(size.trim().split(';').next().unwrap_or("0"), 16).unwrap_or(0);
        if n == 0 {
            // Trailers end with a blank line.
            loop {
                let mut l = String::new();
                if r.read_line(&mut l)? == 0 || l == "\r\n" {
                    break;
                }
            }
            return Ok(body);
        }
        let mut chunk = vec![0; n];
        r.read_exact(&mut chunk)?;
        body.extend_from_slice(&chunk);
        let mut crlf = [0; 2];
        r.read_exact(&mut crlf)?;
    }
}

impl GitServer {
    /// Writes a fake GitHub CLI into `bin` (for `HANDFORGE_GH`): `auth status`
    /// succeeds only when `authed`, `api user` prints `login`, and
    /// `repo create <owner/name> --public --source <dir> --remote origin`
    /// creates the bare repository on this server, adds it as `origin` and
    /// prints its URL without `.git`, as `gh` does. Every call is logged to
    /// `bin/gh.log`.
    pub fn fake_gh(&self, bin: &Path, login: &str, authed: bool) -> PathBuf {
        std::fs::create_dir_all(bin).unwrap();
        let path = bin.join("gh");
        let log = bin.join("gh.log");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> '{log}'
case "$1 $2" in
  "auth status")
    if [ {authed} = yes ]; then echo "Logged in to github.com account {login}" >&2; exit 0; fi
    echo "You are not logged into any GitHub hosts. To log in, run: gh auth login" >&2
    exit 1 ;;
  "api user") echo {login} ;;
  "repo create")
    full="$3"; shift 3; src=.
    while [ $# -gt 0 ]; do
      case "$1" in --source) src="$2"; shift ;; esac
      shift
    done
    d='{root}'/"$full.git"
    mkdir -p "$d" || exit 1
    git init --bare -q -b main "$d" && git -C "$d" config http.receivepack true \
      && git -C "$d" config uploadpack.allowFilter true || exit 1
    git -C "$src" remote add origin '{base}'/"$full.git" || exit 1
    echo '{base}'/"$full" ;;
  *) echo "fake gh: unsupported: $*" >&2; exit 2 ;;
esac
"#,
            log = log.display(),
            authed = if authed { "yes" } else { "no" },
            root = self.root.display(),
            base = self.base,
        );
        std::fs::write(&path, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
}
