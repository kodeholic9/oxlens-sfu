// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-DRIVER · 정:IMPL-CHAT-FILE-SWEEP · 연:RULE-CHAT-FILE-UPLOAD · 연:RULE-CHAT-FILE-DOWNLOAD · 연:RULE-CHAT-FILE-THUMB · 연:CHAT.http.FILE_CREATE · 연:CHAT.http.FILE_DONE · 연:CHAT.http.FILE_GET · 연:CHAT.http.FILE_THUMBNAIL · model: claude-opus-5-5
//! 1층 동작 — s3 드라이버를 서명을 따로 검증하는 가짜 S3(경로 꼴 `endpoint`)에 붙여 밟는다: 만들기의 서명 PUT 주소로 올리기 · 끝의 HEAD 크기 · 원본 GET · 썸네일 · 미리보기 PUT · 내려받기 307(서명 GET · `response-content-disposition`) · 바이트 경로 거절 · 정리의 DELETE · 고친 서명 403. 자격은 환경 변수라 같은 시험 바이너리를 자식 프로세스로 다시 부른다(`unsafe_code = forbid`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Method, Request, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use common::system::{ApiKey, FileDriver, FileSection, Visibility};
use futures_util::StreamExt;
use hmac::{Hmac, Mac};
use oxhubd::bus::{Bus, BusCfg};
use oxhubd::chat::file::Files;
use oxhubd::chat::file::s3::{Sink, request as s3_request};
use oxhubd::chat::store::Store;
use oxhubd::chat::{Chat, Limits};
use oxhubd::ops::Hub;
use oxhubd::ops::supervisor::{SupCfg, Supervisor};
use oxhubd::ses::Ctx;
use oxhubd::ses::token::Accounts;
use oxsig::msg::TokenReq;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

const CHILD: &str = "OXFILE_S3_CHILD";
const AK: &str = "AKIAFAKEFAKEFAKE";
const SK: &str = "fake/secret/key+for+l1";
const MARK: &str = "S3-FLOW";
const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

#[derive(Default)]
struct Fake {
    objects: HashMap<String, (Vec<u8>, String)>,
    hits: HashMap<String, usize>,
    refused: usize,
    stop: Option<&'static str>,
    whole: usize,
}

type Shared = Arc<Mutex<Fake>>;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn mac(key: &[u8], msg: &str) -> Vec<u8> {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("hmac");
    m.update(msg.as_bytes());
    m.finalize().into_bytes().to_vec()
}

fn decode(s: &str) -> String {
    percent_decode_str(s).decode_utf8_lossy().into_owned()
}

fn params(q: &str) -> Vec<(String, String)> {
    q.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').map_or((decode(p), String::new()), |(k, v)| (decode(k), decode(v)))).collect()
}

fn amz_ms(d: &str) -> Option<u64> {
    let t = chrono::NaiveDateTime::parse_from_str(d, "%Y%m%dT%H%M%SZ").ok()?;
    u64::try_from(t.and_utc().timestamp_millis()).ok()
}

fn verified(method: &str, uri: &Uri, headers: &HeaderMap) -> bool {
    let ps = params(uri.query().unwrap_or(""));
    let get = |k: &str| ps.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    let (Some(alg), Some(cred), Some(date), Some(exp), Some(signed), Some(sig)) = (get("X-Amz-Algorithm"), get("X-Amz-Credential"), get("X-Amz-Date"), get("X-Amz-Expires"), get("X-Amz-SignedHeaders"), get("X-Amz-Signature")) else {
        return false;
    };
    let Some((ak, scope)) = cred.split_once('/') else { return false };
    let parts: Vec<&str> = scope.split('/').collect();
    if alg != "AWS4-HMAC-SHA256" || ak != AK || !signed.split(';').any(|h| h == "host") || parts.len() != 4 || parts[2] != "s3" || parts[3] != "aws4_request" || !date.starts_with(parts[0]) {
        return false;
    }
    let (Some(at), Ok(secs)) = (amz_ms(&date), exp.parse::<u64>()) else { return false };
    if common::now_ms() > at + secs * 1_000 {
        return false;
    }
    let mut cq: Vec<(String, String)> = ps.iter().filter(|(k, _)| k != "X-Amz-Signature").map(|(k, v)| (utf8_percent_encode(k, UNRESERVED).to_string(), utf8_percent_encode(v, UNRESERVED).to_string())).collect();
    cq.sort();
    let cq = cq.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let mut lines = String::new();
    for h in signed.split(';') {
        let Some(v) = headers.get(h).and_then(|v| v.to_str().ok()) else { return false };
        lines.push_str(&format!("{h}:{v}\n"));
    }
    let creq = format!("{method}\n{}\n{cq}\n{lines}\n{signed}\nUNSIGNED-PAYLOAD", uri.path());
    let sts = format!("AWS4-HMAC-SHA256\n{date}\n{scope}\n{}", hex(&Sha256::digest(creq.as_bytes())));
    let mut k = mac(format!("AWS4{SK}").as_bytes(), parts[0]);
    for p in [parts[1], "s3", "aws4_request"] {
        k = mac(&k, p);
    }
    hex(&mac(&k, &sts)) == sig
}

async fn fake_s3(State(st): State<Shared>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let stop = st.lock().expect("fake").stop;
    if stop == Some("dead") {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let mut g = st.lock().expect("fake");
    if !verified(method.as_str(), &uri, &headers) {
        g.refused += 1;
        return StatusCode::FORBIDDEN.into_response();
    }
    if method == Method::GET && headers.get(header::RANGE).is_none() {
        g.whole += 1;
    }
    g.hits.entry(method.to_string()).and_modify(|n| *n += 1).or_insert(1);
    let key = uri.path().to_string();
    match method.as_str() {
        "PUT" => {
            if g.objects.contains_key(&key) && headers.get(header::IF_NONE_MATCH).is_some_and(|v| v == "*") {
                return StatusCode::PRECONDITION_FAILED.into_response();
            }
            let ct = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
            g.objects.insert(key, (body.to_vec(), ct));
            StatusCode::OK.into_response()
        }
        "HEAD" => match g.objects.get(&key) {
            Some((b, _)) => (StatusCode::OK, [(header::CONTENT_LENGTH, b.len().to_string())]).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        },
        "GET" => match g.objects.get(&key) {
            Some((b, _)) if stop == Some("half") && headers.get(header::RANGE).is_none() => {
                let half = Bytes::copy_from_slice(&b[..b.len() / 2]);
                let n = b.len();
                let body = futures_util::stream::once(async move { Ok::<_, std::io::Error>(half) }).chain(futures_util::stream::pending());
                (StatusCode::OK, [(header::CONTENT_LENGTH, n.to_string())], Body::from_stream(body)).into_response()
            }
            Some((b, _)) if headers.get(header::RANGE).is_some() => {
                let to: usize = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit('-').next()).and_then(|v| v.parse().ok()).unwrap_or(0);
                (StatusCode::PARTIAL_CONTENT, b[..b.len().min(to + 1)].to_vec()).into_response()
            }
            Some((b, ct)) => {
                let ps = params(uri.query().unwrap_or(""));
                let pick = |k: &str| ps.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
                let mut r = (StatusCode::OK, b.clone()).into_response();
                let ct = pick("response-content-type").unwrap_or_else(|| ct.clone());
                if let Ok(v) = ct.parse() {
                    r.headers_mut().insert(header::CONTENT_TYPE, v);
                }
                if let Some(Ok(v)) = pick("response-content-disposition").map(|d| d.parse()) {
                    r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
                }
                r
            }
            None => StatusCode::NOT_FOUND.into_response(),
        },
        "DELETE" => {
            g.objects.remove(&key);
            StatusCode::NO_CONTENT.into_response()
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

async fn serve_fake() -> (u16, Shared) {
    let st: Shared = Arc::new(Mutex::new(Fake::default()));
    let app = axum::Router::new().fallback(fake_s3).layer(axum::extract::DefaultBodyLimit::disable()).with_state(st.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = l.local_addr().expect("addr").port();
    tokio::spawn(async move {
        let _ = axum::serve(l, app).await;
    });
    (port, st)
}

fn accounts() -> Accounts {
    Accounts { keys: vec![ApiKey { key: "k".into(), secret: "s".into(), name: None, participant_types: vec![0, 1], hidden_allowed: true, ops_allowed: false, hook_allowed: false, subscribe: None, facts: None }], jwt_secret: None }
}

fn token(user: &str) -> String {
    accounts().issue(&TokenReq { api_key: "k".into(), api_secret: "s".into(), user_id: user.into(), participant_type: Some(0), hidden: Some(false), metadata: None, permission: None }, 60, 2048).expect("token").token
}

async fn rig(port: u16) -> (Arc<Hub>, Arc<Files>) {
    let ns = format!("fs3{}", common::now_ms() % 1_000_000);
    let (b, _rx) = Bus::open("n1", "n1-e", 30_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: ns.clone() }).await.expect("bus");
    b.declare_self().await.expect("self");
    let policy = common::policy::Policy::parse("").expect("policy");
    let ses = Ctx::new(policy.clone(), accounts(), b.clone(), 1 << 20);
    let chat = Arc::new(Chat::new(Store::open("memory:", Visibility::Shared).expect("store"), Limits::default()));
    let _ = ses.chat.set(chat.clone());
    let cfg = FileSection { driver: FileDriver::S3, base: "bucket/pre".into(), endpoint: Some(format!("http://127.0.0.1:{port}")), region: Some("ap-northeast-2".into()), max_bytes: None, max_uploads: None, max_downloads: None, listen: None, rec_keep_days: None };
    let files = Arc::new(Files::open(&cfg, chat.store.clone(), ses.plane().expect("plane")).expect("files"));
    let _ = ses.files.set(files.clone());
    let (fatal, _) = tokio::sync::mpsc::unbounded_channel();
    let sc = SupCfg { node: b.node.clone(), hub_inst: b.inst.clone(), build_label: None, backoff_ms: vec![100], intensity_max: 5, intensity_window: Duration::from_secs(60), hello_timeout: Duration::from_secs(1), extra_args: Vec::new(), sfu_args: Vec::new(), launch: Vec::new() };
    let sup = Supervisor::new(&[], sc, fatal);
    let sender = common::log::Sender::start(common::log::SenderConfig { node: b.node.clone(), proc_name: "oxhubd", epoch: None, sink: common::log::Sink::Stdout, log_dir: None, line_max: 2_047, queue_max: 64, spool_max: 0, level: common::policy::LoggingLevel::Warn });
    let (shutdown, _) = tokio::sync::mpsc::unbounded_channel();
    let hook = Arc::new(oxhubd::hook::Hook::new(&b.inst, Vec::new(), 100));
    let hub = Arc::new(Hub { node: b.node.clone(), inst: b.inst.clone(), build: "l1".into(), base_path: String::new(), policy, ses, bus: b.clone(), sup, sender, namespace: ns, shutdown, log_files: None, data_root: None, bot_account: None, hook });
    chat.store.create_space("S", None).expect("space");
    chat.store.join("S", "a", None, Some(1)).expect("join");
    (hub, files)
}

async fn call(h: &Arc<Hub>, method: Method, path: &str, body: Vec<u8>) -> (StatusCode, HeaderMap, Value) {
    let req = Request::builder().method(method).uri(path).header("authorization", format!("Bearer {}", token("a"))).header("content-type", "application/json").body(Body::from(body)).expect("req");
    let r = oxhubd::ops::http::router(h.clone()).oneshot(req).await.expect("answer");
    let (st, headers) = (r.status(), r.headers().clone());
    let b = axum::body::to_bytes(r.into_body(), 1 << 24).await.expect("body");
    (st, headers, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 251) as u8, (y % 241) as u8, 9])));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).expect("png");
    out.into_inner()
}

async fn fetch(url: &str) -> (u16, Vec<u8>) {
    let g = s3_request(&oxhubd::hook::webhook::tls(), "GET", url, None, &[], Sink::First(1 << 24)).await.expect("get");
    (g.status, g.bytes)
}

async fn send(url: &str, bytes: Vec<u8>, once: bool) -> u16 {
    let mut heads = vec![("content-type", "image/png")];
    if once {
        heads.push(("if-none-match", "*"));
    }
    s3_request(&oxhubd::hook::webhook::tls(), "PUT", url, Some(Bytes::from(bytes)), &heads, Sink::Drop).await.expect("put").status
}

async fn made(hub: &Arc<Hub>, name: &str, mime: &str, size: usize) -> (String, String) {
    let (st, _, c) = call(hub, Method::POST, "/files", json!({ "space_id": "S", "name": name, "size": size, "mime": mime }).to_string().into_bytes()).await;
    assert_eq!(st, StatusCode::CREATED, "{c}");
    assert_eq!(c["upload"]["headers"], json!({ "If-None-Match": "*" }), "연:RULE-CHAT-FILE-UPLOAD — the signed headers a client must send");
    (c["id"].as_str().expect("id").to_string(), c["upload"]["url"].as_str().expect("url").to_string())
}

fn temps() -> usize {
    std::fs::read_dir(std::env::temp_dir()).expect("tmp").flatten().filter(|e| e.file_name().to_string_lossy().starts_with("oxfile-")).filter(|e| e.path().is_file()).count()
}

#[tokio::test]
async fn s3_flow_child() {
    if std::env::var(CHILD).is_err() {
        return;
    }
    let (port, fake) = serve_fake().await;
    let (hub, files) = rig(port).await;
    let bytes = png(640, 480);
    let (id, url) = made(&hub, "사진 a.png", "image/png", bytes.len()).await;
    assert!(url.starts_with(&format!("http://127.0.0.1:{port}/bucket/pre/{id}/original?")) && url.contains("X-Amz-SignedHeaders=content-length%3Bhost%3Bif-none-match"), "{url}");
    let (st, _, _) = call(&hub, Method::PUT, &format!("/files/{id}"), bytes.clone()).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "the byte path is local only");
    let (st, _, d) = call(&hub, Method::POST, &format!("/files/{id}/done"), Vec::new()).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "no bytes yet {d}");
    let mut tampered = url.clone();
    tampered.replace_range(tampered.len() - 1.., if url.ends_with('0') { "1" } else { "0" });
    assert_eq!(send(&tampered, bytes.clone(), true).await, 403, "the fake checks the signature");
    assert_eq!(send(&url, vec![9u8; bytes.len() + 1], true).await, 403, "S-sym-IMPL-CHAT-FILE-DRIVER-3① — another size is refused by the signature");
    assert_eq!(send(&url, bytes.clone(), false).await, 403, "S-sym-IMPL-CHAT-FILE-DRIVER-3① — without if-none-match the signature does not hold");
    assert_eq!(send(&url, bytes.clone(), true).await, 200);
    let (st, _, d) = call(&hub, Method::POST, &format!("/files/{id}/done"), Vec::new()).await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!((d["w"].as_u64(), d["h"].as_u64(), d["thumb"].as_bool()), (Some(640), Some(480), Some(true)), "{d}");
    assert_eq!(send(&url, vec![7u8; bytes.len()], true).await, 412, "S-sym-IMPL-CHAT-FILE-DRIVER-3② — the same url does not write over the bytes after done");
    {
        let g = fake.lock().expect("fake");
        assert!(g.objects[&format!("/bucket/pre/{id}/original")].0 == bytes);
        assert_eq!(g.objects[&format!("/bucket/pre/{id}/thumbnail.jpg")].1, "image/jpeg");
        assert!(g.objects.contains_key(&format!("/bucket/pre/{id}/preview.jpg")));
    }
    let (st, h, _) = call(&hub, Method::GET, &format!("/files/{id}"), Vec::new()).await;
    assert_eq!(st, StatusCode::TEMPORARY_REDIRECT);
    let loc = h.get(header::LOCATION).and_then(|v| v.to_str().ok()).expect("location").to_string();
    assert!(loc.contains("response-content-disposition=") && loc.contains("X-Amz-Expires=300"), "{loc}");
    let (gs, got) = fetch(&loc).await;
    assert_eq!((gs, got == bytes), (200, true));
    let (st, h, _) = call(&hub, Method::GET, &format!("/files/{id}/thumbnail"), Vec::new()).await;
    assert_eq!(st, StatusCode::TEMPORARY_REDIRECT);
    let (gs, t) = fetch(h.get(header::LOCATION).and_then(|v| v.to_str().ok()).expect("location")).await;
    assert_eq!(gs, 200);
    let ti = image::load_from_memory(&t).expect("jpeg");
    assert!(ti.width() <= 120 && ti.height() <= 100 && (ti.width() == 120 || ti.height() == 100), "{}x{}", ti.width(), ti.height());

    let whole = |f: &Shared| f.lock().expect("fake").whole;
    let before = whole(&fake);
    let (id2, url2) = made(&hub, "b.pdf", "application/pdf", 3 << 20).await;
    assert_eq!(send(&url2, vec![1u8; 3 << 20], true).await, 200);
    let (st, _, d2) = call(&hub, Method::POST, &format!("/files/{id2}/done"), Vec::new()).await;
    assert_eq!((st, d2["thumb"].as_bool()), (StatusCode::OK, Some(false)), "{d2}");
    assert_eq!(whole(&fake), before, "S-sym-IMPL-CHAT-FILE-GUARD-9② — a file that is no picture is not brought over to the gateway");

    let (id3, url3) = made(&hub, "c.mp4", "video/mp4", 3 << 20).await;
    assert_eq!(send(&url3, vec![2u8; 3 << 20], true).await, 200);
    let (st, _, _) = call(&hub, Method::PUT, &format!("/files/{id3}/poster"), png(300, 200)).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _, d3) = call(&hub, Method::POST, &format!("/files/{id3}/done"), Vec::new()).await;
    assert_eq!((st, d3["thumb"].as_bool()), (StatusCode::OK, Some(true)), "{d3}");
    assert_eq!(whole(&fake), before + 1, "with a poster only the poster is brought over");

    let (id4, url4) = made(&hub, "d.png", "image/png", bytes.len()).await;
    assert_eq!(send(&url4, bytes.clone(), true).await, 200);
    let left = temps();
    fake.lock().expect("fake").stop = Some("half");
    let (h2, i4) = (hub.clone(), id4.clone());
    let j = tokio::spawn(async move { call(&h2, Method::POST, &format!("/files/{i4}/done"), Vec::new()).await });
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(temps(), left + 1, "stand check — the copy is on its way");
    j.abort();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(temps(), left, "정:IMPL-CHAT-FILE-DRIVER — the temporary copy goes when the caller goes");
    fake.lock().expect("fake").stop = Some("dead");
    let (st, h, _) = call(&hub, Method::POST, &format!("/files/{id4}/done"), Vec::new()).await;
    assert_eq!((st, h.get(header::RETRY_AFTER).is_some()), (StatusCode::SERVICE_UNAVAILABLE, true), "the store does not answer: 503 · Retry-After");
    fake.lock().expect("fake").stop = None;
    let (st, _, d4) = call(&hub, Method::POST, &format!("/files/{id4}/done"), Vec::new()).await;
    assert_eq!((st, d4["thumb"].as_bool()), (StatusCode::OK, Some(true)), "the same id is finished once the store is back: {d4}");
    let (id5, _) = made(&hub, "e.bin", "application/octet-stream", 10).await;
    let key = format!("/bucket/pre/{id5}/original");
    fake.lock().expect("fake").objects.insert(key.clone(), (vec![1u8; 9], String::new()));
    let (st, _, d5) = call(&hub, Method::POST, &format!("/files/{id5}/done"), Vec::new()).await;
    assert_eq!((st, d5["code"].as_u64()), (StatusCode::BAD_REQUEST, Some(1002)), "연:RULE-CHAT-FILE-DONE — another size than was said, on a store that did not keep the signature's word: {d5}");
    let (marked, removed) = files.sweep_once(common::now_ms() + 2 * 86_400_000).await.expect("sweep");
    assert_eq!((marked, removed), (5, 5), "five unbound files go");
    let g = fake.lock().expect("fake");
    assert!(g.objects.is_empty(), "{:?}", g.objects.keys().collect::<Vec<_>>());
    let n = |m: &str| g.hits.get(m).copied().unwrap_or(0);
    println!("{MARK} put={} head={} get={} delete={} refused={}", n("PUT"), n("HEAD"), n("GET"), n("DELETE"), g.refused);
}

#[test]
fn s3_driver_against_a_signing_fake() {
    let exe = std::env::current_exe().expect("exe");
    let out = std::process::Command::new(exe)
        .args(["s3_flow_child", "--exact", "--nocapture", "--test-threads", "1"])
        .env(CHILD, "1")
        .env("AWS_ACCESS_KEY_ID", AK)
        .env("AWS_SECRET_ACCESS_KEY", SK)
        .env_remove("AWS_SESSION_TOKEN")
        .output()
        .expect("child");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "child failed:\n{text}\n{}", String::from_utf8_lossy(&out.stderr));
    let line = text.lines().find_map(|l| l.find(MARK).map(|i| &l[i..])).unwrap_or_else(|| panic!("no {MARK} line — the child did not run:\n{text}"));
    let n = |k: &str| line.split_whitespace().find_map(|w| w.strip_prefix(&format!("{k}="))).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    assert!(n("put") >= 10 && n("head") >= 9 && n("get") >= 7 && n("delete") == 20 && n("refused") == 3, "{line}");
}
