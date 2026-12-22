// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-REC-UNIT · 정:IMPL-CFG-SYSTEM-FILE · 연:RULE-CHAT-FILE-UPLOAD · 연:RULE-CHAT-FILE-PUT · 연:RULE-CHAT-FILE-DONE · 연:RULE-SES-BACKOFF-LADDER · model: claude-opus-5-5
//! 녹취 올리기 — 닫힌 발언 파일을 `--file-base` 의 파일 기능에 세 걸음(만들기 · 바이트 · 끝)으로 올리고 알림의 `path` 를 `files/{id}` 로 바꾼다 · 토큰은 그 방 신원(로컬 게이트웨이 `/auth/token` · 녹화 참가자) · 주소 하나가 안 닿거나 일시 실패면 다음 주소 · 모두 안 되면 줄 뒤로 가서 다시 붙기 사다리만큼 기다린다(뒤 녹취가 먼저 간다) · 바이트를 보낸 `id` 가 있으면 그 `id` 의 끝부터 다시 부른다 · 끝은 120초를 기다린다(서버는 90초 안에 답한다) · 영구 실패(파일 기능 꺼짐 · 상한 · 공간 없음 · 요청 틀림 — 우리 오류 몸의 `code` 로만 안다)는 경고 줄 · 로컬 사본을 남긴다 · 제 게이트웨이와 호스트가 같은 https 주소는 `--hub-ca` 로 본다 · 올리기 대기 표(`.rec-up/{node}/{발언 id}.json`)는 알림이 끝날 때 지운다 · 기동 때 그 표를 다시 줄에 넣는다(사본이 없으면 표만 지운다).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::talk::Report;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{Account, Hub, room_token};

pub const UP_DIR: &str = ".rec-up";
pub const PUT_TIMEOUT: Duration = Duration::from_secs(300);
pub const DONE_TIMEOUT: Duration = Duration::from_secs(120);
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
        let (secure, host, port, path) = split(b)?;
        let tls = match (secure, &local.tls) {
            (false, _) => None,
            (true, Some(own)) if host == local.host => Some(own.clone()),
            (true, _) => Some(system_tls()?),
        };
        v.push(Hub { host, port, path: path.trim_end_matches('/').to_string(), tls });
    }
    (!v.is_empty()).then_some(v)
}

fn split(url: &str) -> Option<(bool, String, u16, String)> {
    let secure = url.starts_with("https://");
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let (hp, pq) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match hp.rsplit_once(':') {
        Some((h, p)) if !p.contains(']') => (h, p.parse().ok()?),
        _ => (hp, if secure { 443 } else { 80 }),
    };
    Some((secure, host.trim_start_matches('[').trim_end_matches(']').to_string(), port, pq.to_string()))
}

pub fn presigned_target(url: &str) -> Option<(Hub, String)> {
    let (secure, host, port, pq) = split(url)?;
    let tls = if secure { Some(system_tls()?) } else { None };
    Some((Hub { host, port, path: String::new(), tls }, pq))
}

fn code_of(body: &Value) -> u64 {
    body.get("code").and_then(Value::as_u64).unwrap_or(0)
}

pub fn permanent(body: &Value) -> bool {
    matches!(code_of(body), 3022 | 4010 | 3012 | 3013 | 1002 | 1003)
}

#[derive(Debug, Clone)]
pub struct Job {
    pub report: Report,
    turn: usize,
    sent: Option<String>,
}

impl Job {
    pub fn new(report: Report) -> Job {
        Job { report, turn: 0, sent: None }
    }
}

struct Item<'a> {
    token: String,
    space: &'a str,
    name: String,
    len: u64,
    mime: &'a str,
    local: PathBuf,
}

enum End {
    Done,
    Anew(String),
    Again(String),
    Permanent(String),
}

impl Uploader {
    pub fn rest(&self, j: &mut Job) -> Duration {
        let w = self.ladder.get(j.turn.min(self.ladder.len().saturating_sub(1))).copied().unwrap_or(1_000).max(100);
        j.turn += 1;
        Duration::from_millis(w)
    }

    pub async fn round(&self, j: &mut Job) -> Result<Report, Fault> {
        let r = j.report.clone();
        let Report::Rec { talk_id, mime, duration_ms, .. } = &r else { return Err(Fault::Permanent("not a recording".into())) };
        let local = local_of(&self.root, &r).ok_or_else(|| Fault::Permanent("path".into()))?;
        let space = space_of(&r).ok_or_else(|| Fault::Permanent("space".into()))?;
        let len = std::fs::metadata(&local).map_err(|e| Fault::Permanent(format!("local copy: {e}")))?.len();
        let name = local.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let token = room_token(&self.local, &self.account, &self.node, space).await.map_err(Fault::Again)?;
        let it = Item { token, space, name, len, mime, local };
        let mut last = String::new();
        for b in &self.bases {
            match self.once(b, &it, &mut j.sent).await {
                Ok(id) => return Ok(Report::Rec { talk_id: talk_id.clone(), path: format!("files/{id}"), size: len, mime: mime.clone(), duration_ms: *duration_ms }),
                Err(Fault::Permanent(why)) => return Err(Fault::Permanent(why)),
                Err(Fault::Again(why)) => last = why,
            }
        }
        Err(Fault::Again(last))
    }

    async fn end(&self, b: &Hub, token: &str, id: &str) -> End {
        let Some((st, body)) = crate::request_within(DONE_TIMEOUT, b, "POST", &format!("/files/{id}/done"), token, None).await else { return End::Again("done: no answer".into()) };
        match (st, code_of(&body)) {
            (200, _) => End::Done,
            (_, 3019 | 1002) => End::Anew(format!("done {st} {body}")),
            _ if permanent(&body) => End::Permanent(format!("done {st} {body}")),
            _ => End::Again(format!("done {st}")),
        }
    }

    async fn once(&self, b: &Hub, it: &Item<'_>, sent: &mut Option<String>) -> Result<String, Fault> {
        if let Some(id) = sent.clone() {
            match self.end(b, &it.token, &id).await {
                End::Done => return Ok(id),
                End::Permanent(w) => return Err(Fault::Permanent(w)),
                End::Again(w) => return Err(Fault::Again(w)),
                End::Anew(_) => *sent = None,
            }
        }
        let req = json!({ "space_id": it.space, "name": it.name, "size": it.len, "mime": it.mime });
        let (st, body) = crate::request_json(b, "POST", "/files", &it.token, Some(&req)).await.ok_or_else(|| Fault::Again("create: no answer".into()))?;
        if st != 201 {
            return Err(if permanent(&body) { Fault::Permanent(format!("create {st} {body}")) } else { Fault::Again(format!("create {st}")) });
        }
        let id = body.get("id").and_then(Value::as_str).ok_or_else(|| Fault::Again("create: no id".into()))?.to_string();
        let up = body.get("upload");
        let url = up.and_then(|u| u.get("url")).and_then(Value::as_str).unwrap_or("").to_string();
        let mut heads = vec![("Content-Type".to_string(), it.mime.to_string())];
        if let Some(h) = up.and_then(|u| u.get("headers")).and_then(Value::as_object) {
            heads.extend(h.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))));
        }
        let answer = if let Some(rel) = url.strip_prefix("files/") {
            heads.push(("Authorization".into(), format!("Bearer {}", it.token)));
            put_file(b, &format!("/files/{rel}"), &heads, &it.local, it.len).await
        } else {
            let t = presigned_target(&url).ok_or_else(|| Fault::Permanent(format!("upload url {url}")))?;
            put_file(&t.0, &t.1, &heads, &it.local, it.len).await
        };
        *sent = Some(id.clone());
        let (st, body) = answer.ok_or_else(|| Fault::Again("put: no answer".into()))?;
        let there = (200..300).contains(&st) || st == 412 || code_of(&body) == 1002;
        if !there {
            *sent = None;
            return Err(if permanent(&body) { Fault::Permanent(format!("put {st} {body}")) } else { Fault::Again(format!("put {st}")) });
        }
        match self.end(b, &it.token, &id).await {
            End::Done => Ok(id),
            End::Permanent(w) => Err(Fault::Permanent(w)),
            End::Again(w) => Err(Fault::Again(w)),
            End::Anew(w) => {
                *sent = None;
                Err(Fault::Again(w))
            }
        }
    }
}

pub async fn put_file(hub: &Hub, path: &str, heads: &[(String, String)], file: &Path, len: u64) -> Option<(u16, Value)> {
    tokio::time::timeout(PUT_TIMEOUT, put_once(hub, path, heads, file, len)).await.ok().flatten()
}

async fn put_once(hub: &Hub, path: &str, heads: &[(String, String)], file: &Path, len: u64) -> Option<(u16, Value)> {
    let tcp = tokio::net::TcpStream::connect((hub.host.as_str(), hub.port)).await.ok()?;
    let name = crate::host_head(hub);
    let host = if hub.port == 80 || hub.port == 443 { name } else { format!("{name}:{}", hub.port) };
    let extra: String = heads.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
    let head = format!("PUT {}{path} HTTP/1.1\r\nHost: {host}\r\n{extra}Content-Length: {len}\r\nConnection: close\r\n\r\n", hub.path);
    let mut f = tokio::fs::File::open(file).await.ok()?;
    let mut buf = Vec::new();
    match &hub.tls {
        None => {
            let mut s = tcp;
            let _ = send_body(&mut s, head.as_bytes(), &mut f).await;
            let _ = s.read_to_end(&mut buf).await;
        }
        Some(cfg) => {
            let name = tokio_rustls::rustls::pki_types::ServerName::try_from(hub.host.clone()).ok()?;
            let mut s = tokio_rustls::TlsConnector::from(cfg.clone()).connect(name, tcp).await.ok()?;
            let _ = send_body(&mut s, head.as_bytes(), &mut f).await;
            let _ = s.read_to_end(&mut buf).await;
        }
    }
    let at = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
    let st = std::str::from_utf8(&buf[..at]).ok()?.split_whitespace().nth(1)?.parse().ok()?;
    Some((st, serde_json::from_slice(&buf[at + 4..]).unwrap_or(Value::Null)))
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
