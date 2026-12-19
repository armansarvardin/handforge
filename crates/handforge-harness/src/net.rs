//! TCP connections with deadlines, and the HTTP/1.1 message reader shared by
//! the harness's client side and its fixture upstream services.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::process::is_interrupted;
use crate::text::{lossy, quoted};

/// The longest line or HTTP head the harness reads.
pub(crate) const MAX_HEAD: usize = 64 * 1024;
/// The largest HTTP body the harness reads.
pub(crate) const MAX_BODY: usize = 64 * 1024 * 1024;
/// Reads block for at most this long before re-checking deadlines and interrupts.
const SLICE: Duration = Duration::from_millis(200);

/// Server ports come from below the usual ephemeral ranges (Linux
/// 32768–60999, macOS 49152–65535), so an outgoing connection from a probe or
/// another case cannot take the port between this check and the learner's
/// server binding it.
const SERVER_PORTS: std::ops::Range<u16> = 20_000..32_000;

/// A free TCP port on 127.0.0.1 for the learner's server.
///
/// The port is free when this returns, but nothing holds it until the server
/// binds it. Ports are picked at random outside the ephemeral range (see
/// [`SERVER_PORTS`]), and ports handed out recently are skipped, so
/// concurrent cases do not collide.
pub(crate) fn free_port() -> io::Result<u16> {
    struct State {
        rng: u64,
        recent: VecDeque<u16>,
    }
    static STATE: Mutex<Option<State>> = Mutex::new(None);
    const REMEMBER: usize = 1024;
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        State {
            rng: nanos ^ (u64::from(std::process::id()) << 32),
            recent: VecDeque::new(),
        }
    });
    let span = u64::from(SERVER_PORTS.end - SERVER_PORTS.start);
    let mut chosen = None;
    for _ in 0..256 {
        // splitmix64
        st.rng = st.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = st.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let port = SERVER_PORTS.start + (z % span) as u16;
        if !st.recent.contains(&port) && TcpListener::bind(("127.0.0.1", port)).is_ok() {
            chosen = Some(port);
            break;
        }
    }
    let port = match chosen {
        Some(p) => p,
        None => TcpListener::bind("127.0.0.1:0")?.local_addr()?.port(),
    };
    if st.recent.len() == REMEMBER {
        st.recent.pop_front();
    }
    st.recent.push_back(port);
    Ok(port)
}

/// Why a read did not produce what was wanted.
#[derive(Debug)]
pub(crate) enum NetError {
    /// The deadline passed; `partial` is what had arrived.
    Timeout {
        partial: Vec<u8>,
    },
    /// The peer closed the connection; `partial` is what had arrived.
    Closed {
        partial: Vec<u8>,
    },
    Io(io::Error),
    /// The bytes are not the expected protocol.
    Protocol(String),
    Interrupted,
}

impl NetError {
    /// A sentence such as `timed out waiting for an HTTP response (nothing received)`.
    pub(crate) fn describe(&self, waiting_for: &str) -> String {
        let got = |p: &[u8]| {
            if p.is_empty() {
                "nothing received".to_string()
            } else {
                format!("received so far: {}", quoted(p, 200))
            }
        };
        match self {
            NetError::Timeout { partial } => {
                format!("timed out waiting for {waiting_for} ({})", got(partial))
            }
            NetError::Closed { partial } if partial.is_empty() => {
                format!(
                    "the connection was closed while waiting for {waiting_for} (nothing received)"
                )
            }
            NetError::Closed { partial } => {
                format!(
                    "the connection was closed while waiting for {waiting_for} ({})",
                    got(partial)
                )
            }
            NetError::Io(e) => format!("connection error while waiting for {waiting_for}: {e}"),
            NetError::Protocol(m) => format!("{m} (while reading {waiting_for})"),
            NetError::Interrupted => "interrupted".to_string(),
        }
    }
}

/// Something HTTP messages can be read from.
pub(crate) trait Source {
    /// One line including its `\n`. `Closed` at end of stream.
    fn line(&mut self, max: usize) -> Result<Vec<u8>, NetError>;
    fn exact(&mut self, n: usize) -> Result<Vec<u8>, NetError>;
    fn to_eof(&mut self, max: usize) -> Result<Vec<u8>, NetError>;
}

/// A client connection to the server under test, with a read buffer that
/// persists across steps.
pub(crate) struct Conn {
    stream: TcpStream,
    buf: Vec<u8>,
    eof: bool,
    /// The last data sent (capped), for failure reports.
    pub(crate) last_sent: Vec<u8>,
}

fn remaining(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

impl Conn {
    pub(crate) fn connect(addr: SocketAddr, deadline: Instant) -> io::Result<Conn> {
        let t = remaining(deadline).clamp(Duration::from_millis(1), Duration::from_secs(10));
        let stream = TcpStream::connect_timeout(&addr, t)?;
        let _ = stream.set_nodelay(true);
        Ok(Conn {
            stream,
            buf: Vec::new(),
            eof: false,
            last_sent: Vec::new(),
        })
    }

    pub(crate) fn send(&mut self, data: &[u8], deadline: Instant) -> io::Result<()> {
        self.last_sent = data[..data.len().min(16 * 1024)].to_vec();
        let t = remaining(deadline).max(Duration::from_millis(1));
        self.stream.set_write_timeout(Some(t))?;
        self.stream.write_all(data)?;
        self.stream.flush()
    }

    pub(crate) fn shutdown(&self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }

    /// Reads more bytes into the buffer; `Ok(0)` at end of stream.
    fn fill(&mut self, deadline: Instant) -> Result<usize, NetError> {
        if self.eof {
            return Ok(0);
        }
        let mut chunk = [0u8; 16 * 1024];
        loop {
            if is_interrupted() {
                return Err(NetError::Interrupted);
            }
            let left = remaining(deadline);
            if left.is_zero() {
                return Err(NetError::Timeout {
                    partial: self.buf.clone(),
                });
            }
            self.stream
                .set_read_timeout(Some(left.min(SLICE).max(Duration::from_millis(1))))
                .map_err(NetError::Io)?;
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    self.eof = true;
                    return Ok(0);
                }
                Ok(n) => {
                    self.buf.extend_from_slice(&chunk[..n]);
                    return Ok(n);
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) =>
                {
                    continue;
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::ConnectionReset
                            | io::ErrorKind::ConnectionAborted
                            | io::ErrorKind::BrokenPipe
                    ) =>
                {
                    self.eof = true;
                    return Ok(0);
                }
                Err(e) => return Err(NetError::Io(e)),
            }
        }
    }

    pub(crate) fn read_exact_n(
        &mut self,
        n: usize,
        deadline: Instant,
    ) -> Result<Vec<u8>, NetError> {
        while self.buf.len() < n {
            if self.fill(deadline)? == 0 {
                return Err(NetError::Closed {
                    partial: self.buf.clone(),
                });
            }
        }
        Ok(self.buf.drain(..n).collect())
    }

    pub(crate) fn read_line(&mut self, max: usize, deadline: Instant) -> Result<Vec<u8>, NetError> {
        let mut scanned = 0;
        loop {
            if let Some(i) = self.buf[scanned..].iter().position(|&b| b == b'\n') {
                let end = scanned + i + 1;
                return Ok(self.buf.drain(..end).collect());
            }
            scanned = self.buf.len();
            if scanned > max {
                return Err(NetError::Protocol(format!(
                    "a line longer than {max} bytes"
                )));
            }
            if self.fill(deadline)? == 0 {
                return Err(NetError::Closed {
                    partial: self.buf.clone(),
                });
            }
        }
    }

    pub(crate) fn read_to_eof(
        &mut self,
        max: usize,
        deadline: Instant,
    ) -> Result<Vec<u8>, NetError> {
        while self.fill(deadline)? > 0 {
            if self.buf.len() > max {
                return Err(NetError::Protocol(format!("more than {max} bytes")));
            }
        }
        Ok(std::mem::take(&mut self.buf))
    }

    /// Waits for the peer to close. `Ok(())` on close; `Err(Protocol)` if
    /// data arrives first.
    pub(crate) fn wait_closed(&mut self, deadline: Instant) -> Result<(), NetError> {
        if !self.buf.is_empty() {
            return Err(NetError::Protocol(format!(
                "unread data {}",
                quoted(&self.buf, 200)
            )));
        }
        match self.fill(deadline)? {
            0 => Ok(()),
            _ => Err(NetError::Protocol(format!(
                "data arrived instead: {}",
                quoted(&self.buf, 200)
            ))),
        }
    }

    /// A [`Source`] view with a deadline.
    pub(crate) fn source(&mut self, deadline: Instant) -> ConnSource<'_> {
        ConnSource {
            conn: self,
            deadline,
        }
    }
}

pub(crate) struct ConnSource<'a> {
    conn: &'a mut Conn,
    deadline: Instant,
}

impl Source for ConnSource<'_> {
    fn line(&mut self, max: usize) -> Result<Vec<u8>, NetError> {
        self.conn.read_line(max, self.deadline)
    }
    fn exact(&mut self, n: usize) -> Result<Vec<u8>, NetError> {
        self.conn.read_exact_n(n, self.deadline)
    }
    fn to_eof(&mut self, max: usize) -> Result<Vec<u8>, NetError> {
        self.conn.read_to_eof(max, self.deadline)
    }
}

/// A blocking reader for the server side of fixture services.
pub(crate) struct StreamSource<R> {
    pub(crate) reader: BufReader<R>,
}

fn map_io(e: io::Error) -> NetError {
    match e.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => NetError::Timeout {
            partial: Vec::new(),
        },
        io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset => NetError::Closed {
            partial: Vec::new(),
        },
        _ => NetError::Io(e),
    }
}

impl<R: Read> Source for StreamSource<R> {
    fn line(&mut self, max: usize) -> Result<Vec<u8>, NetError> {
        let mut line = Vec::new();
        let n = (&mut self.reader)
            .take(max as u64 + 1)
            .read_until(b'\n', &mut line)
            .map_err(map_io)?;
        if n == 0 {
            return Err(NetError::Closed { partial: line });
        }
        if line.len() > max {
            return Err(NetError::Protocol(format!(
                "a line longer than {max} bytes"
            )));
        }
        if !line.ends_with(b"\n") {
            return Err(NetError::Closed { partial: line });
        }
        Ok(line)
    }
    fn exact(&mut self, n: usize) -> Result<Vec<u8>, NetError> {
        let mut buf = vec![0u8; n];
        self.reader.read_exact(&mut buf).map_err(map_io)?;
        Ok(buf)
    }
    fn to_eof(&mut self, max: usize) -> Result<Vec<u8>, NetError> {
        let mut buf = Vec::new();
        (&mut self.reader)
            .take(max as u64 + 1)
            .read_to_end(&mut buf)
            .map_err(map_io)?;
        if buf.len() > max {
            return Err(NetError::Protocol(format!("more than {max} bytes")));
        }
        Ok(buf)
    }
}

/// A header list with case-insensitive lookup.
pub(crate) type Headers = Vec<(String, String)>;

pub(crate) fn header<'a>(headers: &'a Headers, name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn trim_eol(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// Reads a start line and headers.
fn read_head(src: &mut dyn Source) -> Result<(String, Headers), NetError> {
    let mut start = Vec::new();
    // Tolerate stray empty lines before a message (RFC 9112 §2.2).
    for _ in 0..4 {
        start = src.line(MAX_HEAD)?;
        if !trim_eol(&start).is_empty() {
            break;
        }
    }
    let start = String::from_utf8_lossy(trim_eol(&start)).into_owned();
    let mut headers = Vec::new();
    let mut size = start.len();
    loop {
        let line = match src.line(MAX_HEAD) {
            Ok(l) => l,
            Err(NetError::Closed { partial }) => {
                return Err(NetError::Protocol(format!(
                    "the connection was closed in the middle of the headers after {} ({})",
                    quoted(start.as_bytes(), 80),
                    lossy(&partial, 80)
                )));
            }
            Err(e) => return Err(e),
        };
        size += line.len();
        if size > MAX_HEAD {
            return Err(NetError::Protocol(format!(
                "headers larger than {MAX_HEAD} bytes"
            )));
        }
        let line = trim_eol(&line);
        if line.is_empty() {
            break;
        }
        let text = String::from_utf8_lossy(line);
        let Some((name, value)) = text.split_once(':') else {
            return Err(NetError::Protocol(format!(
                "malformed header line {}",
                quoted(line, 120)
            )));
        };
        headers.push((name.trim().to_string(), value.trim().to_string()));
    }
    Ok((start, headers))
}

/// Reads a body framed by `Transfer-Encoding: chunked` or `Content-Length`,
/// or (when `until_eof`) by the end of the connection.
fn read_body(
    src: &mut dyn Source,
    headers: &Headers,
    until_eof: bool,
) -> Result<Vec<u8>, NetError> {
    if header(headers, "transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    {
        let mut body = Vec::new();
        loop {
            let line = src.line(1024)?;
            let text = String::from_utf8_lossy(trim_eol(&line)).into_owned();
            let size_text = text.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size_text, 16).map_err(|_| {
                NetError::Protocol(format!(
                    "invalid chunk size line {}",
                    quoted(text.as_bytes(), 80)
                ))
            })?;
            if size == 0 {
                // Trailers, then the final empty line.
                loop {
                    let t = src.line(MAX_HEAD)?;
                    if trim_eol(&t).is_empty() {
                        break;
                    }
                }
                return Ok(body);
            }
            if body.len() + size > MAX_BODY {
                return Err(NetError::Protocol(format!(
                    "a body larger than {MAX_BODY} bytes"
                )));
            }
            body.extend(src.exact(size)?);
            let crlf = src.exact(2)?;
            if crlf != b"\r\n" {
                return Err(NetError::Protocol(format!(
                    "chunk data not followed by CRLF (got {})",
                    quoted(&crlf, 10)
                )));
            }
        }
    }
    if let Some(len) = header(headers, "content-length") {
        let n: usize = len.parse().map_err(|_| {
            NetError::Protocol(format!(
                "invalid Content-Length {}",
                quoted(len.as_bytes(), 40)
            ))
        })?;
        if n > MAX_BODY {
            return Err(NetError::Protocol(format!(
                "Content-Length {n} is larger than {MAX_BODY}"
            )));
        }
        return src.exact(n);
    }
    if until_eof {
        src.to_eof(MAX_BODY)
    } else {
        Ok(Vec::new())
    }
}

/// An HTTP response as received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Response {
    pub version: String,
    pub status: u16,
    pub reason: String,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Response {
    pub(crate) fn status_line(&self) -> String {
        format!("{} {}", self.status, self.reason)
            .trim_end()
            .to_string()
    }
}

/// Reads one response (skipping interim `1xx` responses). `no_body` is for
/// responses to `HEAD`.
pub(crate) fn read_response(src: &mut dyn Source, no_body: bool) -> Result<Response, NetError> {
    loop {
        let (start, headers) = read_head(src)?;
        let mut parts = start.splitn(3, ' ');
        let version = parts.next().unwrap_or("").to_string();
        let code = parts.next().unwrap_or("");
        let reason = parts.next().unwrap_or("").to_string();
        if !version.starts_with("HTTP/")
            || code.len() != 3
            || !code.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(NetError::Protocol(format!(
                "expected an HTTP status line such as \"HTTP/1.1 200 OK\", got {}",
                quoted(start.as_bytes(), 120)
            )));
        }
        let status: u16 = code.parse().unwrap_or(0);
        if (100..200).contains(&status) && status != 101 {
            continue;
        }
        let body = if no_body || (100..200).contains(&status) || status == 204 || status == 304 {
            Vec::new()
        } else {
            read_body(src, &headers, true)?
        };
        return Ok(Response {
            version,
            status,
            reason,
            headers,
            body,
        });
    }
}

/// An HTTP request as received by a fixture service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Request {
    pub method: String,
    pub target: String,
    pub version: String,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Request {
    /// Whether the client asked to close the connection after this request.
    pub(crate) fn wants_close(&self) -> bool {
        let conn = header(&self.headers, "connection").map(str::to_ascii_lowercase);
        match conn.as_deref() {
            Some(c) if c.contains("close") => true,
            Some(c) if c.contains("keep-alive") => false,
            _ => self.version != "HTTP/1.1",
        }
    }
}

pub(crate) fn read_request(src: &mut dyn Source) -> Result<Request, NetError> {
    let (start, headers) = read_head(src)?;
    let mut parts = start.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(NetError::Protocol(format!(
            "malformed request line {}",
            quoted(start.as_bytes(), 120)
        )));
    };
    let body = read_body(src, &headers, false)?;
    Ok(Request {
        method: method.to_string(),
        target: target.to_string(),
        version: version.to_string(),
        headers,
        body,
    })
}

/// Builds an HTTP/1.1 request. Adds `Host` and, when there is a body,
/// `Content-Length` unless given; adds `Connection: close` when `close`.
pub(crate) fn build_request(
    method: &str,
    target: &str,
    host: &str,
    headers: &[(String, String)],
    body: &[u8],
    close: bool,
) -> Vec<u8> {
    let mut out = format!("{method} {target} HTTP/1.1\r\n");
    let has = |n: &str| headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(n));
    if !has("host") {
        out.push_str(&format!("Host: {host}\r\n"));
    }
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    if (!body.is_empty() || matches!(method, "POST" | "PUT" | "PATCH"))
        && !has("content-length")
        && !has("transfer-encoding")
    {
        out.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    if close && !has("connection") {
        out.push_str("Connection: close\r\n");
    }
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

/// One request over a fresh connection with `Connection: close`.
pub(crate) fn one_shot(
    addr: SocketAddr,
    request: &[u8],
    no_body: bool,
    deadline: Instant,
) -> Result<Response, NetError> {
    let mut conn = Conn::connect(addr, deadline).map_err(NetError::Io)?;
    conn.send(request, deadline).map_err(NetError::Io)?;
    read_response(&mut conn.source(deadline), no_body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn src(bytes: &[u8]) -> StreamSource<Cursor<Vec<u8>>> {
        StreamSource {
            reader: BufReader::new(Cursor::new(bytes.to_vec())),
        }
    }

    #[test]
    fn parses_content_length_chunked_and_eof_bodies() {
        let r = read_response(
            &mut src(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nA\nextra"),
            false,
        )
        .unwrap();
        assert_eq!(
            (r.status, r.reason.as_str(), r.body.as_slice()),
            (200, "OK", &b"A\n"[..])
        );
        let r = read_response(
            &mut src(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3;x=y\r\nabc\r\n2\r\nde\r\n0\r\nT: 1\r\n\r\n"),
            false,
        )
        .unwrap();
        assert_eq!(r.body, b"abcde");
        let r = read_response(&mut src(b"HTTP/1.0 404 Not Found\r\n\r\nmissing"), false).unwrap();
        assert_eq!((r.status, r.body.as_slice()), (404, &b"missing"[..]));
        let r = read_response(
            &mut src(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n"),
            true,
        )
        .unwrap();
        assert!(r.body.is_empty());
        assert_eq!(r.status_line(), "200 OK");
    }

    #[test]
    fn rejects_garbage() {
        let e = read_response(&mut src(b"hello\r\n\r\n"), false).unwrap_err();
        assert!(e.describe("x").contains("expected an HTTP status line"));
        let e =
            read_response(&mut src(b"HTTP/1.1 200 OK\r\nbad header\r\n\r\n"), false).unwrap_err();
        assert!(e.describe("x").contains("malformed header"));
        let e = read_response(&mut src(b""), false).unwrap_err();
        assert!(matches!(e, NetError::Closed { .. }));
    }

    #[test]
    fn parses_requests() {
        let r = read_request(&mut src(
            b"POST /x?y HTTP/1.1\r\nHost: t\r\nContent-Length: 3\r\n\r\nabc",
        ))
        .unwrap();
        assert_eq!(
            (r.method.as_str(), r.target.as_str(), r.body.as_slice()),
            ("POST", "/x?y", &b"abc"[..])
        );
        assert!(!r.wants_close());
        let r = read_request(&mut src(b"GET / HTTP/1.0\r\n\r\n")).unwrap();
        assert!(r.wants_close());
    }

    #[test]
    fn builds_requests() {
        let r = build_request("GET", "/a", "127.0.0.1:1", &[], b"", true);
        assert_eq!(
            r,
            b"GET /a HTTP/1.1\r\nHost: 127.0.0.1:1\r\nConnection: close\r\n\r\n"
        );
        let r = build_request(
            "POST",
            "/",
            "h",
            &[("X-Key".into(), "k".into())],
            b"hi",
            false,
        );
        assert_eq!(
            r,
            b"POST / HTTP/1.1\r\nHost: h\r\nX-Key: k\r\nContent-Length: 2\r\n\r\nhi"
        );
    }
}
