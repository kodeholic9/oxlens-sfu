// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-REC-UNIT · 정:IMPL-CFG-SYSTEM-FILE · 연:RULE-CHAT-FILE-UPLOAD · 연:RULE-CHAT-REC-FILE · model: claude-opus-5-5
//! 1층 녹취 올리기 — 가짜 게이트웨이(토큰 · 만들기 · 바이트 · 끝)로: 세 걸음 뒤 알림 `path = files/{id}` · 알림이 끝나면 로컬 사본 · 대기 표를 지움 · 안 닿는 주소는 건너 다음 주소 · 영구 실패(3022)는 알리지 않고 사본을 남김 · 모두 일시 실패면 사다리로 다시 · 기동 때 대기 표를 다시 줄에 넣음(사본이 없으면 표만 지움).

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

const TALK: &str = "81330e4c018d2f0a1b2c3d4e5f6a7b8c9d0e";
const FID: &str = "0123456789abcdef0123456789abcdef";

#[derive(Default)]
struct Seen {
    puts: Mutex<Vec<Vec<u8>>>,
    creates: AtomicUsize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Ok,
    Disabled,
    Busy,
}

async fn fake_hub(mode: Arc<Mutex<Mode>>, seen: Arc<Seen>) -> u16 {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = l.local_addr().expect("addr").port();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else { return };
            let (mode, seen) = (mode.clone(), seen.clone());
            tokio::spawn(async move {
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
                let (st, out) = match (method.as_str(), path.as_str(), m) {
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
                let text = if st == 204 { String::new() } else { out.to_string() };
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
