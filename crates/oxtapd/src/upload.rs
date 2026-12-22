// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-REC-UNIT · 정:IMPL-CFG-SYSTEM-FILE · 연:RULE-CHAT-FILE-UPLOAD · 연:RULE-CHAT-FILE-PUT · 연:RULE-CHAT-FILE-DONE · 연:RULE-SES-BACKOFF-LADDER · model: claude-opus-5-5
//! 녹취 올리기 — 닫힌 발언 파일을 `--file-base` 의 파일 기능에 세 걸음(만들기 · 바이트 · 끝)으로 올리고 알림의 `path` 를 `files/{id}` 로 바꾼다 · 토큰은 그 방 신원(로컬 게이트웨이 `/auth/token` · 녹화 참가자) · 주소 하나가 안 닿거나 일시 실패면 다음 주소 · 모두 안 되면 다시 붙기 사다리로 다시 · 영구 실패(파일 기능 꺼짐 · 상한 · 공간 없음 · 요청 틀림)는 경고 줄 · 로컬 사본을 남긴다 · 올리기 대기 표(`.rec-up/{node}/{발언 id}.json`)는 알림이 끝날 때 지운다 · 기동 때 그 표를 다시 줄에 넣는다(사본이 없으면 표만 지운다).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::talk::Report;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{Account, Hub, room_token};

pub const UP_DIR: &str = ".rec-up";
pub const PUT_TIMEOUT: Duration = Duration::from_secs(300);
const CHUNK: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    Permanent(String),
    Again(String),
}

pub struct Uploader {
    pub root: PathBuf,
    pub node: String,
    pub local: Hub,
    pub bases: Vec<Hub>,
    pub account: Account,
    pub ladder: Vec<u64>,
}

pub fn queue_dir(root: &Path, node: &str) -> PathBuf {
    root.join(UP_DIR).join(node)
}

pub fn queue_file(root: &Path, node: &str, talk_id: &str) -> PathBuf {
    queue_dir(root, node).join(format!("{talk_id}.json"))
}

pub fn enqueue(root: &Path, node: &str, r: &Report) {
    let p = queue_file(root, node, r.talk_id());
    let done = std::fs::create_dir_all(queue_dir(root, node)).and_then(|_| std::fs::write(&p, serde_json::to_vec(r).unwrap_or_default()));
    if let Err(e) = done {
        tracing::warn!(kind = "diag", spec = "SV-IMPL-OPS-REC-UNIT", talk_id = %r.talk_id(), "rec upload queue file not written: {e}");
    }
}

pub fn dequeue(root: &Path, node: &str, talk_id: &str) {
    let _ = std::fs::remove_file(queue_file(root, node, talk_id));
}

pub fn queued(root: &Path, node: &str) -> Vec<Report> {
    let Ok(it) = std::fs::read_dir(queue_dir(root, node)) else { return Vec::new() };
    let mut v = Vec::new();
    for e in it.flatten() {
        let p = e.path();
        let r = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<Report>(&b).ok());
        match r {
            Some(r @ Report::Rec { .. }) if local_of(root, &r).is_some_and(|l| l.is_file()) => v.push(r),
            _ => {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    v.sort_by(|a, b| a.talk_id().cmp(b.talk_id()));
    v
}

pub fn local_of(root: &Path, r: &Report) -> Option<PathBuf> {
    let Report::Rec { path, .. } = r else { return None };
    let rel = path.strip_prefix("rec/")?;
    if rel.split('/').any(|s| s.is_empty() || s == "..") {
        return None;
    }
    Some(root.join("rec").join(rel))
}

pub fn space_of(r: &Report) -> Option<&str> {
    let Report::Rec { path, .. } = r else { return None };
    path.strip_prefix("rec/")?.split('/').next().filter(|s| !s.is_empty())
}

pub fn system_tls() -> Option<Arc<tokio_rustls::rustls::ClientConfig>> {
    let mut roots = tokio_rustls::rustls::RootCertStore::empty();
    for c in rustls_native_certs::load_native_certs().certs {
        let _ = roots.add(c);
    }
    let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
    let cfg = tokio_rustls::rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().ok()?.with_root_certificates(roots).with_no_client_auth();
    Some(Arc::new(cfg))
}

pub fn bases_of(list: &str, hub_base: &str, local: &Hub) -> Option<Vec<Hub>> {
    let mut v = Vec::new();
    for b in list.split(',').map(str::trim).filter(|b| !b.is_empty()) {
        if b.trim_end_matches('/') == hub_base.trim_end_matches('/') {
            v.push(local.clone());
            continue;
        }
        let (mut h, path) = presigned_target(b)?;
        h.path = if path == "/" { String::new() } else { path.trim_end_matches('/').to_string() };
        v.push(h);
    }
    (!v.is_empty()).then_some(v)
}

pub fn permanent(status: u16, body: &Value) -> bool {
    let code = body.get("code").and_then(Value::as_u64).unwrap_or(0);
    matches!(code, 3022 | 4010 | 3012 | 3013 | 1002 | 1003) || (400..500).contains(&status) && status != 408 && status != 429
}

impl Uploader {
    pub async fn upload(&self, r: &Report) -> Result<Report, Fault> {
        let Report::Rec { talk_id, mime, duration_ms, .. } = r else { return Err(Fault::Permanent("not a recording".into())) };
        let local = local_of(&self.root, r).ok_or_else(|| Fault::Permanent("path".into()))?;
        let space = space_of(r).ok_or_else(|| Fault::Permanent("space".into()))?;
        let len = std::fs::metadata(&local).map_err(|e| Fault::Permanent(format!("local copy: {e}")))?.len();
        let name = local.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut turn = 0usize;
        loop {
            let token = room_token(&self.local, &self.account, &self.node, space).await.map_err(Fault::Again);
            let mut last = String::new();
            if let Ok(token) = &token {
                for b in &self.bases {
                    match self.once(b, token, space, &name, len, mime, &local).await {
                        Ok(id) => return Ok(Report::Rec { talk_id: talk_id.clone(), path: format!("files/{id}"), size: len, mime: mime.clone(), duration_ms: *duration_ms }),
                        Err(Fault::Permanent(why)) => return Err(Fault::Permanent(why)),
                        Err(Fault::Again(why)) => last = why,
                    }
                }
            } else if let Err(Fault::Again(why)) = token {
                last = why;
            }
            let wait = self.ladder.get(turn.min(self.ladder.len().saturating_sub(1))).copied().unwrap_or(1_000).max(100);
            tracing::warn!(kind = "diag", spec = "SV-IMPL-OPS-REC-UNIT", talk_id = %talk_id, wait_ms = wait, "rec upload not done — every file base failed this round: {last}");
            tokio::time::sleep(Duration::from_millis(wait)).await;
            turn += 1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn once(&self, b: &Hub, token: &str, space: &str, name: &str, len: u64, mime: &str, local: &Path) -> Result<String, Fault> {
        let req = json!({ "space_id": space, "name": name, "size": len, "mime": mime });
        let (st, body) = crate::request_json(b, "POST", "/files", token, Some(&req)).await.ok_or_else(|| Fault::Again("create: no answer".into()))?;
        if st != 201 {
            return Err(if permanent(st, &body) { Fault::Permanent(format!("create {st} {body}")) } else { Fault::Again(format!("create {st}")) });
        }
        let id = body.get("id").and_then(Value::as_str).ok_or_else(|| Fault::Again("create: no id".into()))?.to_string();
        let url = body.get("upload").and_then(|u| u.get("url")).and_then(Value::as_str).unwrap_or("").to_string();
        let st = if let Some(rel) = url.strip_prefix("files/") {
            put_file(b, &format!("/files/{rel}"), token, local, len, mime).await
        } else {
            let t = presigned_target(&url).ok_or_else(|| Fault::Permanent(format!("upload url {url}")))?;
            put_file(&t.0, &t.1, "", local, len, mime).await
        }
        .ok_or_else(|| Fault::Again("put: no answer".into()))?;
        if !(200..300).contains(&st) {
            return Err(Fault::Again(format!("put {st}")));
        }
        let (st, body) = crate::request_json(b, "POST", &format!("/files/{id}/done"), token, None).await.ok_or_else(|| Fault::Again("done: no answer".into()))?;
        if st != 200 {
            return Err(if permanent(st, &body) { Fault::Permanent(format!("done {st} {body}")) } else { Fault::Again(format!("done {st}")) });
        }
        Ok(id)
    }
}

pub fn presigned_target(url: &str) -> Option<(Hub, String)> {
    let secure = url.starts_with("https://");
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let (hp, pq) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match hp.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().ok()?),
        None => (hp.to_string(), if secure { 443 } else { 80 }),
    };
    let tls = if secure { Some(system_tls()?) } else { None };
    Some((Hub { host, port, path: String::new(), tls }, pq.to_string()))
}

pub async fn put_file(hub: &Hub, path: &str, token: &str, file: &Path, len: u64, mime: &str) -> Option<u16> {
    tokio::time::timeout(PUT_TIMEOUT, put_once(hub, path, token, file, len, mime)).await.ok().flatten()
}

async fn put_once(hub: &Hub, path: &str, token: &str, file: &Path, len: u64, mime: &str) -> Option<u16> {
    let tcp = tokio::net::TcpStream::connect((hub.host.as_str(), hub.port)).await.ok()?;
    let auth = if token.is_empty() { String::new() } else { format!("Authorization: Bearer {token}\r\n") };
    let host = if hub.port == 80 || hub.port == 443 { hub.host.clone() } else { format!("{}:{}", hub.host, hub.port) };
    let head = format!("PUT {}{path} HTTP/1.1\r\nHost: {host}\r\n{auth}Content-Type: {mime}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n", hub.path);
    let mut f = tokio::fs::File::open(file).await.ok()?;
    let mut buf = Vec::new();
    match &hub.tls {
        None => {
            let mut s = tcp;
            send_body(&mut s, head.as_bytes(), &mut f).await?;
            s.read_to_end(&mut buf).await.ok()?;
        }
        Some(cfg) => {
            let name = tokio_rustls::rustls::pki_types::ServerName::try_from(hub.host.clone()).ok()?;
            let mut s = tokio_rustls::TlsConnector::from(cfg.clone()).connect(name, tcp).await.ok()?;
            send_body(&mut s, head.as_bytes(), &mut f).await?;
            let _ = s.read_to_end(&mut buf).await;
        }
    }
    let at = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
    std::str::from_utf8(&buf[..at]).ok()?.split_whitespace().nth(1)?.parse().ok()
}

async fn send_body<S: tokio::io::AsyncWrite + Unpin>(s: &mut S, head: &[u8], f: &mut tokio::fs::File) -> Option<()> {
    s.write_all(head).await.ok()?;
    let mut chunk = vec![0u8; CHUNK];
    loop {
        let n = f.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        s.write_all(&chunk[..n]).await.ok()?;
    }
    s.flush().await.ok()
}
