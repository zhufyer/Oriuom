//! Alnilam Net — a small, blocking HTTP/1.1 client for the engine.
//!
//! * `http://` and `https://` (TLS 1.2/1.3 via rustls + Mozilla roots from `webpki-roots`, ALPN `http/1.1`)
//! * keep-alive connection pool per origin, `Content-Length`, `chunked`, read-to-EOF bodies
//! * redirects (301/302/303/307/308, max 10), `Location` resolved against the request URL
//! * `Content-Encoding`: gzip, deflate (zlib or raw), br
//! * in-memory response cache (GET, 200, not `no-store`), shared by every thread
//! * connect / read timeouts, body size cap
//! * HTTP(S) proxy from the environment (`HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY`, `NO_PROXY`) with
//!   Basic auth, `CONNECT` tunnelling for TLS
//! * charset detection for HTML (BOM → Content-Type → `<meta charset>` prescan → UTF-8) and CSS
//!   (BOM → Content-Type → `@charset` → UTF-8) using `encoding_rs`
//! * `fetch_many`: parallel fetches on a bounded set of worker threads
//!
//! `file://` URLs are served from disk so the shell can treat local and remote pages alike.
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub use encoding_rs;
pub use url::Url;

/// Default `User-Agent`.
pub const USER_AGENT: &str = concat!(
    "Mozilla/5.0 (X11; Linux) Oriuom/",
    env!("CARGO_PKG_VERSION"),
    " Alnilam/",
    env!("CARGO_PKG_VERSION")
);

const MAX_REDIRECTS: usize = 10;
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_POOLED_PER_ORIGIN: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetError {
    InvalidUrl(String),
    UnsupportedScheme(String),
    Io(String),
    Timeout,
    Tls(String),
    Protocol(String),
    TooManyRedirects,
    TooLarge,
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NetError::InvalidUrl(u) => write!(f, "invalid URL: {u}"),
            NetError::UnsupportedScheme(s) => write!(f, "unsupported scheme: {s}"),
            NetError::Io(e) => write!(f, "I/O error: {e}"),
            NetError::Timeout => write!(f, "timed out"),
            NetError::Tls(e) => write!(f, "TLS error: {e}"),
            NetError::Protocol(e) => write!(f, "HTTP protocol error: {e}"),
            NetError::TooManyRedirects => write!(f, "too many redirects"),
            NetError::TooLarge => write!(f, "response body too large"),
        }
    }
}

impl std::error::Error for NetError {}

impl From<io::Error> for NetError {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => NetError::Timeout,
            _ => NetError::Io(e.to_string()),
        }
    }
}

/// A complete, decoded HTTP response.
#[derive(Debug, Clone)]
pub struct Response {
    /// Final URL after redirects.
    pub url: Url,
    pub status: u16,
    /// Header names are lower-cased.
    pub headers: Vec<(String, String)>,
    /// Body after transfer- and content-decoding.
    pub body: Vec<u8>,
    /// Bytes received on the wire for the body (before content decoding).
    pub wire_bytes: usize,
    pub redirects: usize,
    pub from_cache: bool,
    pub elapsed: Duration,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
    pub fn content_type(&self) -> Option<&str> {
        self.header("content-type")
    }
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
    /// Body decoded as an HTML document (BOM, Content-Type, `<meta charset>`, UTF-8).
    pub fn html_text(&self) -> (String, &'static str) {
        decode_html(&self.body, self.content_type())
    }
    /// Body decoded as a stylesheet (BOM, Content-Type, `@charset`, UTF-8).
    pub fn css_text(&self) -> String {
        decode_css(&self.body, self.content_type())
    }
}

#[derive(Debug, Clone)]
pub struct ClientOptions {
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    pub max_body: usize,
    pub user_agent: String,
    /// Honour `*_PROXY` environment variables.
    pub use_env_proxy: bool,
    pub cache: bool,
}

impl Default for ClientOptions {
    fn default() -> Self {
        ClientOptions {
            connect_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(20),
            max_body: 64 * 1024 * 1024,
            user_agent: USER_AGENT.to_owned(),
            use_env_proxy: true,
            cache: true,
        }
    }
}

#[derive(Debug, Clone)]
struct Proxy {
    host: String,
    port: u16,
    /// `Basic …` header value.
    auth: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct ProxyConfig {
    http: Option<Proxy>,
    https: Option<Proxy>,
    no_proxy: Vec<String>,
}

impl ProxyConfig {
    fn from_env() -> Self {
        let var = |names: &[&str]| names.iter().find_map(|n| std::env::var(n).ok().filter(|v| !v.trim().is_empty()));
        let all = var(&["ALL_PROXY", "all_proxy"]);
        let https = var(&["HTTPS_PROXY", "https_proxy"]).or_else(|| all.clone());
        let http = var(&["HTTP_PROXY", "http_proxy"]).or(all);
        let no_proxy = var(&["NO_PROXY", "no_proxy"])
            .map(|v| {
                v.split(',')
                    .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        ProxyConfig {
            http: http.as_deref().and_then(parse_proxy),
            https: https.as_deref().and_then(parse_proxy),
            no_proxy,
        }
    }

    fn for_url(&self, u: &Url) -> Option<&Proxy> {
        let host = u.host_str()?.to_ascii_lowercase();
        if self.no_proxy.iter().any(|n| n == "*" || host == *n || host.ends_with(&format!(".{n}"))) {
            return None;
        }
        match u.scheme() {
            "https" => self.https.as_ref(),
            _ => self.http.as_ref(),
        }
    }
}

fn parse_proxy(s: &str) -> Option<Proxy> {
    let s = if s.contains("://") { s.to_owned() } else { format!("http://{s}") };
    let u = Url::parse(&s).ok()?;
    let host = u.host_str()?.to_owned();
    let port = u.port_or_known_default().unwrap_or(8080);
    let auth = if u.username().is_empty() {
        None
    } else {
        let user = percent_decode(u.username());
        let pass = percent_decode(u.password().unwrap_or(""));
        Some(format!("Basic {}", base64_encode(format!("{user}:{pass}").as_bytes())))
    };
    Some(Proxy { host, port, auth })
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn base64_encode(d: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let b1 = c.get(1).copied().unwrap_or(0) as u32;
        let b2 = c.get(2).copied().unwrap_or(0) as u32;
        let n = (c[0] as u32) << 16 | b1 << 8 | b2;
        for i in 0..4 {
            if i <= c.len() {
                s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// A transport stream: plain TCP or TLS over TCP.
enum Stream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(s) => s.read(buf),
            Stream::Tls(s) => match s.read(buf) {
                // servers often close without close_notify; treat as EOF
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(0),
                r => r,
            },
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(s) => s.write(buf),
            Stream::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Stream::Plain(s) => s.flush(),
            Stream::Tls(s) => s.flush(),
        }
    }
}

type Conn = BufReader<Stream>;

/// Outcome of one fetch.
pub type FetchResult = Result<Arc<Response>, NetError>;
/// (scheme, host, port)
type OriginKey = (String, String, u16);

/// Raw response head + body as received (before content decoding).
struct RawResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    reusable: bool,
}

pub struct Client {
    pub options: ClientOptions,
    tls: Result<Arc<rustls::ClientConfig>, NetError>,
    proxy: ProxyConfig,
    cache: Mutex<HashMap<String, Arc<Response>>>,
    pool: Mutex<HashMap<OriginKey, Vec<Conn>>>,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

fn tls_config() -> Result<Arc<rustls::ClientConfig>, NetError> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    // Extra roots (corporate CAs) from SSL_CERT_FILE when set.
    if let Ok(path) = std::env::var("SSL_CERT_FILE") {
        use rustls::pki_types::pem::PemObject;
        if let Ok(iter) = rustls::pki_types::CertificateDer::pem_file_iter(&path) {
            for c in iter.flatten() {
                let _ = roots.add(c);
            }
        }
    }
    let provider = Arc::new(ring_provider());
    let mut cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| NetError::Tls(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(cfg))
}

/// The *ring* crypto provider (pure Rust + asm; no cmake needed, unlike aws-lc-rs).
/// rustls 0.23.48 deprecated it only for lacking post-quantum key exchange.
#[allow(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Shared TLS configuration (root store parsing happens once per process).
fn shared_tls() -> Result<Arc<rustls::ClientConfig>, NetError> {
    static CFG: OnceLock<Result<Arc<rustls::ClientConfig>, NetError>> = OnceLock::new();
    CFG.get_or_init(tls_config).clone()
}

impl Client {
    pub fn new() -> Self {
        Self::with_options(ClientOptions::default())
    }

    pub fn with_options(options: ClientOptions) -> Self {
        let tls = shared_tls();
        let proxy = if options.use_env_proxy {
            ProxyConfig::from_env()
        } else {
            ProxyConfig::default()
        };
        Client {
            options,
            tls,
            proxy,
            cache: Mutex::default(),
            pool: Mutex::default(),
        }
    }

    /// Number of cached responses.
    pub fn cache_len(&self) -> usize {
        self.cache.lock().map(|c| c.len()).unwrap_or(0)
    }

    /// GET a URL string.
    pub fn get(&self, url: &str) -> Result<Arc<Response>, NetError> {
        let u = Url::parse(url).map_err(|e| NetError::InvalidUrl(format!("{url}: {e}")))?;
        self.get_url(&u)
    }

    /// GET with redirects, decoding and caching.
    pub fn get_url(&self, url: &Url) -> Result<Arc<Response>, NetError> {
        let key = cache_key(url);
        if self.options.cache {
            if let Some(hit) = self.cache.lock().ok().and_then(|c| c.get(&key).cloned()) {
                let mut r = (*hit).clone();
                r.from_cache = true;
                r.elapsed = Duration::ZERO;
                return Ok(Arc::new(r));
            }
        }
        let start = Instant::now();
        let mut cur = url.clone();
        let mut redirects = 0;
        loop {
            if cur.scheme() == "file" {
                let path = cur.to_file_path().map_err(|_| NetError::InvalidUrl(cur.to_string()))?;
                let body = std::fs::read(&path)?;
                let ct = guess_content_type(cur.path());
                return Ok(Arc::new(Response {
                    url: cur,
                    status: 200,
                    headers: vec![("content-type".into(), ct.into())],
                    wire_bytes: body.len(),
                    body,
                    redirects,
                    from_cache: false,
                    elapsed: start.elapsed(),
                }));
            }
            let raw = self.request(&cur)?;
            if matches!(raw.status, 301 | 302 | 303 | 307 | 308) {
                if let Some(loc) = raw.headers.iter().find(|(k, _)| k == "location").map(|(_, v)| v.clone()) {
                    redirects += 1;
                    if redirects > MAX_REDIRECTS {
                        return Err(NetError::TooManyRedirects);
                    }
                    cur = cur.join(loc.trim()).map_err(|e| NetError::InvalidUrl(format!("{loc}: {e}")))?;
                    continue;
                }
            }
            let wire_bytes = raw.body.len();
            let encoding = raw.headers.iter().find(|(k, _)| k == "content-encoding").map(|(_, v)| v.to_ascii_lowercase());
            let body = match encoding.as_deref() {
                Some(enc) => decode_content(enc, raw.body, self.options.max_body)?,
                None => raw.body,
            };
            let resp = Response {
                url: cur,
                status: raw.status,
                headers: raw.headers,
                body,
                wire_bytes,
                redirects,
                from_cache: false,
                elapsed: start.elapsed(),
            };
            let cacheable =
                self.options.cache && resp.status == 200 && !resp.header("cache-control").is_some_and(|c| c.to_ascii_lowercase().contains("no-store"));
            let resp = Arc::new(resp);
            if cacheable {
                if let Ok(mut c) = self.cache.lock() {
                    c.insert(key.clone(), Arc::clone(&resp));
                    if resp.redirects > 0 {
                        c.insert(cache_key(&resp.url), Arc::clone(&resp));
                    }
                }
            }
            return Ok(resp);
        }
    }

    /// Fetch many URLs in parallel on at most `workers` threads; results keep input order.
    pub fn fetch_many(&self, urls: &[Url], workers: usize) -> Vec<FetchResult> {
        let n = urls.len();
        let results: Mutex<Vec<Option<FetchResult>>> = Mutex::new((0..n).map(|_| None).collect());
        let next = std::sync::atomic::AtomicUsize::new(0);
        let workers = workers.clamp(1, 32).min(n.max(1));
        std::thread::scope(|sc| {
            for _ in 0..workers {
                sc.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    let r = self.get_url(&urls[i]);
                    if let Ok(mut v) = results.lock() {
                        v[i] = Some(r);
                    }
                });
            }
        });
        results
            .into_inner()
            .unwrap_or_default()
            .into_iter()
            .map(|r| r.unwrap_or(Err(NetError::Io("worker failed".into()))))
            .collect()
    }

    fn origin(u: &Url) -> Result<OriginKey, NetError> {
        let host = u.host_str().ok_or_else(|| NetError::InvalidUrl(u.to_string()))?.to_owned();
        let port = u.port_or_known_default().ok_or_else(|| NetError::InvalidUrl(u.to_string()))?;
        Ok((u.scheme().to_owned(), host, port))
    }

    /// [`Client::request`] with an observer. The stale-connection retry only happens when nothing was
    /// observed yet, so an observer never sees a response twice.
    fn request_with(&self, u: &Url, obs: &mut StreamState<'_>) -> Result<RawResponse, NetError> {
        let scheme = u.scheme();
        if scheme != "http" && scheme != "https" {
            return Err(NetError::UnsupportedScheme(scheme.to_owned()));
        }
        let key = Self::origin(u)?;
        let pooled = self.pool.lock().ok().and_then(|mut p| p.get_mut(&key).and_then(|v| v.pop()));
        if let Some(conn) = pooled {
            match self.exchange_with(conn, u, &key, obs) {
                Ok(r) => return Ok(r),
                Err(e) if obs.started => return Err(e),
                Err(_) => {} // stale keep-alive connection: retry on a fresh one
            }
        }
        let conn = self.connect(u, &key)?;
        self.exchange_with(conn, u, &key, obs)
    }

    /// GET with redirects and content decoding, delivering the final response's decoded body to `sink`
    /// piece by piece **while it downloads** (used for streaming HTML parsing). The complete response is
    /// returned (and cached) at the end, exactly like [`Client::get_url`].
    pub fn get_streaming(&self, url: &Url, sink: &mut dyn BodySink) -> Result<Arc<Response>, NetError> {
        let key = cache_key(url);
        if self.options.cache {
            if let Some(hit) = self.cache.lock().ok().and_then(|c| c.get(&key).cloned()) {
                let mut r = (*hit).clone();
                r.from_cache = true;
                r.elapsed = Duration::ZERO;
                sink.head(&r.url, r.status, &r.headers);
                sink.data(&r.body);
                return Ok(Arc::new(r));
            }
        }
        if url.scheme() == "file" {
            let r = self.get_url(url)?;
            sink.head(&r.url, r.status, &r.headers);
            sink.data(&r.body);
            return Ok(r);
        }
        let start = Instant::now();
        let mut cur = url.clone();
        let mut redirects = 0;
        loop {
            let mut st = StreamState {
                sink: &mut *sink,
                url: cur.clone(),
                decoder: None,
                decoded: Vec::new(),
                max: self.options.max_body,
                started: false,
            };
            let raw = self.request_with(&cur, &mut st)?;
            let (decoder, mut decoded, max) = (st.decoder.take(), std::mem::take(&mut st.decoded), st.max);
            if matches!(raw.status, 301 | 302 | 303 | 307 | 308) {
                if let Some(loc) = raw.headers.iter().find(|(k, _)| k == "location").map(|(_, v)| v.clone()) {
                    redirects += 1;
                    if redirects > MAX_REDIRECTS {
                        return Err(NetError::TooManyRedirects);
                    }
                    cur = cur.join(loc.trim()).map_err(|e| NetError::InvalidUrl(format!("{loc}: {e}")))?;
                    continue;
                }
            }
            match decoder {
                Some(Ok(d)) => {
                    let tail = d.finish()?;
                    if !tail.is_empty() {
                        sink.data(&tail);
                        decoded.extend_from_slice(&tail);
                    }
                }
                Some(Err(e)) => return Err(e),
                None => {}
            }
            if decoded.len() > max {
                return Err(NetError::TooLarge);
            }
            let wire_bytes = raw.body.len();
            let resp = Arc::new(Response {
                url: cur,
                status: raw.status,
                headers: raw.headers,
                body: decoded,
                wire_bytes,
                redirects,
                from_cache: false,
                elapsed: start.elapsed(),
            });
            self.store(&key, &resp);
            return Ok(resp);
        }
    }

    fn store(&self, key: &str, resp: &Arc<Response>) {
        let cacheable = self.options.cache && resp.status == 200 && !resp.header("cache-control").is_some_and(|c| c.to_ascii_lowercase().contains("no-store"));
        if cacheable {
            if let Ok(mut c) = self.cache.lock() {
                c.insert(key.to_owned(), Arc::clone(resp));
                if resp.redirects > 0 {
                    c.insert(cache_key(&resp.url), Arc::clone(resp));
                }
            }
        }
    }

    /// One request/response exchange (no redirect handling). Retries once on a stale pooled connection.
    fn request(&self, u: &Url) -> Result<RawResponse, NetError> {
        let scheme = u.scheme();
        if scheme != "http" && scheme != "https" {
            return Err(NetError::UnsupportedScheme(scheme.to_owned()));
        }
        let key = Self::origin(u)?;
        let pooled = self.pool.lock().ok().and_then(|mut p| p.get_mut(&key).and_then(|v| v.pop()));
        if let Some(conn) = pooled {
            if let Ok(r) = self.exchange(conn, u, &key) {
                return Ok(r);
            }
            // stale keep-alive connection: fall through to a fresh one
        }
        let conn = self.connect(u, &key)?;
        self.exchange(conn, u, &key)
    }

    fn exchange(&self, conn: Conn, u: &Url, key: &OriginKey) -> Result<RawResponse, NetError> {
        self.exchange_with(conn, u, key, &mut NoObserver)
    }

    fn exchange_with(&self, mut conn: Conn, u: &Url, key: &OriginKey, obs: &mut dyn Observer) -> Result<RawResponse, NetError> {
        let proxy = self.proxy.for_url(u);
        let plain_via_proxy = u.scheme() == "http" && proxy.is_some();
        let target = if plain_via_proxy {
            u.as_str().split('#').next().unwrap_or(u.as_str()).to_owned()
        } else {
            let mut t = u.path().to_owned();
            if let Some(q) = u.query() {
                t.push('?');
                t.push_str(q);
            }
            t
        };
        let host_hdr = match u.port() {
            Some(p) => format!("{}:{p}", key.1),
            None => key.1.clone(),
        };
        let mut req = format!(
            "GET {target} HTTP/1.1\r\nHost: {host_hdr}\r\nUser-Agent: {}\r\nAccept: */*\r\nAccept-Encoding: gzip, deflate, br\r\nAccept-Language: fa, en;q=0.8\r\nConnection: keep-alive\r\n",
            self.options.user_agent
        );
        if plain_via_proxy {
            if let Some(a) = proxy.and_then(|p| p.auth.as_ref()) {
                req.push_str(&format!("Proxy-Authorization: {a}\r\n"));
            }
        }
        req.push_str("\r\n");
        conn.get_mut().write_all(req.as_bytes())?;
        conn.get_mut().flush()?;
        let raw = read_response_with(&mut conn, self.options.max_body, false, obs)?;
        if raw.reusable {
            if let Ok(mut p) = self.pool.lock() {
                let v = p.entry(key.clone()).or_default();
                if v.len() < MAX_POOLED_PER_ORIGIN {
                    v.push(conn);
                }
            }
        }
        Ok(raw)
    }

    fn tcp(&self, host: &str, port: u16) -> Result<TcpStream, NetError> {
        let addrs = (host, port).to_socket_addrs().map_err(|e| NetError::Io(format!("resolve {host}: {e}")))?;
        let mut last = NetError::Io(format!("no addresses for {host}"));
        for a in addrs {
            match TcpStream::connect_timeout(&a, self.options.connect_timeout) {
                Ok(s) => {
                    s.set_read_timeout(Some(self.options.read_timeout))?;
                    s.set_write_timeout(Some(self.options.read_timeout))?;
                    let _ = s.set_nodelay(true);
                    return Ok(s);
                }
                Err(e) => last = e.into(),
            }
        }
        Err(last)
    }

    fn connect(&self, u: &Url, key: &OriginKey) -> Result<Conn, NetError> {
        let (scheme, host, port) = (key.0.as_str(), key.1.as_str(), key.2);
        let proxy = self.proxy.for_url(u);
        let tcp = match proxy {
            Some(p) => {
                let mut s = self.tcp(&p.host, p.port)?;
                if scheme == "https" {
                    let mut req = format!(
                        "CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\nUser-Agent: {}\r\n",
                        self.options.user_agent
                    );
                    if let Some(a) = &p.auth {
                        req.push_str(&format!("Proxy-Authorization: {a}\r\n"));
                    }
                    req.push_str("\r\n");
                    s.write_all(req.as_bytes())?;
                    // read the CONNECT response head byte by byte so no TLS bytes are swallowed
                    let head = read_head_unbuffered(&mut s)?;
                    let status = head.split_whitespace().nth(1).and_then(|c| c.parse::<u16>().ok()).unwrap_or(0);
                    if !(200..300).contains(&status) {
                        return Err(NetError::Protocol(format!("proxy CONNECT failed with status {status}")));
                    }
                }
                s
            }
            None => self.tcp(host, port)?,
        };
        let stream = if scheme == "https" {
            let name = rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|e| NetError::Tls(e.to_string()))?;
            let cfg = self.tls.clone()?;
            let conn = rustls::ClientConnection::new(cfg, name).map_err(|e| NetError::Tls(e.to_string()))?;
            Stream::Tls(Box::new(rustls::StreamOwned::new(conn, tcp)))
        } else {
            Stream::Plain(tcp)
        };
        Ok(BufReader::with_capacity(32 * 1024, stream))
    }
}

fn cache_key(u: &Url) -> String {
    let s = u.as_str();
    s.split('#').next().unwrap_or(s).to_owned()
}

fn guess_content_type(path: &str) -> &'static str {
    let p = path.to_ascii_lowercase();
    if p.ends_with(".css") {
        "text/css"
    } else if p.ends_with(".png") {
        "image/png"
    } else if p.ends_with(".jpg") || p.ends_with(".jpeg") {
        "image/jpeg"
    } else {
        "text/html"
    }
}

fn read_head_unbuffered(s: &mut TcpStream) -> Result<String, NetError> {
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if s.read(&mut b)? == 0 {
            return Err(NetError::Protocol("proxy closed connection".into()));
        }
        head.push(b[0]);
        if head.len() > MAX_HEADER_BYTES {
            return Err(NetError::Protocol("proxy response head too large".into()));
        }
    }
    Ok(String::from_utf8_lossy(&head).into_owned())
}

fn read_line<R: BufRead>(r: &mut R, budget: &mut usize) -> Result<String, NetError> {
    let mut buf = Vec::new();
    let n = r.take(*budget as u64 + 1).read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Err(NetError::Protocol("connection closed".into()));
    }
    if n > *budget {
        return Err(NetError::Protocol("header section too large".into()));
    }
    *budget -= n;
    while buf.last().is_some_and(|&c| c == b'\n' || c == b'\r') {
        buf.pop();
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Sees a response's head and wire body pieces while it is being read.
trait Observer {
    fn head(&mut self, status: u16, headers: &[(String, String)]);
    fn body(&mut self, piece: &[u8]);
}

struct NoObserver;

impl Observer for NoObserver {
    fn head(&mut self, _: u16, _: &[(String, String)]) {}
    fn body(&mut self, _: &[u8]) {}
}

/// Streams the decoded body of the final response to a [`BodySink`].
struct StreamState<'s> {
    sink: &'s mut dyn BodySink,
    url: Url,
    decoder: Option<Result<StreamDecoder, NetError>>,
    decoded: Vec<u8>,
    max: usize,
    started: bool,
}

impl Observer for StreamState<'_> {
    fn head(&mut self, status: u16, headers: &[(String, String)]) {
        self.started = true;
        if matches!(status, 301 | 302 | 303 | 307 | 308) && headers.iter().any(|(k, _)| k == "location") {
            return; // a redirect: its body is not the document
        }
        let enc = headers.iter().find(|(k, _)| k == "content-encoding").map(|(_, v)| v.to_ascii_lowercase());
        self.decoder = Some(StreamDecoder::new(enc.as_deref().unwrap_or("")));
        self.sink.head(&self.url, status, headers);
    }
    fn body(&mut self, piece: &[u8]) {
        if let Some(Ok(d)) = self.decoder.as_mut() {
            match d.write(piece) {
                Ok(out) if !out.is_empty() => {
                    if self.decoded.len() + out.len() <= self.max {
                        self.sink.data(&out);
                        self.decoded.extend_from_slice(&out);
                    }
                }
                Ok(_) => {}
                Err(e) => self.decoder = Some(Err(e)),
            }
        }
    }
}

/// Body bytes are read in pieces of this size so streaming consumers see them early.
const BODY_PIECE: usize = 16 * 1024;

/// Parse one HTTP/1.x response from `r` (`head_only` skips the body, for HEAD requests), reporting the head (status, headers) as soon as it is parsed and every body
/// piece (as received on the wire, before content decoding) as it arrives.
fn read_response_with<R: BufRead>(r: &mut R, max_body: usize, head_only: bool, obs: &mut dyn Observer) -> Result<RawResponse, NetError> {
    let mut budget = MAX_HEADER_BYTES;
    let (status, version, headers) = loop {
        let line = read_line(r, &mut budget)?;
        let mut parts = line.splitn(3, ' ');
        let version = parts.next().unwrap_or("").to_owned();
        if !version.starts_with("HTTP/") {
            return Err(NetError::Protocol(format!("bad status line: {line:.60}")));
        }
        let status: u16 = parts
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| NetError::Protocol(format!("bad status: {line:.60}")))?;
        let mut headers = Vec::new();
        loop {
            let h = read_line(r, &mut budget)?;
            if h.is_empty() {
                break;
            }
            if let Some((k, v)) = h.split_once(':') {
                headers.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
            }
        }
        if (100..200).contains(&status) && status != 101 {
            continue; // 100 Continue / 103 Early Hints
        }
        break (status, version, headers);
    };
    let hdr = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
    let conn_close = hdr("connection").is_some_and(|v| v.eq_ignore_ascii_case("close")) || version == "HTTP/1.0";
    let chunked = hdr("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let length: Option<usize> = hdr("content-length").and_then(|v| v.trim().parse().ok());
    let no_body = head_only || status == 204 || status == 304;
    obs.head(status, &headers);
    let mut body = Vec::new();
    // read `n` bytes in pieces, reporting each
    let mut read_n = |r: &mut R, body: &mut Vec<u8>, n: usize| -> Result<(), NetError> {
        let mut left = n;
        while left > 0 {
            let k = left.min(BODY_PIECE);
            let start = body.len();
            body.resize(start + k, 0);
            r.read_exact(&mut body[start..])?;
            obs.body(&body[start..]);
            left -= k;
        }
        Ok(())
    };
    let reusable;
    if no_body {
        reusable = !conn_close;
    } else if chunked {
        loop {
            let mut line_budget = 4096;
            let line = read_line(r, &mut line_budget)?;
            let size_s = line.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size_s, 16).map_err(|_| NetError::Protocol(format!("bad chunk size: {size_s:.20}")))?;
            if size == 0 {
                // trailers
                let mut b = MAX_HEADER_BYTES;
                while !read_line(r, &mut b)?.is_empty() {}
                break;
            }
            if body.len() + size > max_body {
                return Err(NetError::TooLarge);
            }
            read_n(r, &mut body, size)?;
            let mut crlf = [0u8; 2];
            r.read_exact(&mut crlf)?;
        }
        reusable = !conn_close;
    } else if let Some(len) = length {
        if len > max_body {
            return Err(NetError::TooLarge);
        }
        read_n(r, &mut body, len)?;
        reusable = !conn_close;
    } else {
        let mut piece = vec![0u8; BODY_PIECE];
        loop {
            let k = r.read(&mut piece)?;
            if k == 0 {
                break;
            }
            if body.len() + k > max_body {
                return Err(NetError::TooLarge);
            }
            body.extend_from_slice(&piece[..k]);
            obs.body(&piece[..k]);
        }
        reusable = false;
    }
    Ok(RawResponse {
        status,
        headers,
        body,
        reusable,
    })
}

/// Receiver of a streamed response ([`Client::get_streaming`]).
pub trait BodySink {
    /// Status and headers of the final (non-redirect) response, before any body data.
    fn head(&mut self, url: &Url, status: u16, headers: &[(String, String)]);
    /// The next piece of the content-decoded body.
    fn data(&mut self, bytes: &[u8]);
}

/// Incremental `Content-Encoding` decoder (identity, gzip, deflate, br).
enum StreamDecoder {
    Identity,
    Gzip(Box<flate2::write::MultiGzDecoder<Vec<u8>>>),
    /// deflate: zlib or raw, decided by the first byte
    Deflate(Option<Box<dyn DeflateSink>>),
    Brotli(Box<brotli_decompressor::DecompressorWriter<Vec<u8>>>),
}

/// Object-safe view of the two flate2 deflate writers.
trait DeflateSink: Write {
    fn out(&mut self) -> &mut Vec<u8>;
    fn done(self: Box<Self>) -> io::Result<Vec<u8>>;
}

impl DeflateSink for flate2::write::ZlibDecoder<Vec<u8>> {
    fn out(&mut self) -> &mut Vec<u8> {
        self.get_mut()
    }
    fn done(self: Box<Self>) -> io::Result<Vec<u8>> {
        self.finish()
    }
}

impl DeflateSink for flate2::write::DeflateDecoder<Vec<u8>> {
    fn out(&mut self) -> &mut Vec<u8> {
        self.get_mut()
    }
    fn done(self: Box<Self>) -> io::Result<Vec<u8>> {
        self.finish()
    }
}

impl StreamDecoder {
    fn new(encodings: &str) -> Result<Self, NetError> {
        let list: Vec<&str> = encodings.split(',').map(str::trim).filter(|e| !e.is_empty() && *e != "identity").collect();
        Ok(match list.as_slice() {
            [] => StreamDecoder::Identity,
            ["gzip" | "x-gzip"] => StreamDecoder::Gzip(Box::new(flate2::write::MultiGzDecoder::new(Vec::new()))),
            ["deflate"] => StreamDecoder::Deflate(None),
            ["br"] => StreamDecoder::Brotli(Box::new(brotli_decompressor::DecompressorWriter::new(Vec::new(), 16 * 1024))),
            _ => return Err(NetError::Protocol(format!("unsupported streamed content-encoding {encodings}"))),
        })
    }

    /// Feed wire bytes; returns the newly decoded bytes.
    fn write(&mut self, data: &[u8]) -> Result<Vec<u8>, NetError> {
        let err = |e: io::Error| NetError::Protocol(format!("decompression failed: {e}"));
        Ok(match self {
            StreamDecoder::Identity => data.to_vec(),
            StreamDecoder::Gzip(d) => {
                d.write_all(data).map_err(err)?;
                std::mem::take(d.get_mut())
            }
            StreamDecoder::Deflate(d) => {
                let sink = d.get_or_insert_with(|| -> Box<dyn DeflateSink> {
                    // zlib streams start with a CMF byte whose low nibble is 8 (deflate)
                    if data.first().is_some_and(|b| b & 0x0f == 8) {
                        Box::new(flate2::write::ZlibDecoder::new(Vec::new()))
                    } else {
                        Box::new(flate2::write::DeflateDecoder::new(Vec::new()))
                    }
                });
                sink.write_all(data).map_err(err)?;
                std::mem::take(sink.out())
            }
            StreamDecoder::Brotli(d) => {
                d.write_all(data).map_err(err)?;
                std::mem::take(d.get_mut())
            }
        })
    }

    /// End of input: the remaining decoded bytes.
    fn finish(self) -> Result<Vec<u8>, NetError> {
        let err = |e: io::Error| NetError::Protocol(format!("decompression failed: {e}"));
        match self {
            StreamDecoder::Identity | StreamDecoder::Deflate(None) => Ok(Vec::new()),
            StreamDecoder::Gzip(d) => d.finish().map_err(err),
            StreamDecoder::Deflate(Some(d)) => d.done().map_err(err),
            StreamDecoder::Brotli(mut d) => {
                d.close().map_err(err)?;
                Ok(std::mem::take(d.get_mut()))
            }
        }
    }
}

/// Undo `Content-Encoding` (possibly a comma-separated list, applied in order).
pub fn decode_content(encodings: &str, body: Vec<u8>, max: usize) -> Result<Vec<u8>, NetError> {
    let mut data = body;
    for enc in encodings.split(',').map(|e| e.trim()).rev() {
        data = match enc {
            "" | "identity" => data,
            "gzip" | "x-gzip" => read_capped(flate2::read::MultiGzDecoder::new(&data[..]), max)?,
            "deflate" => {
                // RFC says zlib-wrapped; some servers send raw deflate
                match read_capped(flate2::read::ZlibDecoder::new(&data[..]), max) {
                    Ok(v) => v,
                    Err(NetError::TooLarge) => return Err(NetError::TooLarge),
                    Err(_) => read_capped(flate2::read::DeflateDecoder::new(&data[..]), max)?,
                }
            }
            "br" => read_capped(brotli_decompressor::Decompressor::new(&data[..], 16 * 1024), max)?,
            other => return Err(NetError::Protocol(format!("unsupported content-encoding {other}"))),
        };
    }
    Ok(data)
}

fn read_capped<R: Read>(r: R, max: usize) -> Result<Vec<u8>, NetError> {
    let mut out = Vec::new();
    r.take(max as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| NetError::Protocol(format!("decompression failed: {e}")))?;
    if out.len() > max {
        return Err(NetError::TooLarge);
    }
    Ok(out)
}

/// `charset=` parameter of a Content-Type header value.
pub fn charset_param(content_type: &str) -> Option<&str> {
    content_type.split(';').skip(1).find_map(|p| {
        let (k, v) = p.split_once('=')?;
        k.trim()
            .eq_ignore_ascii_case("charset")
            .then(|| v.trim().trim_matches(|c| c == '"' || c == '\''))
    })
}

/// HTML encoding sniffing prescan (simplified WHATWG): `<meta charset=…>` or
/// `<meta http-equiv=content-type content="…; charset=…">` within the first 1024 bytes.
pub fn sniff_meta_charset(bytes: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    let head = &bytes[..bytes.len().min(1024)];
    let lower: Vec<u8> = head.iter().map(|b| b.to_ascii_lowercase()).collect();
    let mut i = 0;
    while let Some(off) = find(&lower[i..], b"<meta") {
        let start = i + off + 5;
        let end = lower[start..].iter().position(|&c| c == b'>').map(|e| start + e).unwrap_or(lower.len());
        let tag = &lower[start..end];
        if let Some(p) = find(tag, b"charset") {
            let mut rest = &tag[p + 7..];
            while rest.first().is_some_and(|c| c.is_ascii_whitespace()) {
                rest = &rest[1..];
            }
            if let Some(r) = rest.strip_prefix(b"=") {
                let r: &[u8] = r.iter().position(|c| !c.is_ascii_whitespace()).map(|s| &r[s..]).unwrap_or(&[]);
                let r = r.strip_prefix(b"\"").or_else(|| r.strip_prefix(b"'")).unwrap_or(r);
                let label_end = r
                    .iter()
                    .position(|&c| matches!(c, b'"' | b'\'' | b';' | b'/') || c.is_ascii_whitespace())
                    .unwrap_or(r.len());
                if let Some(enc) = encoding_rs::Encoding::for_label(&r[..label_end]) {
                    // a meta charset of UTF-16 means UTF-8 (the bytes are ASCII-compatible)
                    return Some(if enc == encoding_rs::UTF_16LE || enc == encoding_rs::UTF_16BE {
                        encoding_rs::UTF_8
                    } else {
                        enc
                    });
                }
            }
        }
        i = end.max(start);
        if i >= lower.len() {
            break;
        }
    }
    None
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

/// Decode an HTML document: BOM → Content-Type charset → `<meta>` prescan → UTF-8.
/// Returns the text and the encoding name used.
pub fn decode_html(bytes: &[u8], content_type: Option<&str>) -> (String, &'static str) {
    let enc = detect_html_encoding(bytes, content_type);
    let (text, used, _) = enc.decode(bytes);
    (text.into_owned(), used.name())
}

/// Encoding of an HTML document from (a prefix of) its bytes: BOM → Content-Type charset →
/// `<meta charset>` prescan → UTF-8. Streaming decoders call this on the first 1024 bytes.
pub fn detect_html_encoding(bytes: &[u8], content_type: Option<&str>) -> &'static encoding_rs::Encoding {
    encoding_rs::Encoding::for_bom(bytes)
        .map(|(e, _)| e)
        .or_else(|| {
            content_type
                .and_then(charset_param)
                .and_then(|c| encoding_rs::Encoding::for_label(c.as_bytes()))
        })
        .or_else(|| sniff_meta_charset(bytes))
        .unwrap_or(encoding_rs::UTF_8)
}

/// Decode a stylesheet: BOM → Content-Type charset → `@charset "…";` → UTF-8.
pub fn decode_css(bytes: &[u8], content_type: Option<&str>) -> String {
    let at_charset = || {
        let rest = bytes.strip_prefix(b"@charset \"")?;
        let end = rest.iter().position(|&c| c == b'"')?;
        encoding_rs::Encoding::for_label(&rest[..end])
    };
    let enc = encoding_rs::Encoding::for_bom(bytes)
        .map(|(e, _)| e)
        .or_else(|| {
            content_type
                .and_then(charset_param)
                .and_then(|c| encoding_rs::Encoding::for_label(c.as_bytes()))
        })
        .or_else(at_charset)
        .unwrap_or(encoding_rs::UTF_8);
    enc.decode(bytes).0.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A tiny scripted HTTP server: for each accepted connection, serve responses chosen by request path.
    fn serve(handler: fn(&str) -> Vec<u8>, conns: usize) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = l.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            for _ in 0..conns {
                let Ok((s, _)) = l.accept() else { return };
                std::thread::spawn(move || {
                    let mut r = BufReader::new(s);
                    loop {
                        let mut line = String::new();
                        if r.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                        let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
                        loop {
                            let mut h = String::new();
                            if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                                break;
                            }
                        }
                        let resp = handler(&path);
                        if r.get_mut().write_all(&resp).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        port
    }

    fn gzip(d: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let _ = e.write_all(d);
        e.finish().unwrap_or_default()
    }

    fn handler(path: &str) -> Vec<u8> {
        match path {
            "/redirect" => b"HTTP/1.1 302 Found\r\nLocation: /chunked\r\nContent-Length: 0\r\n\r\n".to_vec(),
            "/chunked" => {
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: text/html\r\n\r\n5\r\nhello\r\n7;ext=1\r\n, world\r\n0\r\n\r\n".to_vec()
            }
            "/gzip" => {
                let body = gzip("سلام gzip".as_bytes());
                let mut v = format!("HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
                v.extend(body);
                v
            }
            "/latin1" => {
                let body: &[u8] = b"<meta charset=\"windows-1252\"><p>caf\xe9 \x80 1</p>";
                let mut v = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
                v.extend_from_slice(body);
                v
            }
            "/big-gzip" | "/big-br" | "/big-deflate" => {
                let body = big_body();
                let (enc, wire) = match path {
                    "/big-gzip" => ("gzip", gzip(&body)),
                    "/big-deflate" => {
                        let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                        let _ = e.write_all(&body);
                        ("deflate", e.finish().unwrap_or_default())
                    }
                    _ => {
                        let mut out = Vec::new();
                        // brotli test vector: stored (uncompressed) meta-blocks are valid brotli
                        out.extend(brotli_stored(&body));
                        ("br", out)
                    }
                };
                // chunked, in 1000-byte chunks
                let mut v = format!("HTTP/1.1 200 OK\r\nContent-Encoding: {enc}\r\nTransfer-Encoding: chunked\r\n\r\n").into_bytes();
                for c in wire.chunks(1000) {
                    v.extend(format!("{:x}\r\n", c.len()).into_bytes());
                    v.extend_from_slice(c);
                    v.extend_from_slice(b"\r\n");
                }
                v.extend_from_slice(b"0\r\n\r\n");
                v
            }
            _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\nno".to_vec(),
        }
    }

    fn big_body() -> Vec<u8> {
        (0..40_000u32).flat_map(|i| format!("<p>{i}</p>").into_bytes()).collect()
    }

    /// Minimal brotli encoder producing uncompressed meta-blocks (RFC 7932 §9.2), for tests.
    fn brotli_stored(data: &[u8]) -> Vec<u8> {
        struct Bits {
            out: Vec<u8>,
            acc: u64,
            n: u32,
        }
        impl Bits {
            fn put(&mut self, v: u64, bits: u32) {
                self.acc |= v << self.n;
                self.n += bits;
                while self.n >= 8 {
                    self.out.push(self.acc as u8);
                    self.acc >>= 8;
                    self.n -= 8;
                }
            }
            fn align(&mut self) {
                if self.n > 0 {
                    self.put(0, 8 - self.n);
                }
            }
        }
        let mut b = Bits { out: Vec::new(), acc: 0, n: 0 };
        b.put(0, 1); // WBITS = 16
        for chunk in data.chunks(65_536) {
            b.put(0, 1); // ISLAST = 0
            b.put(0, 2); // MNIBBLES = 4
            b.put((chunk.len() - 1) as u64, 16); // MLEN - 1
            b.put(1, 1); // ISUNCOMPRESSED
            b.align();
            b.out.extend_from_slice(chunk);
        }
        b.put(1, 1); // ISLAST
        b.put(1, 1); // ISLASTEMPTY
        b.align();
        b.out
    }

    struct Collect {
        head: Option<(u16, String)>,
        pieces: Vec<Vec<u8>>,
    }

    impl BodySink for Collect {
        fn head(&mut self, url: &Url, status: u16, _: &[(String, String)]) {
            self.head = Some((status, url.path().to_owned()));
        }
        fn data(&mut self, bytes: &[u8]) {
            self.pieces.push(bytes.to_vec());
        }
    }

    #[test]
    fn streaming_body_in_pieces_with_decoding_and_redirect() {
        let port = serve(handler, 8);
        let c = local_client();
        for path in ["/big-gzip", "/big-br", "/big-deflate"] {
            let mut sink = Collect {
                head: None,
                pieces: Vec::new(),
            };
            let u = Url::parse(&format!("http://127.0.0.1:{port}{path}")).expect("url");
            let r = c.get_streaming(&u, &mut sink).expect("stream");
            let joined: Vec<u8> = sink.pieces.concat();
            assert_eq!(joined, big_body(), "{path}: streamed bytes equal the body");
            assert_eq!(r.body, joined);
            assert!(sink.pieces.len() > 3, "{path}: delivered in {} pieces", sink.pieces.len());
        }
        // redirects are followed and only the final response reaches the sink
        let mut sink = Collect {
            head: None,
            pieces: Vec::new(),
        };
        let u = Url::parse(&format!("http://127.0.0.1:{port}/redirect")).expect("url");
        let r = c.get_streaming(&u, &mut sink).expect("stream");
        assert_eq!(sink.head, Some((200, "/chunked".to_owned())));
        assert_eq!(sink.pieces.concat(), b"hello, world");
        assert_eq!(r.redirects, 1);
        // a cache hit is delivered in one piece
        let mut sink = Collect {
            head: None,
            pieces: Vec::new(),
        };
        let r = c.get_streaming(&u, &mut sink).expect("cached");
        assert!(r.from_cache);
        assert_eq!(sink.pieces.concat(), b"hello, world");
    }

    fn local_client() -> Client {
        Client::with_options(ClientOptions {
            use_env_proxy: false,
            read_timeout: Duration::from_secs(5),
            ..ClientOptions::default()
        })
    }

    #[test]
    fn redirect_chunked_keepalive_and_cache() {
        let port = serve(handler, 4);
        let c = local_client();
        let r = c.get(&format!("http://127.0.0.1:{port}/redirect")).expect("fetch");
        assert_eq!(r.status, 200);
        assert_eq!(r.redirects, 1);
        assert_eq!(r.body, b"hello, world");
        assert!(r.url.as_str().ends_with("/chunked"));
        // second hit served from cache
        let r2 = c.get(&format!("http://127.0.0.1:{port}/redirect")).expect("cached");
        assert!(r2.from_cache);
        // 404 over the pooled keep-alive connection
        let r3 = c.get(&format!("http://127.0.0.1:{port}/nope")).expect("404");
        assert_eq!((r3.status, r3.body.as_slice()), (404, &b"no"[..]));
    }

    #[test]
    fn gzip_and_parallel() {
        let port = serve(handler, 8);
        let c = local_client();
        let urls: Vec<Url> = ["/gzip", "/chunked", "/nope"]
            .iter()
            .filter_map(|p| Url::parse(&format!("http://127.0.0.1:{port}{p}")).ok())
            .collect();
        let rs = c.fetch_many(&urls, 3);
        let gz = rs[0].as_ref().expect("gzip");
        assert_eq!(String::from_utf8_lossy(&gz.body), "سلام gzip");
        assert!(gz.wire_bytes != gz.body.len());
        assert_eq!(rs[1].as_ref().map(|r| r.body.clone()).unwrap_or_default(), b"hello, world");
        assert_eq!(rs[2].as_ref().map(|r| r.status).unwrap_or(0), 404);
    }

    #[test]
    fn meta_charset_detection() {
        let port = serve(handler, 1);
        let c = local_client();
        let r = c.get(&format!("http://127.0.0.1:{port}/latin1")).expect("fetch");
        let (text, enc) = r.html_text();
        assert_eq!(enc, "windows-1252");
        assert!(text.contains("café €"));
        assert_eq!(decode_html("ok".as_bytes(), None).1, "UTF-8");
        assert_eq!(decode_html(b"\xEF\xBB\xBFx", Some("text/html; charset=iso-8859-1")).1, "UTF-8", "BOM wins");
        assert_eq!(decode_html(b"\xe9", Some("text/html; charset=ISO-8859-1")).0, "é");
        assert!(decode_css(b"@charset \"windows-1256\"; a{content:\"\xc7\"}", None).contains('ا'));
    }

    #[test]
    fn content_decoders() {
        let raw = b"deflate me deflate me";
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let _ = z.write_all(raw);
        let zl = z.finish().unwrap_or_default();
        assert_eq!(decode_content("deflate", zl, 1 << 20).expect("zlib"), raw);
        let mut d = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        let _ = d.write_all(raw);
        let rd = d.finish().unwrap_or_default();
        assert_eq!(decode_content("deflate", rd, 1 << 20).expect("raw deflate"), raw);
        // hand-built brotli stream: one uncompressed meta-block "hello" + empty last meta-block
        let br: &[u8] = &[0x40, 0x00, 0x10, b'h', b'e', b'l', b'l', b'o', 0x03];
        assert_eq!(decode_content("br", br.to_vec(), 1 << 20).expect("br"), b"hello");
        assert_eq!(decode_content("gzip", gzip(&[b'a'; 4000]), 100), Err(NetError::TooLarge));
    }

    #[test]
    fn proxy_parsing_and_base64() {
        assert_eq!(base64_encode(b"user:p@ss"), "dXNlcjpwQHNz");
        let p = parse_proxy("http://us%3Aer:p%40ss@proxy.local:3128").expect("proxy");
        assert_eq!((p.host.as_str(), p.port), ("proxy.local", 3128));
        assert_eq!(p.auth.as_deref(), Some(format!("Basic {}", base64_encode(b"us:er:p@ss")).as_str()));
        let cfg = ProxyConfig {
            https: Some(p),
            http: None,
            no_proxy: vec!["internal.example".into()],
        };
        let u = |s: &str| Url::parse(s).expect("url");
        assert!(cfg.for_url(&u("https://example.com/")).is_some());
        assert!(cfg.for_url(&u("https://a.internal.example/")).is_none());
        assert!(cfg.for_url(&u("http://example.com/")).is_none());
    }
}
