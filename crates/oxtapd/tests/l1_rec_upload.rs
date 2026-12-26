// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-REC-UNIT · 정:IMPL-CFG-SYSTEM-FILE · 연:RULE-CHAT-FILE-UPLOAD · 연:RULE-CHAT-REC-FILE · model: claude-opus-5-5
//! 1층 녹취 올리기 — 가짜 게이트웨이(토큰 · 만들기 · 바이트 · 끝)로: 세 걸음 뒤 알림 `path = files/{id}` · 알림이 끝나면 로컬 사본 · 대기 표를 지움 · 안 닿는 주소는 건너 다음 주소 · 영구 실패(3022)는 알리지 않고 사본을 남김 · 모두 일시 실패면 줄 뒤로 가고 뒤 녹취가 먼저 간다 · 다시 할 때는 보낸 `id` 의 끝부터(3019 면 새로) · 늦은 끝을 기다린다 · 바이트의 1002 · 412 는 이미 있다는 뜻 · 몸 없는 404 는 일시 · 제 게이트웨이의 파일 포트(TLS)는 `--hub-ca` 로 · 기동 때 대기 표를 다시 줄에 넣음(사본이 없으면 표만 지움).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::envelope::Reply;
use common::talk::Report;
use oxtapd::upload::{Uploader, enqueue, queue_file, queued};
use oxtapd::{Account, Hub, hub_of};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tracing::field::{Field, Visit};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

const TALK: &str = "81330e4c018d2f0a1b2c3d4e5f6a7b8c9d0e";
const FID: &str = "0123456789abcdef0123456789abcdef";

trait Both: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send> Both for T {}

#[derive(Default)]
struct Seen {
    puts: Mutex<Vec<Vec<u8>>>,
    creates: AtomicUsize,
    dones: AtomicUsize,
    script: Mutex<Vec<(&'static str, u16, serde_json::Value)>>,
    done_ms: AtomicU64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Ok,
    Disabled,
    Busy,
}

async fn fake_hub(mode: Arc<Mutex<Mode>>, seen: Arc<Seen>) -> u16 {
    fake_hub_tls(mode, seen, None).await
}

async fn fake_hub_tls(mode: Arc<Mutex<Mode>>, seen: Arc<Seen>, tls: Option<tokio_rustls::TlsAcceptor>) -> u16 {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = l.local_addr().expect("addr").port();
    tokio::spawn(async move {
        loop {
            let Ok((s, _)) = l.accept().await else { return };
            let (mode, seen, tls) = (mode.clone(), seen.clone(), tls.clone());
            tokio::spawn(async move {
                let mut s: std::pin::Pin<Box<dyn Both>> = match tls {
                    None => Box::pin(s),
                    Some(a) => match a.accept(s).await {
                        Ok(t) => Box::pin(t),
                        Err(_) => return,
                    },
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 65536];
                let head_end = loop {
                    let Ok(n) = s.read(&mut tmp).await else { return };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                let len: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                while buf.len() < head_end + len {
                    let Ok(n) = s.read(&mut tmp).await else { return };
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
                let body = buf[head_end..].to_vec();
                let mut it = head.split_whitespace();
                let (method, path) = (it.next().unwrap_or("").to_string(), it.next().unwrap_or("").to_string());
                let m = *mode.lock().expect("mode");
                let step = if path.ends_with("/done") { "done" } else if method == "PUT" { "put" } else if path.ends_with("/files") { "create" } else { "" };
                if step == "done" {
                    seen.dones.fetch_add(1, Ordering::Relaxed);
                    tokio::time::sleep(Duration::from_millis(seen.done_ms.load(Ordering::Relaxed))).await;
                }
                let told = {
                    let mut g = seen.script.lock().expect("script");
                    g.iter().position(|(s, _, _)| *s == step).map(|i| g.remove(i))
                };
                let (st, out) = match (method.as_str(), path.as_str(), m) {
                    _ if told.is_some() => told.map(|(_, st, v)| (st, v)).expect("told"),
                    ("POST", p, _) if p.ends_with("/auth/token") => (200, json!({ "token": "t" })),
                    (_, _, Mode::Busy) => (503, json!({ "code": 5003 })),
                    ("POST", p, Mode::Disabled) if p.ends_with("/files") => (403, json!({ "code": 3022, "name": "FILE_DISABLED", "permanent": true })),
                    ("POST", p, _) if p.ends_with("/files") => {
                        seen.creates.fetch_add(1, Ordering::Relaxed);
                        (201, json!({ "id": FID, "upload": { "url": format!("files/{FID}") }, "expires_at": 1 }))
                    }
                    ("PUT", p, _) if p.ends_with(&format!("/files/{FID}")) => {
                        seen.puts.lock().expect("puts").push(body);
                        (204, json!(null))
                    }
                    ("POST", p, _) if p.ends_with("/done") => (200, json!({ "id": FID, "thumb": false })),
                    _ => (404, json!({ "code": 3019 })),
                };
                let text = if out.is_null() { String::new() } else { out.to_string() };
                let reply = format!("HTTP/1.1 {st} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
                let _ = s.write_all(reply.as_bytes()).await;
                let _ = s.shutdown().await;
            });
        }
    });
    port
}

fn root(tag: &str) -> PathBuf {
    let r = std::env::temp_dir().join(format!("oxtap-up-{tag}-{}-{}", std::process::id(), common::now_ms()));
    let _ = std::fs::remove_dir_all(&r);
    std::fs::create_dir_all(r.join("rec").join("ch-1")).expect("dir");
    r
}

fn closed(root: &Path, bytes: &[u8]) -> Report {
    let name = format!("ch-1-{TALK}-bot-a.ogg");
    std::fs::write(root.join("rec").join("ch-1").join(&name), bytes).expect("write");
    let r = Report::Rec { talk_id: TALK.into(), path: format!("rec/ch-1/{name}"), size: bytes.len() as u64, mime: "audio/ogg".into(), duration_ms: 900 };
    enqueue(root, "n1", &r);
    r
}

fn uploader(root: &Path, local: u16, bases: &[u16]) -> Uploader {
    let hub = |p: u16| hub_of(&format!("http://127.0.0.1:{p}/media"), None).expect("hub");
    Uploader { root: root.to_path_buf(), node: "n1".into(), local: hub(local), bases: bases.iter().map(|p| hub(*p)).collect::<Vec<Hub>>(), account: Account { key: "k".into(), secret: "s".into() }, ladder: vec![20, 20] }
}

async fn run_line(up: &Uploader, r: Report) -> (Vec<Report>, u64) {
    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(r).expect("queue");
    drop(tx);
    let got = Arc::new(Mutex::new(Vec::new()));
    let drops = AtomicU64::new(0);
    let g = got.clone();
    oxtapd::report_line(
        rx,
        Duration::from_millis(500),
        |p| {
            let g = g.clone();
            async move {
                g.lock().expect("got").push(serde_json::from_slice::<Report>(&p).expect("report"));
                Some(Reply::ok(json!({ "t": 1 })).encode())
            }
        },
        &drops,
        Some(up),
    )
    .await;
    let v = got.lock().expect("got").clone();
    (v, drops.load(Ordering::Relaxed))
}

fn dead_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    l.local_addr().expect("addr").port()
}

#[tokio::test]
async fn a_closed_talk_file_is_uploaded_then_reported_as_files_id_and_the_local_copy_goes() {
    let (mode, seen) = (Arc::new(Mutex::new(Mode::Ok)), Arc::new(Seen::default()));
    let port = fake_hub(mode, seen.clone()).await;
    let r = root("ok");
    let rep = closed(&r, b"OggS-bytes");
    let local = r.join("rec").join("ch-1").join(format!("ch-1-{TALK}-bot-a.ogg"));
    let up = uploader(&r, port, &[dead_port(), port]);
    let (sent, drops) = run_line(&up, rep).await;
    assert_eq!(drops, 0);
    assert_eq!(sent.len(), 1, "one rec report");
    let Report::Rec { path, size, mime, duration_ms, .. } = &sent[0] else { panic!("rec") };
    assert_eq!((path.as_str(), *size, mime.as_str(), *duration_ms), (format!("files/{FID}").as_str(), 10, "audio/ogg", 900), "정:IMPL-OPS-REC-UNIT 알림 — path = files/{{id}} after the upload");
    assert_eq!(seen.puts.lock().expect("puts").clone(), vec![b"OggS-bytes".to_vec()], "연:RULE-CHAT-FILE-UPLOAD — the bytes went with PUT · the dead base was skipped for the next");
    assert!(!local.exists(), "정:IMPL-OPS-REC-UNIT 올리기 — the local copy goes once the report is settled");
    assert!(!queue_file(&r, "n1", TALK).exists(), "the queue file goes too");
}

#[derive(Default)]
struct Fields(Vec<(String, String)>);

impl Visit for Fields {
    fn record_debug(&mut self, f: &Field, v: &dyn std::fmt::Debug) {
        self.0.push((f.name().to_string(), format!("{v:?}").trim_matches('"').to_string()));
    }
}

#[derive(Clone, Default)]
struct Uploaded(Arc<Mutex<Vec<(String, String)>>>);

impl<S: tracing::Subscriber> Layer<S> for Uploaded {
    fn on_event(&self, e: &tracing::Event<'_>, _: Context<'_, S>) {
        let mut f = Fields::default();
        e.record(&mut f);
        let get = |k: &str| f.0.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
        if get("message") == "rec uploaded" {
            self.0.lock().expect("lines").push((get("talk"), get("to")));
        }
    }
}

#[tokio::test]
async fn the_uploaded_line_names_the_talk_and_the_place_it_went_to() {
    let lines = Uploaded::default();
    tracing::subscriber::set_global_default(tracing_subscriber::registry().with(lines.clone())).expect("the only subscriber of this binary");
    tracing::callsite::rebuild_interest_cache();
    let port = fake_hub(Arc::new(Mutex::new(Mode::Ok)), Arc::new(Seen::default())).await;
    let r = root("line-to");
    let rep = closed(&r, b"OggS-bytes");
    run_line(&uploader(&r, port, &[port]), rep).await;
    let got = lines.0.lock().expect("lines").clone();
    assert!(got.contains(&(TALK.to_string(), format!("files/{FID}"))) && got.iter().all(|(talk, to)| talk != to), "정:IMPL-OPS-REC-UNIT 올리기 — `to` is where the file went, not the talk again: {got:?}");
}

#[tokio::test]
async fn a_permanent_refusal_keeps_the_local_copy_and_does_not_report() {
    let (mode, seen) = (Arc::new(Mutex::new(Mode::Disabled)), Arc::new(Seen::default()));
    let port = fake_hub(mode, seen).await;
    let r = root("off");
    let rep = closed(&r, b"x");
    let local = r.join("rec").join("ch-1").join(format!("ch-1-{TALK}-bot-a.ogg"));
    let (sent, _) = run_line(&uploader(&r, port, &[port]), rep).await;
    assert!(sent.is_empty(), "정:IMPL-OPS-REC-UNIT 올리기 — FILE_DISABLED is permanent: no report");
    assert!(local.exists(), "the local copy stays (keep days remove it)");
    assert!(!queue_file(&r, "n1", TALK).exists(), "and is not retried at the next boot");
}

#[tokio::test]
async fn every_base_failing_waits_on_the_ladder_and_tries_again() {
    let (mode, seen) = (Arc::new(Mutex::new(Mode::Busy)), Arc::new(Seen::default()));
    let port = fake_hub(mode.clone(), seen.clone()).await;
    let r = root("busy");
    let rep = closed(&r, b"abc");
    let m2 = mode.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(150)).await;
        *m2.lock().expect("mode") = Mode::Ok;
    });
    let (sent, _) = run_line(&uploader(&r, port, &[port]), rep).await;
    assert_eq!(sent.len(), 1, "정:IMPL-OPS-REC-UNIT 올리기 — passing failures go round the ladder until the base answers");
    assert_eq!(seen.creates.load(Ordering::Relaxed), 1, "one file made once it answered");
}

#[test]
fn the_boot_queue_holds_reports_whose_copies_are_there() {
    let r = root("boot");
    let rep = closed(&r, b"abc");
    let stale = Report::Rec { talk_id: "81330e4c018d2f0a1b2c3d4e5f6a7b8c9d0f".into(), path: "rec/ch-1/gone.ogg".into(), size: 1, mime: "audio/ogg".into(), duration_ms: 1 };
    enqueue(&r, "n1", &stale);
    assert_eq!(queued(&r, "n1"), vec![rep], "정:IMPL-OPS-REC-UNIT 올리기 — the boot puts waiting uploads back on the line");
    assert!(!queue_file(&r, "n1", stale.talk_id()).exists(), "a queue file without its copy is dropped");
    assert!(queued(&r, "n2").is_empty(), "another node's queue is not ours");
}

fn say(seen: &Seen, step: &'static str, st: u16, body: serde_json::Value) {
    seen.script.lock().expect("script").push((step, st, body));
}

fn counts(seen: &Seen) -> (usize, usize, usize) {
    (seen.creates.load(Ordering::Relaxed), seen.puts.lock().expect("puts").len(), seen.dones.load(Ordering::Relaxed))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_done_is_waited_for_and_a_failed_done_is_asked_again_with_the_same_id() {
    let seen = Arc::new(Seen::default());
    let port = fake_hub(Arc::new(Mutex::new(Mode::Ok)), seen.clone()).await;
    let r = root("late");
    seen.done_ms.store(6_000, Ordering::Relaxed);
    let (got, _) = run_line(&uploader(&r, port, &[port]), closed(&r, b"OggS-late")).await;
    assert_eq!((got.len(), counts(&seen)), (1, (1, 1, 1)), "S-sym-IMPL-OPS-REC-UNIT-11① — a done that takes six seconds is not a failure");
    seen.done_ms.store(0, Ordering::Relaxed);
    say(&seen, "done", 503, json!({ "code": 5003 }));
    say(&seen, "done", 503, json!({ "code": 5003 }));
    let (got, _) = run_line(&uploader(&r, port, &[port]), closed(&r, b"OggS-again")).await;
    assert_eq!((got.len(), counts(&seen)), (1, (2, 2, 4)), "S-sym-IMPL-OPS-REC-UNIT-11② — only the done is asked again, the bytes are not sent twice");
    say(&seen, "done", 503, json!({ "code": 5003 }));
    say(&seen, "done", 404, json!({ "code": 3019 }));
    let (got, _) = run_line(&uploader(&r, port, &[port]), closed(&r, b"OggS-gone")).await;
    assert_eq!((got.len(), counts(&seen)), (1, (4, 4, 7)), "an id that is gone starts over");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bytes_that_are_already_there_go_to_done_and_only_our_own_code_is_for_good() {
    let seen = Arc::new(Seen::default());
    let port = fake_hub(Arc::new(Mutex::new(Mode::Ok)), seen.clone()).await;
    let r = root("there");
    for (st, body) in [(400, json!({ "code": 1002 })), (412, json!(null))] {
        say(&seen, "put", st, body);
        let d = counts(&seen).2;
        let (got, _) = run_line(&uploader(&r, port, &[port]), closed(&r, b"OggS-there")).await;
        assert_eq!((got.len(), counts(&seen).2), (1, d + 1), "put {st} means the bytes are there");
    }
    for (step, st) in [("create", 404), ("put", 404), ("put", 403)] {
        say(&seen, step, st, json!(null));
        let (got, _) = run_line(&uploader(&r, port, &[port]), closed(&r, b"OggS-bare")).await;
        assert_eq!(got.len(), 1, "S-sym-IMPL-OPS-REC-UNIT-12① — {step} {st} without our body passes, the recording is not given up");
    }
    let c = counts(&seen).0;
    say(&seen, "put", 413, json!({ "code": 4010, "permanent": true }));
    let rep = closed(&r, b"OggS-big");
    let (got, _) = run_line(&uploader(&r, port, &[port]), rep.clone()).await;
    assert_eq!((got.len(), counts(&seen).0), (0, c + 1), "S-sym-IMPL-OPS-REC-UNIT-12② — our own code on the bytes is for good: not sent for ever");
    assert!(oxtapd::upload::local_of(&r, &rep).expect("local").is_file(), "the local copy stays");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_failing_recording_does_not_hold_the_next() {
    let seen = Arc::new(Seen::default());
    let port = fake_hub(Arc::new(Mutex::new(Mode::Ok)), seen.clone()).await;
    let r = root("line");
    for _ in 0..3 {
        say(&seen, "put", 500, json!(null));
    }
    let first = closed(&r, b"OggS-first");
    let name = format!("ch-1-{}-bot-a.ogg", common::talk::talk_id(9_000));
    std::fs::write(r.join("rec").join("ch-1").join(&name), b"OggS-second").expect("write");
    let second = Report::Rec { talk_id: name[5..41].into(), path: format!("rec/ch-1/{name}"), size: 11, mime: "audio/ogg".into(), duration_ms: 900 };
    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(first.clone()).expect("queue");
    let mut up = uploader(&r, port, &[port]);
    up.ladder = vec![400];
    let got = Arc::new(Mutex::new(Vec::new()));
    let (g, drops) = (got.clone(), AtomicU64::new(0));
    let line = oxtapd::report_line(
        rx,
        Duration::from_millis(500),
        move |p| {
            g.lock().expect("got").push(serde_json::from_slice::<Report>(&p).expect("report").talk_id().to_string());
            async { Some(Reply::ok(json!({ "t": 1 })).encode()) }
        },
        &drops,
        Some(&up),
    );
    let feed = async {
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        tx.send(second.clone()).expect("queue");
        drop(tx);
    };
    tokio::join!(line, feed);
    assert_eq!(*got.lock().expect("got"), vec![second.talk_id().to_string(), first.talk_id().to_string()], "S-sym-IMPL-OPS-REC-UNIT-11③ — the one behind goes first while the failing one waits its turn");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_file_port_of_our_own_tls_hub_is_reached_with_the_hub_ca() {
    let k = rcgen::KeyPair::generate().expect("key");
    let cert = rcgen::CertificateParams::new(vec!["media.example.com".to_string()]).expect("params").self_signed(&k).expect("self signed");
    let cfg = tokio_rustls::rustls::ServerConfig::builder_with_provider(Arc::new(tokio_rustls::rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(vec![cert.der().clone()], tokio_rustls::rustls::pki_types::PrivateKeyDer::Pkcs8(k.serialize_der().into()))
        .expect("cert");
    let acc = tokio_rustls::TlsAcceptor::from(Arc::new(cfg));
    let (mode, seen) = (Arc::new(Mutex::new(Mode::Ok)), Arc::new(Seen::default()));
    let main = fake_hub_tls(mode.clone(), Arc::new(Seen::default()), Some(acc.clone())).await;
    let file = fake_hub_tls(mode, seen.clone(), Some(acc)).await;
    let hub_base = format!("https://127.0.0.1:{main}/media");
    let local = hub_of(&hub_base, Some(cert.pem().as_bytes())).expect("hub");
    let bases = oxtapd::upload::bases_of(&format!("https://127.0.0.1:{file}/media"), &hub_base, &local).expect("bases");
    let r = root("tls");
    let up = Uploader { root: r.clone(), node: "n1".into(), local: local.clone(), bases, account: Account { key: "k".into(), secret: "s".into() }, ladder: vec![20] };
    let got = tokio::time::timeout(Duration::from_secs(8), run_line(&up, closed(&r, b"OggS-tls"))).await;
    assert_eq!((got.map(|g| g.0.len()).unwrap_or(0), counts(&seen).0), (1, 1), "S-sym-IMPL-OPS-REC-UNIT-13① — the file port of our own hub is trusted like the hub itself");
    let six = oxtapd::upload::bases_of("https://[::1]:11002/media", "https://[::1]:11001/media", &Hub { host: "::1".into(), port: 11001, path: "/media".into(), tls: local.tls.clone() }).expect("v6");
    assert_eq!((six[0].host.as_str(), six[0].port, six[0].path.as_str(), six[0].tls.is_some()), ("::1", 11002, "/media", true), "brackets come off");
}
