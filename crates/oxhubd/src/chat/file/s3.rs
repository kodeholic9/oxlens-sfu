// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-DRIVER · 정:IMPL-CFG-SYSTEM-FILE · 연:RULE-CHAT-FILE-UPLOAD · 연:RULE-CHAT-FILE-DOWNLOAD · model: claude-opus-5-5
//! s3 드라이버 — 키 `[접두/]{id}/{종류}` · 클라에는 서명 주소(올리기 PUT · 내려받기 GET) · 게이트웨이 자신의 HEAD · GET · PUT · DELETE 도 서명 주소로 · `endpoint` 가 있으면 경로 꼴(`{endpoint}/{버킷}/{키}`) · 없으면 AWS 가상 호스트 꼴 · 자격은 표준 사슬(환경 변수 `AWS_ACCESS_KEY_ID` · `AWS_SECRET_ACCESS_KEY` · `AWS_SESSION_TOKEN` → 인스턴스 역할 IMDSv2 · 만료 5분 전 다시 받음) · 비밀 키는 시스템 파일에 싣지 않는다 · 올리기 주소는 크기와 「없을 때만」을 서명에 넣는다 · 임시 자격이면 주소 수명은 자격이 끝날 때까지 · 요청 시한은 머리 30초 · 그 뒤 조각마다 30초 · 닿지 못하거나 5xx 면 저장소 장애.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use common::system::FileSection;
use http_body_util::{BodyExt, Empty, Full};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;

use super::Variant;
use super::disk::{Engine, Fault, Held, Temp};
use super::sigv4::{Creds, Presign, amz_date, enc_path, presign};

pub const REGION_DEFAULT: &str = "us-east-1";
pub const IO_TIMEOUT: Duration = Duration::from_secs(30);
const IMDS: &str = "169.254.169.254";
const REFRESH_EARLY_MS: u64 = 300_000;

pub struct S3 {
    pub bucket: String,
    pub prefix: String,
    pub region: String,
    pub endpoint: Option<Endpoint>,
    tls: TlsConnector,
    disk: Arc<Engine>,
    cached: Mutex<Option<(Creds, u64)>>,
    down: AtomicBool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub https: bool,
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub https: bool,
    pub host: String,
    pub port: u16,
    pub path_query: String,
}

pub fn endpoint_of(url: &str) -> Result<Endpoint, String> {
    let (rest, https) = match url.strip_prefix("https://") {
        Some(r) => (r, true),
        None => (url.strip_prefix("http://").ok_or_else(|| format!("file.endpoint {url:?} — http(s)://"))?, false),
    };
    let hp = rest.trim_end_matches('/');
    let (host, port) = match hp.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().map_err(|_| format!("file.endpoint {url:?} — port"))?),
        None => (hp.to_string(), if https { 443 } else { 80 }),
    };
    Ok(Endpoint { https, host, port })
}

pub fn target_of(url: &str) -> Option<Target> {
    let (rest, https) = match url.strip_prefix("https://") {
        Some(r) => (r, true),
        None => (url.strip_prefix("http://")?, false),
    };
    let (hp, pq) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match hp.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().ok()?),
        None => (hp.to_string(), if https { 443 } else { 80 }),
    };
    Some(Target { https, host, port, path_query: pq })
}

pub fn env_creds() -> Option<Creds> {
    let a = std::env::var("AWS_ACCESS_KEY_ID").ok().filter(|v| !v.is_empty())?;
    let s = std::env::var("AWS_SECRET_ACCESS_KEY").ok().filter(|v| !v.is_empty())?;
    Some(Creds { access_key: a, secret_key: s, token: std::env::var("AWS_SESSION_TOKEN").ok().filter(|v| !v.is_empty()) })
}

impl S3 {
    pub fn open(cfg: &FileSection, disk: Arc<Engine>) -> Result<S3, String> {
        let (bucket, prefix) = match cfg.base.split_once('/') {
            Some((b, p)) => (b.to_string(), p.trim_matches('/').to_string()),
            None => (cfg.base.clone(), String::new()),
        };
        if bucket.is_empty() {
            return Err("file.base — s3 는 버킷 이름".into());
        }
        let endpoint = cfg.endpoint.as_deref().map(endpoint_of).transpose()?;
        Ok(S3 {
            bucket,
            prefix,
            region: cfg.region.clone().unwrap_or_else(|| REGION_DEFAULT.into()),
            endpoint,
            tls: crate::hook::webhook::tls(),
            disk,
            cached: Mutex::new(None),
            down: AtomicBool::new(false),
        })
    }

    pub fn key(&self, id: &str, v: Variant) -> String {
        if self.prefix.is_empty() { format!("{id}/{}", v.leaf()) } else { format!("{}/{id}/{}", self.prefix, v.leaf()) }
    }

    pub fn where_of(&self, key: &str) -> (bool, String, String) {
        match &self.endpoint {
            Some(e) => {
                let host = if (e.https && e.port == 443) || (!e.https && e.port == 80) { e.host.clone() } else { format!("{}:{}", e.host, e.port) };
                (e.https, host, format!("/{}/{key}", self.bucket))
            }
            None => (true, format!("{}.s3.{}.amazonaws.com", self.bucket, self.region), format!("/{key}")),
        }
    }

    pub fn url_with(&self, c: &Creds, method: &str, key: &str, secs: u64, now_ms: u64, with: With<'_>) -> String {
        let (https, host, path) = self.where_of(key);
        let date = amz_date(now_ms);
        presign(c, &Presign { method, scheme: if https { "https" } else { "http" }, host: &host, path: &path, region: &self.region, amz_date: &date, expires: secs, extra: with.query, headers: with.headers })
    }

    pub async fn url(&self, method: &str, id: &str, v: Variant, secs: u64, with: With<'_>) -> Result<String, Fault> {
        let (c, until) = self.creds().await?;
        let now = common::now_ms();
        Ok(self.url_with(&c, method, &self.key(id, v), life(secs, until, now), now, with))
    }

    async fn creds(&self) -> Result<(Creds, Option<u64>), Fault> {
        if let Some(c) = env_creds() {
            return Ok((c, None));
        }
        let now = common::now_ms();
        if let Some((c, until)) = self.cached.lock().ok().and_then(|g| g.clone())
            && until > now + REFRESH_EARLY_MS
        {
            return Ok((c, Some(until)));
        }
        let (c, until) = imds().await.ok_or_else(|| {
            tracing::warn!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-DRIVER", "s3 credentials — no AWS_* environment and no instance role");
            Fault::Away
        })?;
        if let Ok(mut g) = self.cached.lock() {
            *g = Some((c.clone(), until));
        }
        Ok((c, Some(until)))
    }

    fn told(&self, what: &str, r: Result<Got, String>) -> Result<Got, Fault> {
        let bad = match &r {
            Ok(g) if g.status < 500 => None,
            Ok(g) => Some(format!("{what} {}", g.status)),
            Err(e) => Some(format!("{what} {e}")),
        };
        if self.down.swap(bad.is_some(), Ordering::AcqRel) != bad.is_some() {
            match &bad {
                Some(why) => tracing::warn!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-DRIVER", bucket = %self.bucket, "file store not available — file requests get 503 until it is back: {why}"),
                None => tracing::info!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-DRIVER", bucket = %self.bucket, "file store answers again"),
            }
        }
        match (bad, r) {
            (None, Ok(g)) => Ok(g),
            _ => Err(Fault::Away),
        }
    }

    fn ok(&self, what: &str, g: &Got) -> Result<(), Fault> {
        if (200..300).contains(&g.status) {
            return Ok(());
        }
        tracing::warn!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-DRIVER", bucket = %self.bucket, status = g.status, "s3 {what} refused");
        Err(Fault::Away)
    }

    pub async fn head(&self, id: &str, v: Variant) -> Result<Option<u64>, Fault> {
        let url = self.url("HEAD", id, v, 60, With::default()).await?;
        let g = self.told("HEAD", request(&self.tls, "HEAD", &url, None, &[], Sink::Head).await)?;
        if matches!(g.status, 404 | 403) {
            return Ok(None);
        }
        self.ok("HEAD", &g).map(|()| g.len)
    }

    pub async fn put(&self, id: &str, v: Variant, bytes: Vec<u8>, mime: &str) -> Result<(), Fault> {
        let url = self.url("PUT", id, v, 300, With::default()).await?;
        let g = self.told("PUT", request(&self.tls, "PUT", &url, Some(Bytes::from(bytes)), &[("content-type", mime)], Sink::Drop).await)?;
        self.ok("PUT", &g)
    }

    pub async fn delete(&self, id: &str, v: Variant) -> Result<(), Fault> {
        let url = self.url("DELETE", id, v, 60, With::default()).await?;
        let g = self.told("DELETE", request(&self.tls, "DELETE", &url, None, &[], Sink::Drop).await)?;
        if g.status == 404 { Ok(()) } else { self.ok("DELETE", &g) }
    }

    pub async fn first(&self, id: &str, v: Variant, n: usize) -> Result<Vec<u8>, Fault> {
        let url = self.url("GET", id, v, 60, With::default()).await?;
        let range = format!("bytes=0-{}", n.saturating_sub(1));
        let mut g = self.told("GET", request(&self.tls, "GET", &url, None, &[("range", &range)], Sink::First(n)).await)?;
        if g.status == 416 {
            return Ok(Vec::new());
        }
        self.ok("GET", &g).map(|()| std::mem::take(&mut g.bytes))
    }

    pub async fn fetch(&self, id: &str, v: Variant) -> Result<Temp, Fault> {
        let url = self.url("GET", id, v, 300, With::default()).await?;
        let to = Temp::new(&self.disk, id);
        let g = self.told("GET", request(&self.tls, "GET", &url, None, &[], Sink::File(self.disk.clone(), to.path.clone())).await)?;
        self.ok("GET", &g).map(|()| to)
    }
}

pub fn life(secs: u64, until: Option<u64>, now: u64) -> u64 {
    until.map_or(secs, |u| secs.min(u.saturating_sub(now) / 1_000)).max(1)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct With<'a> {
    pub query: &'a [(&'a str, String)],
    pub headers: &'a [(&'a str, String)],
}

pub enum Sink {
    Head,
    Drop,
    First(usize),
    File(Arc<Engine>, PathBuf),
}

#[derive(Debug, Default)]
pub struct Got {
    pub status: u16,
    pub len: Option<u64>,
    pub bytes: Vec<u8>,
}

async fn soon<T>(what: &str, f: impl Future<Output = T>) -> Result<T, String> {
    tokio::time::timeout(IO_TIMEOUT, f).await.map_err(|_| format!("{what}: no answer in {}s", IO_TIMEOUT.as_secs()))
}

pub async fn request(tls: &TlsConnector, method: &str, url: &str, body: Option<Bytes>, heads: &[(&str, &str)], sink: Sink) -> Result<Got, String> {
    let t = target_of(url).ok_or("url")?;
    let host = if (t.https && t.port == 443) || (!t.https && t.port == 80) { t.host.clone() } else { format!("{}:{}", t.host, t.port) };
    let tcp = soon("connect", TcpStream::connect((t.host.as_str(), t.port))).await?.map_err(|e| format!("connect: {e}"))?;
    let mut b = hyper::Request::builder().method(method).uri(t.path_query.as_str()).header(hyper::header::HOST, host);
    for (k, v) in heads {
        b = b.header(*k, *v);
    }
    let len = body.as_ref().map_or(0, Bytes::len);
    if method == "PUT" {
        b = b.header(hyper::header::CONTENT_LENGTH, len);
    }
    let req = b.body(Full::new(body.unwrap_or_default())).map_err(|e| e.to_string())?;
    if t.https {
        let name = ServerName::try_from(t.host.clone()).map_err(|e| e.to_string())?;
        let s = soon("tls", tls.connect(name, tcp)).await?.map_err(|e| format!("tls: {e}"))?;
        send(TokioIo::new(s), req, sink).await
    } else {
        send(TokioIo::new(tcp), req, sink).await
    }
}

async fn send<I>(io: I, req: hyper::Request<Full<Bytes>>, sink: Sink) -> Result<Got, String>
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (mut s, conn) = hyper::client::conn::http1::handshake(io).await.map_err(|e| e.to_string())?;
    let conn = tokio::spawn(async move {
        let _ = conn.await;
    });
    let _end = End(conn.abort_handle());
    let res = soon("answer", s.send_request(req)).await?.map_err(|e| e.to_string())?;
    let mut got = Got { status: res.status().as_u16(), ..Got::default() };
    got.len = res.headers().get(hyper::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    if matches!(sink, Sink::Head) {
        return Ok(got);
    }
    let mut body = res.into_body();
    let file = match &sink {
        Sink::File(d, p) if got.status == 200 => Some(Held::create(d, None, p).await.map_err(|e| format!("temp: {e:?}"))?),
        _ => None,
    };
    let mut at = 0u64;
    while let Some(f) = soon("bytes", body.frame()).await? {
        let Ok(b) = f.map_err(|e| e.to_string())?.into_data() else { continue };
        let n = b.len();
        if let Some(f) = &file {
            f.write(at, vec![b]).await.map_err(|e| format!("temp: {e:?}"))?;
        } else if let Sink::First(max) = &sink {
            got.bytes.extend_from_slice(&b[..n.min(max - got.bytes.len())]);
            if got.bytes.len() >= *max {
                break;
            }
        }
        at += n as u64;
    }
    if file.is_some() && got.len.is_some_and(|l| l != at) {
        return Err("bytes: ended early".into());
    }
    Ok(got)
}

struct End(tokio::task::AbortHandle);

impl Drop for End {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn imds_call(method: &str, path: &str, headers: &[(&str, &str)]) -> Option<(u16, String)> {
    let tcp = tokio::time::timeout(Duration::from_secs(1), TcpStream::connect((IMDS, 80))).await.ok()?.ok()?;
    let mut b = hyper::Request::builder().method(method).uri(path).header(hyper::header::HOST, IMDS);
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    let req = b.body(Empty::<Bytes>::new()).ok()?;
    let (mut s, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tcp)).await.ok()?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let res = tokio::time::timeout(Duration::from_secs(2), s.send_request(req)).await.ok()?.ok()?;
    let st = res.status().as_u16();
    let body = res.into_body().collect().await.ok()?.to_bytes();
    Some((st, String::from_utf8_lossy(&body).into_owned()))
}

async fn imds() -> Option<(Creds, u64)> {
    let (st, token) = imds_call("PUT", "/latest/api/token", &[("x-aws-ec2-metadata-token-ttl-seconds", "21600")]).await?;
    if st != 200 {
        return None;
    }
    let auth = [("x-aws-ec2-metadata-token", token.as_str())];
    let (st, roles) = imds_call("GET", "/latest/meta-data/iam/security-credentials/", &auth).await?;
    let role = roles.lines().next().filter(|r| st == 200 && !r.is_empty())?.to_string();
    let (st, doc) = imds_call("GET", &format!("/latest/meta-data/iam/security-credentials/{}", enc_path(&role)), &auth).await?;
    if st != 200 {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&doc).ok()?;
    let c = Creds {
        access_key: v.get("AccessKeyId")?.as_str()?.to_string(),
        secret_key: v.get("SecretAccessKey")?.as_str()?.to_string(),
        token: v.get("Token").and_then(|t| t.as_str()).map(str::to_string),
    };
    let until = v.get("Expiration").and_then(|e| e.as_str()).and_then(|e| chrono::DateTime::parse_from_rfc3339(e).ok()).map_or(0, |d| u64::try_from(d.timestamp_millis()).unwrap_or(0));
    Some((c, until))
}
