// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-DRIVER · 정:IMPL-CFG-SYSTEM-FILE · 연:RULE-CHAT-FILE-UPLOAD · 연:RULE-CHAT-FILE-DOWNLOAD · model: claude-opus-5-5
//! s3 드라이버 — 키 `[접두/]{id}/{종류}` · 클라에는 서명 주소(올리기 PUT · 내려받기 GET) · 게이트웨이 자신의 HEAD · GET · PUT · DELETE 도 서명 주소로 · `endpoint` 가 있으면 경로 꼴(`{endpoint}/{버킷}/{키}`) · 없으면 AWS 가상 호스트 꼴 · 자격은 표준 사슬(환경 변수 `AWS_ACCESS_KEY_ID` · `AWS_SECRET_ACCESS_KEY` · `AWS_SESSION_TOKEN` → 인스턴스 역할 IMDSv2 · 만료 5분 전 다시 받음) · 비밀 키는 시스템 파일에 싣지 않는다.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use common::system::FileSection;
use http_body_util::{BodyExt, Empty, Full};
use hyper_util::rt::TokioIo;
use oxsig::Code;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;

use super::Variant;
use super::disk::{self, Engine, Held};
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

    pub fn url_with(&self, c: &Creds, method: &str, key: &str, secs: u64, now_ms: u64, extra: &[(&str, String)]) -> String {
        let (https, host, path) = self.where_of(key);
        let date = amz_date(now_ms);
        presign(c, &Presign { method, scheme: if https { "https" } else { "http" }, host: &host, path: &path, region: &self.region, amz_date: &date, expires: secs, extra })
    }

    pub async fn url(&self, method: &str, id: &str, v: Variant, secs: u64, extra: &[(&str, String)]) -> Result<String, Code> {
        let c = self.creds().await?;
        Ok(self.url_with(&c, method, &self.key(id, v), secs, common::now_ms(), extra))
    }

    async fn creds(&self) -> Result<Creds, Code> {
        if let Some(c) = env_creds() {
            return Ok(c);
        }
        let now = common::now_ms();
        if let Some((c, until)) = self.cached.lock().ok().and_then(|g| g.clone())
            && until > now + REFRESH_EARLY_MS
        {
            return Ok(c);
        }
        let (c, until) = imds().await.ok_or_else(|| {
            tracing::warn!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-DRIVER", "s3 credentials — no AWS_* environment and no instance role");
            Code::InternalError
        })?;
        if let Ok(mut g) = self.cached.lock() {
            *g = Some((c.clone(), until));
        }
        Ok(c)
    }

    pub async fn head(&self, id: &str, v: Variant) -> Result<Option<u64>, Code> {
        let url = self.url("HEAD", id, v, 60, &[]).await?;
        let (st, len, _) = request(&self.tls, "HEAD", &url, None, None, Sink::Head).await?;
        match st {
            200 => Ok(len),
            404 | 403 => Ok(None),
            _ => Err(Code::InternalError),
        }
    }

    pub async fn put(&self, id: &str, v: Variant, bytes: Vec<u8>, mime: &str) -> Result<(), Code> {
        let url = self.url("PUT", id, v, 300, &[]).await?;
        let (st, _, _) = request(&self.tls, "PUT", &url, Some(Bytes::from(bytes)), Some(mime), Sink::Drop).await?;
        if (200..300).contains(&st) { Ok(()) } else { Err(Code::InternalError) }
    }

    pub async fn delete(&self, id: &str, v: Variant) -> Result<(), Code> {
        let url = self.url("DELETE", id, v, 60, &[]).await?;
        let (st, _, _) = request(&self.tls, "DELETE", &url, None, None, Sink::Drop).await?;
        if (200..300).contains(&st) || st == 404 { Ok(()) } else { Err(Code::InternalError) }
    }

    pub async fn fetch(&self, id: &str, v: Variant) -> Result<Option<PathBuf>, Code> {
        let url = self.url("GET", id, v, 300, &[]).await?;
        let to = std::env::temp_dir().join(format!("oxfile-{id}-{}-{}", v.leaf(), disk::unique()));
        let (st, _, _) = request(&self.tls, "GET", &url, None, None, Sink::File(self.disk.clone(), to.clone())).await?;
        match st {
            200 => Ok(Some(to)),
            404 | 403 => {
                disk::drop_file(&self.disk, to);
                Ok(None)
            }
            _ => {
                disk::drop_file(&self.disk, to);
                Err(Code::InternalError)
            }
        }
    }
}

pub enum Sink {
    Head,
    Drop,
    File(Arc<Engine>, PathBuf),
}

pub async fn request(tls: &TlsConnector, method: &str, url: &str, body: Option<Bytes>, mime: Option<&str>, sink: Sink) -> Result<(u16, Option<u64>, ()), Code> {
    tokio::time::timeout(IO_TIMEOUT, request_once(tls, method, url, body, mime, sink)).await.unwrap_or(Err(Code::InternalError))
}

async fn request_once(tls: &TlsConnector, method: &str, url: &str, body: Option<Bytes>, mime: Option<&str>, sink: Sink) -> Result<(u16, Option<u64>, ()), Code> {
    let t = target_of(url).ok_or(Code::InternalError)?;
    let host = if (t.https && t.port == 443) || (!t.https && t.port == 80) { t.host.clone() } else { format!("{}:{}", t.host, t.port) };
    let tcp = TcpStream::connect((t.host.as_str(), t.port)).await.map_err(|_| Code::InternalError)?;
    let mut b = hyper::Request::builder().method(method).uri(t.path_query.as_str()).header(hyper::header::HOST, host);
    if let Some(m) = mime {
        b = b.header(hyper::header::CONTENT_TYPE, m);
    }
    let len = body.as_ref().map_or(0, Bytes::len);
    if method == "PUT" {
        b = b.header(hyper::header::CONTENT_LENGTH, len);
    }
    let req = b.body(Full::new(body.unwrap_or_default())).map_err(|_| Code::InternalError)?;
    if t.https {
        let name = ServerName::try_from(t.host.clone()).map_err(|_| Code::InternalError)?;
        let s = tls.connect(name, tcp).await.map_err(|_| Code::InternalError)?;
        send(TokioIo::new(s), req, sink).await
    } else {
        send(TokioIo::new(tcp), req, sink).await
    }
}

async fn send<I>(io: I, req: hyper::Request<Full<Bytes>>, sink: Sink) -> Result<(u16, Option<u64>, ()), Code>
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (mut s, conn) = hyper::client::conn::http1::handshake(io).await.map_err(|_| Code::InternalError)?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let res = s.send_request(req).await.map_err(|_| Code::InternalError)?;
    let st = res.status().as_u16();
    let len = res.headers().get(hyper::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    let mut body = res.into_body();
    match sink {
        Sink::Head => {}
        Sink::Drop => while let Some(f) = body.frame().await {
            f.map_err(|_| Code::InternalError)?;
        },
        Sink::File(d, p) => {
            let f = Held::create(&d, &p).await.map_err(|_| Code::InternalError)?;
            let mut at = 0u64;
            while let Some(fr) = body.frame().await {
                if let Ok(b) = fr.map_err(|_| Code::InternalError)?.into_data() {
                    let n = b.len() as u64;
                    f.write(at, vec![b]).await.map_err(|_| Code::InternalError)?;
                    at += n;
                }
            }
        }
    }
    Ok((st, len, ()))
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
