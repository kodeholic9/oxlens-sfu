// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:CHAT.http.FILE_CREATE · 연:CHAT.http.FILE_PUT · 연:CHAT.http.FILE_POSTER · 연:CHAT.http.FILE_DONE · 연:CHAT.http.FILE_GET · 연:CHAT.http.FILE_THUMBNAIL · 연:CHAT.http.FILE_PREVIEW · 연:RULE-CHAT-FILE-SWITCH · 연:RULE-CHAT-FILE-UPLOAD · 연:RULE-CHAT-FILE-DOWNLOAD · 연:RULE-CHAT-FILE-THUMB · 연:RULE-CHAT-FILE-LIFE · 정:IMPL-CHAT-FILE-STORE · 정:IMPL-CHAT-FILE-DRIVER · 정:IMPL-CHAT-FILE-GUARD · 정:IMPL-CHAT-FILE-SWEEP · 연:RULE-TRN-CORS · model: claude-opus-5-5
//! 1층 동작 — 파일 접속점 일곱을 실제 라우터로 부른다: 꺼짐 3022 · 상한 4010 · 만들기 · 바이트(길이 · 덮어쓰기) · 포스터 · 끝(멱등 · 크기 · 썸네일) · 내려받기(올린 사람 · 묶인 메시지가 보이는 멤버 · Range · 머리) · 스트리밍 · 동시 흐름 기다림 · 몸 상한 · 그림 풀기는 런타임 밖 · 정리(바이트 못 지우면 행이 남음 · 둘이 같이 돌아도 한 번) · s3 서명 주소.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::system::{ApiKey, FileDriver, FileSection, Visibility};
use futures_util::StreamExt;
use oxhubd::bus::{Bus, BusCfg};
use oxhubd::chat::file::Files;
use oxhubd::chat::file::plane::{CHUNK, Knobs, Plane};
use oxhubd::chat::store::{Store, Sweep};
use oxhubd::chat::{Chat, Limits};
use oxhubd::ops::Hub;
use oxhubd::ops::supervisor::{SupCfg, Supervisor};
use oxhubd::ses::Ctx;
use oxhubd::ses::token::Accounts;
use oxsig::msg::TokenReq;
use oxsig::Op;
use serde_json::{Value, json};
use tower::ServiceExt;

fn accounts() -> Accounts {
    Accounts { keys: vec![ApiKey { key: "k".into(), secret: "s".into(), name: None, participant_types: vec![0, 1], hidden_allowed: true, ops_allowed: false, hook_allowed: false, subscribe: None, facts: None }], jwt_secret: None }
}

fn token_as(user: &str, pt: u8) -> String {
    accounts()
        .issue(&TokenReq { api_key: "k".into(), api_secret: "s".into(), user_id: user.into(), participant_type: Some(pt), hidden: Some(pt == 1), metadata: None, permission: None }, 60, 2048)
        .expect("token")
        .token
}

fn token(user: &str) -> String {
    token_as(user, 0)
}

struct Rig {
    hub: Arc<Hub>,
    chat: Arc<Chat>,
    dir: std::path::PathBuf,
}

fn tmp(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("oxfile-l1-{tag}-{}-{}", std::process::id(), common::now_ms()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("tmp");
    d
}

fn section(base: &std::path::Path, max_bytes: Option<u64>) -> FileSection {
    FileSection { driver: FileDriver::Local, base: base.display().to_string(), endpoint: None, region: None, max_bytes, max_uploads: None, max_downloads: None, listen: None, rec_keep_days: None }
}

async fn rig(tag: &str, files: Option<(Option<u64>, Option<usize>)>) -> Rig {
    let ns = format!("fl{}{}", tag.len(), common::now_ms() % 1_000_000);
    let (b, _rx) = Bus::open("n1", "n1-e", 30_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: ns.clone() }).await.expect("bus");
    b.declare_self().await.expect("self");
    let policy = common::policy::Policy::parse("").expect("policy");
    let ses = Ctx::new(policy.clone(), accounts(), b.clone(), 1 << 20);
    let chat = Arc::new(Chat::new(Store::open("memory:", Visibility::Shared).expect("store"), Limits::default()));
    let _ = ses.chat.set(chat.clone());
    let dir = tmp(tag);
    if let Some((mb, ms)) = files {
        let k = Knobs { downloads: ms.unwrap_or(64), ..Default::default() };
        let plane = Plane::start(k).expect("plane");
        let _ = ses.plane.set(plane.clone());
        std::fs::create_dir(dir.join("files")).expect("base");
        let f = Files::open(&section(&dir.join("files"), mb), chat.store.clone(), plane).expect("files");
        f.watch_once().await;
        let _ = ses.files.set(Arc::new(f));
    }
    let (fatal, _) = tokio::sync::mpsc::unbounded_channel();
    let cfg = SupCfg { node: b.node.clone(), hub_inst: b.inst.clone(), build_label: None, backoff_ms: vec![100], intensity_max: 5, intensity_window: Duration::from_secs(60), hello_timeout: Duration::from_secs(1), extra_args: Vec::new(), sfu_args: Vec::new(), launch: Vec::new() };
    let sup = Supervisor::new(&[], cfg, fatal);
    let sender = common::log::Sender::start(common::log::SenderConfig { node: b.node.clone(), proc_name: "oxhubd", epoch: None, sink: common::log::Sink::Stdout, log_dir: None, line_max: 2_047, queue_max: 64, spool_max: 0, level: common::policy::LoggingLevel::Warn });
    let (shutdown, _) = tokio::sync::mpsc::unbounded_channel();
    let hook = Arc::new(oxhubd::hook::Hook::new(&b.inst, Vec::new(), 100));
    let hub = Arc::new(Hub { node: b.node.clone(), inst: b.inst.clone(), build: "l1".into(), base_path: String::new(), policy, ses, bus: b.clone(), sup, sender, namespace: ns, shutdown, log_files: None, data_root: Some(dir.join("data")), bot_account: None, hook });
    chat.store.create_space("S", None).expect("space");
    for u in ["a", "b"] {
        chat.store.join("S", u, None, Some(1)).expect("join");
    }
    Rig { hub, chat, dir }
}

struct Got {
    st: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

impl Got {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
    fn code(&self) -> u64 {
        self.json().get("code").and_then(Value::as_u64).unwrap_or(0)
    }
    fn header(&self, k: &str) -> String {
        self.headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
    }
}

fn request(method: Method, path: &str, auth: Option<&str>, body: Vec<u8>, extra: &[(&str, String)]) -> Request<Body> {
    let mut b = Request::builder().method(method).uri(path);
    if let Some(t) = auth {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    for (k, v) in extra {
        b = b.header(*k, v.as_str());
    }
    b.body(Body::from(body)).expect("request")
}

async fn send(h: &Arc<Hub>, req: Request<Body>) -> Got {
    let r = oxhubd::ops::http::router(h.clone()).oneshot(req).await.expect("answer");
    let st = r.status();
    let headers = r.headers().clone();
    let body = axum::body::to_bytes(r.into_body(), 1 << 28).await.expect("body").to_vec();
    Got { st, headers, body }
}

async fn create(h: &Arc<Hub>, user: &str, size: usize, mime: &str) -> Got {
    send(h, request(Method::POST, "/files", Some(&token(user)), json!({ "space_id": "S", "name": "a.png", "size": size, "mime": mime }).to_string().into_bytes(), &[("content-type", "application/json".into())])).await
}

async fn put(h: &Arc<Hub>, user: &str, id: &str, bytes: Vec<u8>, len: Option<usize>) -> Got {
    let mut extra = Vec::new();
    if let Some(n) = len {
        extra.push(("content-length", n.to_string()));
    }
    send(h, request(Method::PUT, &format!("/files/{id}"), Some(&token(user)), bytes, &extra)).await
}

async fn done(h: &Arc<Hub>, user: &str, id: &str) -> Got {
    send(h, request(Method::POST, &format!("/files/{id}/done"), Some(&token(user)), Vec::new(), &[])).await
}

async fn get(h: &Arc<Hub>, user: &str, path: &str, range: Option<&str>) -> Got {
    let extra: Vec<(&str, String)> = range.map(|r| vec![("range", r.to_string())]).unwrap_or_default();
    send(h, request(Method::GET, path, Some(&token(user)), Vec::new(), &extra)).await
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 251) as u8, (y % 241) as u8, 7])));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).expect("png");
    out.into_inner()
}

fn crc32(b: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &x in b {
        c ^= u32::from(x);
        for _ in 0..8 {
            c = if c & 1 == 1 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn png_head_only(w: u32, h: u32) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = b"IHDR".to_vec();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    v.extend_from_slice(&13u32.to_be_bytes());
    v.extend_from_slice(&ihdr);
    v.extend_from_slice(&crc32(&ihdr).to_be_bytes());
    v.extend_from_slice(&2u32.to_be_bytes());
    v.extend_from_slice(b"IDAT\x78\x9c");
    v.extend_from_slice(&crc32(b"IDAT\x78\x9c").to_be_bytes());
    v.extend_from_slice(&[0, 0, 0, 0]);
    v.extend_from_slice(b"IEND");
    v.extend_from_slice(&crc32(b"IEND").to_be_bytes());
    v
}

async fn uploaded(h: &Arc<Hub>, user: &str, bytes: Vec<u8>, mime: &str) -> (String, Value) {
    let c = create(h, user, bytes.len(), mime).await;
    assert_eq!(c.st, StatusCode::CREATED, "create {:?}", c.json());
    let id = c.json()["id"].as_str().expect("id").to_string();
    let n = bytes.len();
    assert_eq!(put(h, user, &id, bytes, Some(n)).await.st, StatusCode::NO_CONTENT);
    let d = done(h, user, &id).await;
    assert_eq!(d.st, StatusCode::OK, "done {:?}", d.json());
    (id, d.json())
}

async fn bind(r: &Rig, user: &str, id: &str, msg: &str) {
    let body = json!({ "space_id": "S", "msg_id": msg, "kind": "file", "content": "pic", "file": { "id": id, "name": "a.png", "size": 1, "mime": "image/png" } });
    let a = r.chat.handle(user, "sid", Op::Message, body, 256).await;
    assert!(a.is_ok(), "attachment message {:?}", a.err());
}

fn msg_id(i: u64) -> String {
    format!("{i:036x}")
}

#[tokio::test]
async fn without_a_file_table_every_file_path_is_3022() {
    let r = rig("off", None).await;
    let id = "0".repeat(32);
    let calls = [
        (Method::POST, "/files".to_string()),
        (Method::PUT, format!("/files/{id}")),
        (Method::PUT, format!("/files/{id}/poster")),
        (Method::POST, format!("/files/{id}/done")),
        (Method::GET, format!("/files/{id}")),
        (Method::GET, format!("/files/{id}/thumbnail")),
        (Method::GET, format!("/files/{id}/preview")),
    ];
    let body = json!({ "space_id": "S", "name": "a.png", "size": 2, "mime": "image/png" }).to_string().into_bytes();
    for (m, p) in calls {
        let g = send(&r.hub, request(m.clone(), &p, Some(&token("a")), body.clone(), &[("content-length", body.len().to_string()), ("content-type", "application/json".into())])).await;
        assert_eq!((g.st, g.code(), g.json()["permanent"].as_bool()), (StatusCode::FORBIDDEN, 3022, Some(true)), "CP-CODE-FILE-DISABLED①② — {m} {p}: the path is there, the feature is not");
    }
    let all = Sweep { now: common::now_ms() + 10 * 86_400_000, unbound_ms: 0, rec_keep_ms: 0 };
    assert_eq!(r.chat.store.file_mark(all), Ok(0), "CP-CODE-FILE-DISABLED③ — no metadata row");
    assert_eq!(std::fs::read_dir(&r.dir).expect("dir").count(), 0, "CP-CODE-FILE-DISABLED③ — nothing on disk");
    let on = rig("on", Some((None, None))).await;
    assert_eq!(create(&on.hub, "a", 2, "image/png").await.st, StatusCode::CREATED);
    assert_eq!(on.chat.store.file_mark(all), Ok(1), "the same count sees a row when the feature is on");
}

#[tokio::test]
async fn a_file_over_the_limit_is_4010_with_the_limit() {
    let r = rig("big", Some((Some(10), None))).await;
    let g = create(&r.hub, "a", 11, "text/plain").await;
    assert_eq!((g.st, g.code(), g.json()["permanent"].as_bool(), g.json()["details"]["limit"].as_u64()), (StatusCode::PAYLOAD_TOO_LARGE, 4010, Some(false), Some(10)), "CP-CODE-FILE-TOO-LARGE① SV-CODE-3022-4010 연:RULE-CHAT-FILE-UPLOAD — details.limit is the deployment limit");
    assert!(r.chat.store.file_gone(10).expect("gone").is_empty(), "CP-CODE-FILE-TOO-LARGE② no row made");
    assert_eq!(create(&r.hub, "a", 10, "text/plain").await.st, StatusCode::CREATED, "at the limit is fine");
    let bad = send(&r.hub, request(Method::POST, "/files", Some(&token("a")), json!({ "space_id": "S", "name": "", "size": 1, "mime": "x" }).to_string().into_bytes(), &[])).await;
    assert_eq!((bad.st, bad.code()), (StatusCode::BAD_REQUEST, 1002), "an empty name is 1002");
    let long = send(&r.hub, request(Method::POST, "/files", Some(&token("a")), json!({ "space_id": "S", "name": "n".repeat(256), "size": 1, "mime": "x" }).to_string().into_bytes(), &[])).await;
    assert_eq!(long.code(), 1002, "a 256-byte name is 1002");
    let miss = send(&r.hub, request(Method::POST, "/files", Some(&token("a")), json!({ "space_id": "S", "name": "n", "size": 1 }).to_string().into_bytes(), &[])).await;
    assert_eq!(miss.code(), 1003, "no mime is 1003");
    let nospace = send(&r.hub, request(Method::POST, "/files", Some(&token("a")), json!({ "space_id": "NOPE", "name": "n", "size": 1, "mime": "x" }).to_string().into_bytes(), &[])).await;
    assert_eq!((nospace.st, nospace.code()), (StatusCode::NOT_FOUND, 3012), "no space is 3012");
    let stranger = send(&r.hub, request(Method::POST, "/files", Some(&token("zed")), json!({ "space_id": "S", "name": "n", "size": 1, "mime": "x" }).to_string().into_bytes(), &[])).await;
    assert_eq!((stranger.st, stranger.code()), (StatusCode::FORBIDDEN, 3013), "a non-member is 3013");
    let rec = send(&r.hub, request(Method::POST, "/files", Some(&token_as("rec-n1-S", 1)), json!({ "space_id": "S", "name": "t.ogg", "size": 1, "mime": "audio/ogg" }).to_string().into_bytes(), &[])).await;
    assert_eq!(rec.st, StatusCode::CREATED, "연:RULE-CHAT-FILE-UPLOAD — a recording participant is not checked for membership");
    let none = send(&r.hub, request(Method::POST, "/files", None, b"{}".to_vec(), &[])).await;
    assert_eq!(none.st, StatusCode::UNAUTHORIZED, "Bearer only");
}

#[tokio::test]
async fn upload_three_steps_and_download_with_range_and_headers() {
    let r = rig("flow", Some((None, None))).await;
    let bytes = png(200, 100);
    let c = create(&r.hub, "a", bytes.len(), "image/png").await;
    assert_eq!(c.st, StatusCode::CREATED);
    let j = c.json();
    let id = j["id"].as_str().expect("id").to_string();
    assert!(oxhubd::chat::store::file_id_form(&id), "연:RULE-CHAT-FILE-UPLOAD — the id is 32 lowercase hex");
    assert_eq!(j["upload"]["url"].as_str(), Some(format!("files/{id}").as_str()), "local — the upload url is relative");
    assert!(j["expires_at"].as_u64().is_some_and(|e| e > common::now_ms() + 23 * 3_600_000), "expires in 24 h");
    let n = bytes.len();
    let none = send(&r.hub, request(Method::PUT, &format!("/files/{id}"), Some(&token("a")), Vec::new(), &[])).await;
    assert_eq!(none.code(), 1003, "연:RULE-CHAT-FILE-PUT — no Content-Length is 1003");
    assert_eq!(put(&r.hub, "a", &id, bytes[..n - 1].to_vec(), Some(n - 1)).await.code(), 1002, "a length other than size is 1002");
    assert_eq!(put(&r.hub, "b", &id, bytes.clone(), Some(n)).await.code(), 3019, "CP-CODE-FILE-NOT-FOUND④ someone else's id answers like no id");
    assert_eq!(done(&r.hub, "a", &id).await.code(), 1002, "done before the bytes is 1002");
    assert_eq!(put(&r.hub, "a", &id, bytes.clone(), Some(n)).await.st, StatusCode::NO_CONTENT);
    assert_eq!(put(&r.hub, "a", &id, bytes.clone(), Some(n)).await.code(), 1002, "연:RULE-CHAT-FILE-PUT — bytes are not overwritten");
    let d = done(&r.hub, "a", &id).await;
    assert_eq!((d.json()["w"].as_u64(), d.json()["h"].as_u64(), d.json()["thumb"].as_bool(), d.json()["size"].as_u64()), (Some(200), Some(100), Some(true), Some(n as u64)), "연:RULE-CHAT-FILE-DONE — size · picture head · thumbnails");
    assert_eq!(done(&r.hub, "a", &id).await.json(), d.json(), "done is idempotent");
    let g = get(&r.hub, "a", &format!("/files/{id}"), None).await;
    assert_eq!((g.st, g.body.len()), (StatusCode::OK, n), "the uploader gets an unbound file");
    assert_eq!(g.body, bytes);
    assert_eq!((g.header("content-type"), g.header("x-content-type-options"), g.header("content-disposition"), g.header("accept-ranges")), ("image/png".to_string(), "nosniff".to_string(), "attachment; filename*=UTF-8''a.png".to_string(), "bytes".to_string()), "연:RULE-CHAT-FILE-DOWNLOAD headers");
    let part = get(&r.hub, "a", &format!("/files/{id}"), Some("bytes=0-9")).await;
    assert_eq!((part.st, part.body.as_slice(), part.header("content-range")), (StatusCode::PARTIAL_CONTENT, &bytes[..10], format!("bytes 0-9/{n}")), "S-sym-IMPL-CHAT-FILE-GUARD-1② Range is 206 · the bytes of the range");
    assert_eq!(get(&r.hub, "b", &format!("/files/{id}"), None).await.code(), 3013, "an unbound file is not a member's");
    bind(&r, "a", &id, &msg_id(1)).await;
    assert_eq!(get(&r.hub, "b", &format!("/files/{id}"), None).await.st, StatusCode::OK, "a member who sees the attachment");
    let zed = get(&r.hub, "zed", &format!("/files/{id}"), None).await;
    assert_eq!((zed.st, zed.code()), (StatusCode::FORBIDDEN, 3013), "a non-member");
    let t = get(&r.hub, "b", &format!("/files/{id}/thumbnail"), None).await;
    let ti = image::load_from_memory(&t.body).expect("jpeg");
    assert_eq!((t.header("content-type"), ti.width(), ti.height()), ("image/jpeg".to_string(), 120, 60), "연:RULE-CHAT-FILE-THUMB — wider → width 120 · ratio kept · JPEG");
    let p = get(&r.hub, "b", &format!("/files/{id}/preview"), None).await;
    let pi = image::load_from_memory(&p.body).expect("jpeg");
    assert_eq!((pi.width(), pi.height()), (200, 100), "연:RULE-CHAT-FILE-PREVIEW — narrower than 1920 stays");
    let missing = get(&r.hub, "a", &format!("/files/{}", "f".repeat(32)), None).await;
    assert_eq!((missing.st, missing.code(), missing.json()["permanent"].as_bool()), (StatusCode::NOT_FOUND, 3019, Some(true)), "CP-CODE-FILE-NOT-FOUND① no such id");
    let opt = send(&r.hub, request(Method::OPTIONS, &format!("/files/{id}"), None, Vec::new(), &[("origin", "https://app.example".into())])).await;
    assert!(opt.header("access-control-allow-methods").contains("PUT"), "연:RULE-TRN-CORS — PUT is allowed");
}

#[tokio::test]
async fn wide_images_preview_at_1920_and_huge_heads_are_not_decoded() {
    let r = rig("wide", Some((None, None))).await;
    let (id, info) = uploaded(&r.hub, "a", png(2400, 100), "image/png").await;
    assert_eq!(info["thumb"].as_bool(), Some(true));
    let p = get(&r.hub, "a", &format!("/files/{id}/preview"), None).await;
    let pi = image::load_from_memory(&p.body).expect("jpeg");
    assert_eq!(pi.width(), 1920, "연:RULE-CHAT-FILE-PREVIEW — wider than 1920 shrinks to 1920");
    let tall = image::load_from_memory(&get(&r.hub, "a", &format!("/files/{}/thumbnail", uploaded(&r.hub, "a", png(50, 300), "image/png").await.0), None).await.body).expect("jpeg");
    assert_eq!(tall.height(), 100, "taller → height 100");
    let (hid, hinfo) = uploaded(&r.hub, "a", png_head_only(10_000, 10_000), "image/png").await;
    assert_eq!((hinfo["thumb"].as_bool(), hinfo["w"].as_u64(), hinfo["h"].as_u64()), (Some(false), Some(10_000), Some(10_000)), "S-sym-IMPL-CHAT-FILE-GUARD-2② 연:RULE-CHAT-FILE-THUMB — over 8K the head is read, nothing decoded, thumb false, the file kept");
    assert_eq!(get(&r.hub, "a", &format!("/files/{hid}/thumbnail"), None).await.code(), 3019, "no thumbnail is 3019");
    assert_eq!(get(&r.hub, "a", &format!("/files/{hid}"), None).await.st, StatusCode::OK, "the original is still there");
}

#[tokio::test]
async fn a_poster_is_the_thumbnail_source() {
    let r = rig("poster", Some((None, None))).await;
    let video = vec![0u8; 5_000];
    let c = create(&r.hub, "a", video.len(), "video/mp4").await;
    let id = c.json()["id"].as_str().expect("id").to_string();
    assert_eq!(put(&r.hub, "a", &id, video.clone(), Some(video.len())).await.st, StatusCode::NO_CONTENT);
    let not_pic = send(&r.hub, request(Method::PUT, &format!("/files/{id}/poster"), Some(&token("a")), b"not a picture".to_vec(), &[])).await;
    assert_eq!(not_pic.code(), 1002, "연:RULE-CHAT-FILE-POSTER — a poster is a picture");
    let over = send(&r.hub, request(Method::PUT, &format!("/files/{id}/poster"), Some(&token("a")), vec![0u8; 2 * 1024 * 1024 + 1], &[])).await;
    assert_eq!(over.code(), 1002, "over 2 MiB is 1002");
    let other = send(&r.hub, request(Method::PUT, &format!("/files/{id}/poster"), Some(&token("b")), png(10, 10), &[])).await;
    assert_eq!(other.code(), 3019, "someone else's id");
    assert_eq!(send(&r.hub, request(Method::PUT, &format!("/files/{id}/poster"), Some(&token("a")), png(300, 200), &[])).await.st, StatusCode::NO_CONTENT);
    let d = done(&r.hub, "a", &id).await;
    assert_eq!((d.json()["thumb"].as_bool(), d.json()["w"].as_u64()), (Some(true), None), "the poster makes the thumbnail · w/h are the original's only when it is a picture");
    let t = image::load_from_memory(&get(&r.hub, "a", &format!("/files/{id}/thumbnail"), None).await.body).expect("jpeg");
    assert_eq!((t.width(), t.height()), (120, 80));
    let late = send(&r.hub, request(Method::PUT, &format!("/files/{id}/poster"), Some(&token("a")), png(10, 10), &[])).await;
    assert_eq!(late.code(), 1002, "no poster after done");
}

#[tokio::test]
async fn downloads_stream_in_chunks_and_the_old_rec_path_too() {
    let r = rig("stream", Some((None, None))).await;
    let big: Vec<u8> = (0..900_000u32).map(|i| (i % 253) as u8).collect();
    let (id, _) = uploaded(&r.hub, "a", big.clone(), "application/octet-stream").await;
    let resp = oxhubd::ops::http::router(r.hub.clone()).oneshot(request(Method::GET, &format!("/files/{id}"), Some(&token("a")), Vec::new(), &[])).await.expect("answer");
    let mut frames = resp.into_body().into_data_stream();
    let (mut n, mut most, mut got) = (0, 0, Vec::new());
    while let Some(f) = frames.next().await {
        let f = f.expect("frame");
        n += 1;
        most = most.max(f.len());
        got.extend_from_slice(&f);
    }
    assert!(n > 1 && most <= CHUNK && got == big, "S-sym-IMPL-CHAT-FILE-GUARD-1① — read and sent piece by piece, not one whole read ({n} frames · largest {most})");
    let talk = common::talk::talk_id(5_000);
    r.chat.store.talk(&common::talk::Report::Start { talk_id: talk.clone(), room_id: "S".into(), user_id: "a".into(), start: 1, deadline: 9, sfu_id: "s".into() }, Some(2_000)).expect("talk");
    let name = format!("S-{talk}-a.ogg");
    let recdir = r.dir.join("data").join("rec").join("S");
    std::fs::create_dir_all(&recdir).expect("rec dir");
    std::fs::write(recdir.join(&name), &big).expect("rec file");
    let old = oxhubd::ops::http::router(r.hub.clone()).oneshot(request(Method::GET, &format!("/rec/S/{name}"), Some(&token("b")), Vec::new(), &[])).await.expect("answer");
    assert_eq!(old.headers().get("x-content-type-options").and_then(|v| v.to_str().ok()), Some("nosniff"), "the old rec path gets the same headers");
    let mut frames = old.into_body().into_data_stream();
    let mut m = 0;
    while let Some(f) = frames.next().await {
        f.expect("frame");
        m += 1;
    }
    assert!(m > 1, "S-sym-IMPL-CHAT-FILE-GUARD-1① 정:IMPL-CHAT-TALK 3 — the old rec path streams too ({m} frames)");
    let missing = get(&r.hub, "b", &format!("/rec/S/S-{}-a.ogg", common::talk::talk_id(6_000)), None).await;
    assert_eq!((missing.st, missing.code()), (StatusCode::NOT_FOUND, 3019), "CP-CODE-FILE-NOT-FOUND① the old path's missing talk is 3019 FILE_NOT_FOUND");
    assert_eq!(missing.json()["name"].as_str(), Some("FILE_NOT_FOUND"), "the 3019 name on the wire");
}

#[tokio::test]
async fn a_full_stream_count_waits_instead_of_refusing() {
    let r = rig("wait", Some((None, Some(1)))).await;
    let (id, _) = uploaded(&r.hub, "a", vec![1u8; 200_000], "application/octet-stream").await;
    let first = oxhubd::ops::http::router(r.hub.clone()).oneshot(request(Method::GET, &format!("/files/{id}"), Some(&token("a")), Vec::new(), &[])).await.expect("answer");
    assert_eq!(first.status(), StatusCode::OK);
    let h = r.hub.clone();
    let path = format!("/files/{id}");
    let second = tokio::spawn(async move { oxhubd::ops::http::router(h).oneshot(request(Method::GET, &path, Some(&token("a")), Vec::new(), &[])).await.expect("answer").status() });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!second.is_finished(), "정:IMPL-CHAT-FILE-GUARD — the second waits while the only stream is taken");
    drop(first);
    let st = tokio::time::timeout(Duration::from_secs(5), second).await.expect("in time").expect("join");
    assert_eq!(st, StatusCode::OK, "연:RULE-CHAT-FILE-UPLOAD — not refused · goes once the stream is free");
}

#[tokio::test]
async fn only_the_byte_path_takes_a_large_body() {
    let r = rig("body", Some((None, None))).await;
    let big = vec![b' '; 3 * 1024 * 1024];
    let g = send(&r.hub, request(Method::POST, "/files", Some(&token("a")), big, &[])).await;
    assert_eq!(g.st, StatusCode::PAYLOAD_TOO_LARGE, "S-sym-IMPL-CHAT-FILE-GUARD-3① — a non-byte file path stops at 2 MiB");
    let (_, info) = uploaded(&r.hub, "a", vec![7u8; 3 * 1024 * 1024], "application/octet-stream").await;
    assert_eq!(info["size"].as_u64(), Some(3 * 1024 * 1024), "S-sym-IMPL-CHAT-FILE-GUARD-3② PUT /files/{{id}} takes up to max_bytes");
}

#[tokio::test(flavor = "current_thread")]
async fn decoding_runs_off_the_runtime() {
    let r = rig("decode", Some((None, None))).await;
    let pic = png(2_500, 2_500);
    let c = create(&r.hub, "a", pic.len(), "image/png").await;
    let id = c.json()["id"].as_str().expect("id").to_string();
    let n = pic.len();
    assert_eq!(put(&r.hub, "a", &id, pic, Some(n)).await.st, StatusCode::NO_CONTENT);
    let gap = Arc::new(std::sync::Mutex::new(Duration::ZERO));
    let g2 = gap.clone();
    let tick = tokio::spawn(async move {
        let mut last = Instant::now();
        loop {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let now = Instant::now();
            let mut m = g2.lock().expect("gap");
            *m = (*m).max(now - last);
            last = now;
        }
    });
    let began = Instant::now();
    let d = done(&r.hub, "a", &id).await;
    let took = began.elapsed();
    tick.abort();
    let worst = *gap.lock().expect("gap");
    assert_eq!(d.json()["thumb"].as_bool(), Some(true));
    assert!(worst < Duration::from_millis(250) && took > worst * 2, "S-sym-IMPL-CHAT-FILE-GUARD-2① — the runtime keeps ticking while a picture is decoded (decode {took:?} · worst tick gap {worst:?})");
}

#[tokio::test]
async fn the_sweep_keeps_a_row_whose_bytes_did_not_go_and_two_sweepers_agree() {
    use std::os::unix::fs::PermissionsExt;
    let r = rig("sweep", Some((None, None))).await;
    let files = r.hub.ses.files.get().expect("files").clone();
    let c = create(&r.hub, "a", 3, "text/plain").await;
    let id = c.json()["id"].as_str().expect("id").to_string();
    assert_eq!(put(&r.hub, "a", &id, b"abc".to_vec(), Some(3)).await.st, StatusCode::NO_CONTENT);
    let local = files.local().expect("local");
    let parent = local.dir(&id).parent().expect("parent").to_path_buf();
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o500)).expect("lock");
    let far = common::now_ms() + 2 * 86_400_000;
    let (marked, removed) = files.sweep_once(far).await.expect("sweep");
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o755)).expect("unlock");
    assert_eq!((marked, removed), (1, 0), "S-sym-IMPL-CHAT-FILE-SWEEP-1① — bytes that did not go keep their row");
    assert_eq!(r.chat.store.file_gone(10).expect("gone"), vec![id.clone()], "S-sym-IMPL-CHAT-FILE-SWEEP-1② the row waits for the next sweep");
    assert!(local.dir(&id).exists(), "the bytes are still there");
    let (_, removed) = files.sweep_once(far).await.expect("sweep");
    assert_eq!(removed, 1, "the next sweep removes them");
    assert!(!local.dir(&id).exists() && r.chat.store.file_row(&id).expect("row").is_none(), "bytes then row");
    let mut ids = Vec::new();
    for _ in 0..6 {
        let c = create(&r.hub, "a", 1, "text/plain").await;
        let id = c.json()["id"].as_str().expect("id").to_string();
        assert_eq!(put(&r.hub, "a", &id, b"z".to_vec(), Some(1)).await.st, StatusCode::NO_CONTENT);
        ids.push(id);
    }
    let twin = Arc::new(Files::open(&section(&r.dir.join("files"), None), r.chat.store.clone(), files.plane.clone()).expect("twin"));
    twin.watch_once().await;
    let (a, b) = tokio::join!(files.sweep_once(far), twin.sweep_once(far));
    let (a, b) = (a.expect("a"), b.expect("b"));
    assert_eq!((a.0 + b.0, a.1 + b.1), (6, 6), "S-sym-IMPL-CHAT-FILE-SWEEP-2② — two sweepers: each row marked once and removed once");
    assert!(ids.iter().all(|i| !local.dir(i).exists()));
}

#[test]
fn s3_signed_urls() {
    let disk = oxhubd::chat::file::disk::Engine::start("l1-disk", 1, 8, Duration::from_secs(5), 0).expect("disk");
    use oxhubd::chat::file::sigv4::{Creds, Presign, presign};
    let c = Creds { access_key: "AKIAIOSFODNN7EXAMPLE".into(), secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(), token: None };
    let url = presign(&c, &Presign { method: "GET", scheme: "https", host: "examplebucket.s3.amazonaws.com", path: "/test.txt", region: "us-east-1", amz_date: "20130524T000000Z", expires: 86_400, extra: &[], headers: &[] });
    assert!(url.ends_with("X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"), "정:IMPL-CHAT-FILE-DRIVER — AWS SigV4 query example vector: {url}");
    let s3 = oxhubd::chat::file::s3::S3::open(&FileSection { driver: FileDriver::S3, base: "bkt/pre".into(), endpoint: Some("http://127.0.0.1:9000".into()), region: Some("ap-northeast-2".into()), max_bytes: None, max_uploads: None, max_downloads: None, listen: None, rec_keep_days: None }, disk.clone()).expect("s3");
    let id = "a".repeat(32);
    let u = s3.url_with(&c, "PUT", &s3.key(&id, oxhubd::chat::file::Variant::Original), 600, 1_700_000_000_000, Default::default());
    assert!(u.starts_with(&format!("http://127.0.0.1:9000/bkt/pre/{id}/original?")) && u.contains("X-Amz-Expires=600") && u.contains("ap-northeast-2%2Fs3%2Faws4_request"), "path style under the endpoint: {u}");
    let aws = oxhubd::chat::file::s3::S3::open(&FileSection { driver: FileDriver::S3, base: "bkt".into(), endpoint: None, region: None, max_bytes: None, max_uploads: None, max_downloads: None, listen: None, rec_keep_days: None }, disk.clone()).expect("s3");
    let g = aws.url_with(&c, "GET", &aws.key(&id, oxhubd::chat::file::Variant::Thumbnail), 300, 1_700_000_000_000, oxhubd::chat::file::s3::With { query: &[("response-content-disposition", "attachment".into())], headers: &[] });
    assert!(g.starts_with(&format!("https://bkt.s3.us-east-1.amazonaws.com/{id}/thumbnail.jpg?")) && g.contains("response-content-disposition=attachment"), "virtual host · response header override: {g}");
}
