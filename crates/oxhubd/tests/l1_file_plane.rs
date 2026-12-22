// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-GUARD · 정:IMPL-CHAT-FILE-DRIVER · 정:IMPL-CHAT-FILE-SWEEP · 정:IMPL-CFG-SYSTEM-FILE · 연:RULE-CHAT-FILE-UPLOAD · 연:RULE-CHAT-FILE-PUT · 연:RULE-CHAT-FILE-DOWNLOAD · model: claude-opus-5-5
//! 1층 동작 — 파일 쪽 스레드 분리를 진짜 소켓으로 밟는다: 디스크가 멎어도(읽는 쪽이 없는 FIFO) 채팅 DB · WS 응답이 돈다 · 파일 리스너(소켓부터 파일 런타임 · 본 포트는 3022) · 안 받는 클라는 끊고 허가 · 버퍼를 거둔다 · 한 사용자 상한 · 줄 상한은 503(`Retry-After`) · 끊긴 올리기는 반쯤 받은 파일을 지운다 · 조각이 어떻게 와도 바이트가 같다 · 304 는 권한 검사 뒤 · 엔진(시한 · 건너뜀 · 패닉 뒤에도 돈다) · 저장소 표식(없음 · 다름 · 빠진 마운트 · 멎음 → 503 · 돌아오면 다시 연다) · 토큰을 몸보다 먼저 · 조금씩 흘리는 올리기 · 받는 중 정리 · 못 읽음과 그림 아님 · 방향 여덟 · 겹친 끝은 하나 · 빈 곳 하한.

use std::io::{Read, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::system::{ApiKey, FileDriver, FileSection, Visibility};
use oxhubd::bus::{Bus, BusCfg};
use oxhubd::chat::file::disk::{Engine, Fault, Held, MARK};
use oxhubd::chat::file::plane::{self, CHUNK, Knobs, Lane, Plane, WINDOW};
use oxhubd::chat::file::s3;
use oxhubd::chat::file::{Files, Variant};
use oxhubd::chat::store::Store;
use oxhubd::chat::{Chat, Limits};
use oxhubd::ops::Hub;
use oxhubd::ops::supervisor::{SupCfg, Supervisor};
use oxhubd::ses::Ctx;
use oxhubd::ses::token::Accounts;
use oxsig::Op;
use oxsig::msg::TokenReq;
use futures_util::StreamExt;
use serde_json::{Value, json};

fn accounts() -> Accounts {
    Accounts { keys: vec![ApiKey { key: "k".into(), secret: "s".into(), name: None, participant_types: vec![0, 1], hidden_allowed: true, ops_allowed: false, hook_allowed: false, subscribe: None, facts: None }], jwt_secret: None }
}

fn token(user: &str) -> String {
    accounts().issue(&TokenReq { api_key: "k".into(), api_secret: "s".into(), user_id: user.into(), participant_type: Some(0), hidden: Some(false), metadata: None, permission: None }, 60, 2048).expect("token").token
}

struct Rig {
    hub: Arc<Hub>,
    chat: Arc<Chat>,
    files: Arc<Files>,
    plane: Arc<Plane>,
    main: SocketAddr,
    file: SocketAddr,
    dir: PathBuf,
}

async fn rig(tag: &str, k: Knobs, listen: bool) -> Rig {
    let ns = format!("fp{tag}{}", common::now_ms() % 10_000_000);
    let dir = std::env::temp_dir().join(format!("oxfile-pl-{tag}-{}-{}", std::process::id(), common::now_ms()));
    std::fs::create_dir_all(&dir).expect("dir");
    let (b, _rx) = Bus::open("n1", "n1-e", 30_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: ns.clone() }).await.expect("bus");
    b.declare_self().await.expect("self");
    let policy = common::policy::Policy::parse("").expect("policy");
    let ses = Ctx::new(policy.clone(), accounts(), b.clone(), 1 << 20);
    let chat = Arc::new(Chat::new(Store::open(&format!("sqlite:{}", dir.join("chat.db").display()), Visibility::Shared).expect("store"), Limits::default()));
    let _ = ses.chat.set(chat.clone());
    let plane = Plane::start(k).expect("plane");
    let _ = ses.plane.set(plane.clone());
    let cfg = FileSection { driver: FileDriver::Local, base: dir.join("files").display().to_string(), endpoint: None, region: None, max_bytes: None, max_uploads: None, max_downloads: None, listen: listen.then(|| "127.0.0.1:0".into()), rec_keep_days: None };
    std::fs::create_dir(dir.join("files")).expect("base");
    let files = Arc::new(Files::open(&cfg, chat.store.clone(), plane.clone()).expect("files"));
    files.watch_once().await;
    let _ = ses.files.set(files.clone());
    let (fatal, _) = tokio::sync::mpsc::unbounded_channel();
    let sc = SupCfg { node: b.node.clone(), hub_inst: b.inst.clone(), build_label: None, backoff_ms: vec![100], intensity_max: 5, intensity_window: Duration::from_secs(60), hello_timeout: Duration::from_secs(1), extra_args: Vec::new(), sfu_args: Vec::new(), launch: Vec::new() };
    let sup = Supervisor::new(&[], sc, fatal);
    let sender = common::log::Sender::start(common::log::SenderConfig { node: b.node.clone(), proc_name: "oxhubd", epoch: None, sink: common::log::Sink::Stdout, log_dir: None, line_max: 2_047, queue_max: 64, spool_max: 0, level: common::policy::LoggingLevel::Warn });
    let (shutdown, _) = tokio::sync::mpsc::unbounded_channel();
    let hook = Arc::new(oxhubd::hook::Hook::new(&b.inst, Vec::new(), 100));
    let hub = Arc::new(Hub { node: b.node.clone(), inst: b.inst.clone(), build: "l1".into(), base_path: "/media".into(), policy, ses, bus: b.clone(), sup, sender, namespace: ns, shutdown, log_files: None, data_root: None, bot_account: None, hook });
    chat.store.create_space("S", None).expect("space");
    for u in ["a", "b"] {
        chat.store.join("S", u, None, Some(1)).expect("join");
    }
    let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("port");
    let main = probe.local_addr().expect("addr");
    drop(probe);
    oxhubd::ops::http::serve(hub.clone(), &main.to_string(), None).await.expect("serve");
    let file = if listen { oxhubd::ops::http::serve_files(hub.clone(), "127.0.0.1:0", None).await.expect("file listener") } else { main };
    Rig { hub, chat, files, plane, main, file, dir }
}

struct Got {
    st: u16,
    head: String,
    body: Vec<u8>,
}

impl Got {
    fn header(&self, k: &str) -> Option<String> {
        self.head.lines().find_map(|l| l.split_once(": ").filter(|(a, _)| a.eq_ignore_ascii_case(k)).map(|(_, v)| v.to_string()))
    }
    fn code(&self) -> u64 {
        serde_json::from_slice::<Value>(&self.body).ok().and_then(|v| v["code"].as_u64()).unwrap_or(0)
    }
}

fn ask(at: SocketAddr, method: &str, path: &str, user: &str, extra: &[(&str, &str)], len: Option<usize>) -> std::net::TcpStream {
    let mut s = std::net::TcpStream::connect(at).expect("connect");
    let mut r = format!("{method} /media{path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nAuthorization: Bearer {}\r\n", token(user));
    for (k, v) in extra {
        r.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(n) = len {
        r.push_str(&format!("Content-Length: {n}\r\n"));
    }
    r.push_str("\r\n");
    s.write_all(r.as_bytes()).expect("ask");
    s
}

fn answer(mut s: std::net::TcpStream) -> Got {
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let i = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(raw.len());
    let head = String::from_utf8_lossy(&raw[..i]).into_owned();
    let st = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    Got { st, head, body: raw.get(i + 4..).unwrap_or(&[]).to_vec() }
}

async fn go<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.expect("thread")
}

async fn whole(at: SocketAddr, method: &'static str, path: String, user: &'static str, extra: Vec<(&'static str, String)>, body: Vec<u8>) -> Got {
    go(move || {
        let ex: Vec<(&str, &str)> = extra.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let mut s = ask(at, method, &path, user, &ex, (method != "GET").then_some(body.len()));
        let _ = s.write_all(&body);
        answer(s)
    })
    .await
}

async fn create(at: SocketAddr, user: &'static str, size: usize) -> String {
    let b = json!({ "space_id": "S", "name": "n.bin", "size": size, "mime": "application/octet-stream" }).to_string().into_bytes();
    let g = whole(at, "POST", "/files".into(), user, vec![("Content-Type", "application/json".into())], b).await;
    assert_eq!(g.st, 201, "{}", g.head);
    serde_json::from_slice::<Value>(&g.body).expect("json")["id"].as_str().expect("id").to_string()
}

async fn upload(at: SocketAddr, user: &'static str, bytes: &[u8]) -> String {
    let id = create(at, user, bytes.len()).await;
    assert_eq!(whole(at, "PUT", format!("/files/{id}"), user, vec![], bytes.to_vec()).await.st, 204);
    let d = whole(at, "POST", format!("/files/{id}/done"), user, vec![], vec![]).await;
    assert_eq!(d.st, 200, "{}", String::from_utf8_lossy(&d.body));
    id
}

async fn until(what: &str, secs: u64, mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < Duration::from_secs(secs), "{what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

struct Frozen(PathBuf);

impl Drop for Frozen {
    fn drop(&mut self) {
        if let Ok(f) = std::fs::OpenOptions::new().read(true).write(true).open(&self.0) {
            std::mem::forget(f);
        }
    }
}

fn freeze(r: &Rig, id: &str) -> Frozen {
    let p = r.files.local().expect("local").path(id, Variant::Original);
    std::fs::remove_file(&p).expect("rm");
    assert!(std::process::Command::new("mkfifo").arg(&p).status().expect("mkfifo").success());
    Frozen(p)
}

fn pattern(n: usize, seed: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 131 + seed) >> 5) as u8 ^ (i as u8)).collect()
}

#[test]
fn a_frozen_disk_does_not_stop_chat_or_the_socket_loop() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).max_blocking_threads(4).enable_all().build().expect("rt");
    rt.block_on(async {
        let k = Knobs { disk_threads: 4, disk_line: 64, user_downloads: 64, disk_wait: Duration::from_secs(3), wait: Duration::from_secs(3), ..Default::default() };
        let r = rig("frozen", k, false).await;
        let id = upload(r.main, "a", &pattern(10_000, 1)).await;
        let fifo = freeze(&r, &id);
        let held: Vec<_> = (0..40).map(|_| ask(r.main, "GET", &format!("/files/{id}"), "a", &[], None)).collect();
        until("the disk threads are all stuck and the line is standing", 5, || r.plane.disk.waiting() >= 30).await;
        let mut worst = Duration::ZERO;
        for i in 0..50u32 {
            let t = Instant::now();
            let body = json!({ "space_id": "S", "msg_id": format!("{:036x}", 1_000 + i), "content": "x" });
            let sent = tokio::time::timeout(Duration::from_secs(2), r.chat.handle("a", "sid", Op::Message, body, 256)).await;
            assert!(matches!(sent, Ok(Ok(_))), "S-sym-IMPL-CHAT-FILE-GUARD-4① — chat DB calls go on while the file disk is frozen (call {i}: {:?})", sent.map(|x| x.err()));
            worst = worst.max(t.elapsed());
        }
        let at = r.main;
        let t = Instant::now();
        let live = tokio::time::timeout(Duration::from_secs(2), go(move || {
            let mut s = std::net::TcpStream::connect(at).expect("connect");
            s.write_all(b"GET /healthz/live HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").expect("ask");
            answer(s).st
        }))
        .await;
        assert_eq!(live.ok(), Some(200), "S-sym-IMPL-CHAT-FILE-GUARD-4① — the signaling socket loop answers");
        assert!(worst < Duration::from_secs(1) && t.elapsed() < Duration::from_secs(1), "worst {worst:?}");
        let mut st = Vec::new();
        for s in held {
            st.push(go(move || answer(s)).await);
        }
        assert!(st.iter().all(|g| g.st == 503 && g.header("retry-after").is_some()), "every frozen request ends with 503 · Retry-After, not a hang: {:?}", st.iter().map(|g| g.st).collect::<Vec<_>>());
        until("tickets come back", 5, || r.plane.down.free() == 64).await;
        drop(fifo);
        let _ = std::fs::remove_dir_all(&r.dir);
    });
    rt.shutdown_background();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_websocket_answers_while_the_disk_is_frozen() {
    use futures_util::SinkExt;
    use tokio_tungstenite::tungstenite::Message;
    let k = Knobs { disk_threads: 2, disk_wait: Duration::from_secs(3), wait: Duration::from_secs(3), ..Default::default() };
    let r = rig("ws", k, false).await;
    let id = upload(r.main, "a", &pattern(10_000, 2)).await;
    let fifo = freeze(&r, &id);
    let held: Vec<_> = (0..8).map(|_| ask(r.main, "GET", &format!("/files/{id}"), "a", &[], None)).collect();
    until("stuck", 5, || r.plane.disk.waiting() >= 4).await;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{}/media/ws", r.main)).await.expect("ws");
    let frame = |op: Op, pid: u32, v: &Value| Message::Binary(oxsig::frame::encode(oxsig::frame::FrameKind::Request, op.as_u16(), pid, v.to_string().as_bytes()));
    ws.send(frame(Op::Bind, 1, &json!({ "token": token("b") }))).await.expect("bind");
    let t = Instant::now();
    let got = tokio::time::timeout(Duration::from_secs(2), ws.next()).await;
    assert!(matches!(got, Ok(Some(Ok(Message::Binary(_))))), "S-sym-IMPL-CHAT-FILE-GUARD-4① — BIND is answered: {got:?}");
    ws.send(frame(Op::SpaceList, 2, &json!({}))).await.expect("list");
    let got = tokio::time::timeout(Duration::from_secs(2), ws.next()).await;
    assert!(matches!(got, Ok(Some(Ok(Message::Binary(_))))) && t.elapsed() < Duration::from_secs(1), "SPACE_LIST (chat DB) over the socket: {got:?}");
    drop(fifo);
    drop(held);
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_file_listener_takes_the_paths_and_the_main_port_gives_them_up() {
    let r = rig("listen", Knobs::default(), true).await;
    let bytes = pattern(3 * CHUNK + 777, 3);
    let id = upload(r.file, "a", &bytes).await;
    let g = whole(r.file, "GET", format!("/files/{id}"), "a", vec![], vec![]).await;
    assert_eq!((g.st, g.body == bytes), (200, true), "정:IMPL-CFG-SYSTEM-FILE [file] listen — the file port serves");
    let m = whole(r.main, "GET", format!("/files/{id}"), "a", vec![], vec![]).await;
    assert_eq!((m.st, m.code()), (403, 3022), "the main port answers like a gateway without the feature");
    let p = whole(r.main, "POST", "/files".into(), "a", vec![], b"{}".to_vec()).await;
    assert_eq!((p.st, p.code()), (403, 3022));
    let w = whole(r.file, "POST", "/auth/token".into(), "a", vec![], b"{}".to_vec()).await;
    assert_eq!(w.st, 404, "the file port has the file paths only");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_that_takes_no_bytes_is_cut_and_everything_comes_back() {
    for listen in [true, false] {
        let k = Knobs { stall: Duration::from_millis(900), downloads: 4, user_downloads: 4, wait: Duration::from_secs(10), ..Default::default() };
        let r = rig(if listen { "stall1" } else { "stall0" }, k, listen).await;
        let id = upload(r.file, "a", &pattern(30_000_000, 4)).await;
        let held: Vec<_> = (0..4).map(|_| ask(r.file, "GET", &format!("/files/{id}"), "a", &[], None)).collect();
        until("four slots taken", 5, || r.plane.down.free() == 0).await;
        let t = Instant::now();
        let id2 = upload(r.file, "b", b"hello").await;
        let g = whole(r.file, "GET", format!("/files/{id2}"), "b", vec![], vec![]).await;
        assert_eq!((g.st, g.body.as_slice()), (200, &b"hello"[..]), "S-sym-IMPL-CHAT-FILE-GUARD-5① — a normal client gets its turn after the stalled ones are cut");
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
        until("S-sym-IMPL-CHAT-FILE-GUARD-5② every slot is back", 5, || r.plane.down.free() == 4 && r.plane.down.users() == 0).await;
        for s in held {
            let g = go(move || answer(s)).await;
            assert!(g.body.len() < 30_000_000, "the connection was closed before the end");
        }
        let _ = std::fs::remove_dir_all(&r.dir);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_client_that_keeps_moving_is_not_cut() {
    let k = Knobs { stall: Duration::from_millis(2_500), ..Default::default() };
    let r = rig("slow", k, true).await;
    let bytes = pattern(12_000_000, 5);
    let id = upload(r.file, "a", &bytes).await;
    let mut s = ask(r.file, "GET", &format!("/files/{id}"), "a", &[], None);
    let got = go(move || {
        let (mut raw, mut b, t) = (Vec::new(), vec![0u8; 16_384], Instant::now());
        while t.elapsed() < Duration::from_secs(6) {
            let n = s.read(&mut b).expect("still open");
            raw.extend_from_slice(&b[..n]);
            std::thread::sleep(Duration::from_millis(50));
        }
        s.read_to_end(&mut raw).expect("rest");
        raw
    })
    .await;
    assert!(got.ends_with(&bytes[bytes.len() - 100_000..]) && got.len() > bytes.len(), "S-sym-IMPL-CHAT-FILE-GUARD-5③ — the limit is between two moves, not the whole download: a client slower than the limit in total gets the whole file");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gone_client_frees_the_stream_and_a_cut_upload_leaves_no_part() {
    let r = rig("gone", Knobs::default(), true).await;
    let id = upload(r.file, "a", &pattern(40_000_000, 6)).await;
    let s = ask(r.file, "GET", &format!("/files/{id}"), "a", &[], None);
    until("streaming", 5, || r.plane.down.free() == 63).await;
    drop(s);
    until("S-sym-IMPL-CHAT-FILE-GUARD-5② the slot is back when the client goes", 5, || r.plane.down.free() == 64).await;
    let part = r.dir.join("files").join(".part");
    let parts = || std::fs::read_dir(&part).expect("parts").count();
    let id = create(r.file, "a", 5_000_000).await;
    let mut s = ask(r.file, "PUT", &format!("/files/{id}"), "a", &[], Some(5_000_000));
    s.write_all(&vec![1u8; 2_000_000]).expect("half");
    until("half received", 5, || parts() == 1).await;
    drop(s);
    until("S-sym-IMPL-CHAT-FILE-GUARD-5② the half-received file goes and the upload slot is back", 5, || parts() == 0 && r.plane.up.free() == 32).await;
    assert_eq!((parts(), r.plane.up.free(), r.plane.down.free()), (0, 32, 64), "S-sym-IMPL-CHAT-FILE-GUARD-5② — nothing of a cut transfer is left");
    let whole_again = whole(r.file, "PUT", format!("/files/{id}"), "a", vec![], vec![2u8; 5_000_000]).await;
    assert_eq!(whole_again.st, 204, "연:RULE-CHAT-FILE-PUT — a cut PUT starts over");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_that_stops_is_ended() {
    let r = rig("upstall", Knobs { stall: Duration::from_millis(500), ..Default::default() }, true).await;
    let id = create(r.file, "a", 1_000_000).await;
    let mut s = ask(r.file, "PUT", &format!("/files/{id}"), "a", &[], Some(1_000_000));
    s.write_all(&[1u8; 1000]).expect("some");
    let t = Instant::now();
    let g = go(move || answer(s)).await;
    assert!(g.st == 400 && t.elapsed() < Duration::from_secs(4), "S-sym-IMPL-CHAT-FILE-GUARD-5① the upload ends ({} after {:?})", g.st, t.elapsed());
    until("slot back", 5, || r.plane.up.free() == 32).await;
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test]
async fn one_user_cannot_take_every_stream_and_a_long_line_is_refused() {
    let l = Lane::new(plane::Limits { all: 4, user: 2, line: 3, user_line: 3, wait: Duration::from_millis(300) });
    let a1 = l.enter("a").await.expect("1");
    let _a2 = l.enter("a").await.expect("2");
    let l2 = l.clone();
    let third = tokio::spawn(async move { l2.enter("a").await.is_ok() });
    tokio::time::sleep(Duration::from_millis(50)).await;
    let b = tokio::time::timeout(Duration::from_millis(50), l.enter("b")).await.expect("at once").expect("another user");
    assert!(!third.is_finished(), "S-sym-IMPL-CHAT-FILE-GUARD-6① — the third of one user waits, another user goes at once");
    drop(a1);
    assert!(third.await.expect("join"), "goes when one of its own ends");
    drop(b);
    let _x = l.enter("x").await.expect("x");
    let _y = l.enter("y").await.expect("y");
    let _z = l.enter("z").await.expect("z");
    let mut line = Vec::new();
    for i in 0..3 {
        let l3 = l.clone();
        line.push(tokio::spawn(async move { l3.enter(&format!("w{i}")).await.is_ok() }));
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    let t = Instant::now();
    assert!(l.enter("late").await.is_err() && t.elapsed() < Duration::from_millis(50), "S-sym-IMPL-CHAT-FILE-GUARD-6② — a full line refuses at once");
    let r: Vec<bool> = futures_util::future::join_all(line).await.into_iter().map(|x| x.expect("join")).collect();
    assert_eq!(r.iter().filter(|x| **x).count(), 0, "S-sym-IMPL-CHAT-FILE-GUARD-6② — waiting has an end");
    drop((_a2, _x, _y, _z));
    assert_eq!(l.users(), 0, "정:IMPL-CHAT-FILE-GUARD — a refused user leaves nothing behind");
}

#[tokio::test]
async fn one_user_cannot_fill_the_waiting_line_of_any_lane() {
    let k = Knobs::default();
    let p = Plane::start(k.clone()).expect("plane");
    for (what, lane, all) in [("uploads", &p.up, k.uploads), ("downloads", &p.down, k.downloads), ("thumbnails", &p.thumbs, 2)] {
        let mut held = Vec::new();
        let mut n = 0;
        while lane.free() > 0 {
            for _ in 0..2 {
                held.push(lane.enter(&format!("other{n}")).await.expect("free"));
            }
            n += 1;
        }
        assert_eq!(held.len(), all, "stand check — {what} are all taken");
        let mut greedy = Vec::new();
        for _ in 0..k.line + 40 {
            let l = lane.clone();
            greedy.push(tokio::spawn(async move { l.enter("greedy").await.is_ok() }));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        let l = lane.clone();
        let next = tokio::spawn(async move { l.enter("next").await.is_ok() });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!next.is_finished(), "S-sym-IMPL-CHAT-FILE-GUARD-6③ — {what}: one user standing in line {} times leaves room for another", k.line + 40);
        assert_eq!(greedy.iter().filter(|g| !g.is_finished()).count(), k.user_line, "정:IMPL-CHAT-FILE-GUARD — {what}: what is over one user's share is refused at once");
        greedy.iter().for_each(|g| g.abort());
        drop(held);
        assert!(next.await.expect("join"), "{what}: and it gets its turn");
        assert_eq!((lane.free(), lane.users()), (all, 0), "{what}: nothing is left behind");
        let mut many = Vec::new();
        for _ in 0..100 {
            let l = lane.clone();
            many.push(tokio::spawn(async move {
                let t = l.enter("album").await;
                tokio::time::sleep(Duration::from_millis(1)).await;
                t.is_ok()
            }));
        }
        for m in many {
            assert!(m.await.expect("join"), "{what}: a hundred pictures sent at once all go");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_line_is_503_with_retry_after() {
    let k = Knobs { downloads: 1, user_downloads: 1, line: 1, wait: Duration::from_millis(400), ..Default::default() };
    let r = rig("line", k, false).await;
    let id = upload(r.main, "a", &pattern(30_000_000, 7)).await;
    let held = ask(r.main, "GET", &format!("/files/{id}"), "a", &[], None);
    until("taken", 5, || r.plane.down.free() == 0).await;
    let g = whole(r.main, "GET", format!("/files/{id}"), "a", vec![], vec![]).await;
    assert_eq!((g.st, g.code(), g.header("retry-after")), (503, 5003, Some("5".into())), "S-sym-IMPL-CHAT-FILE-GUARD-6② 연:RULE-CHAT-FILE-UPLOAD");
    drop(held);
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bytes_are_the_same_whatever_the_pieces() {
    let r = rig("bytes", Knobs::default(), true).await;
    for (i, n) in [1, 4_095, CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK, 5 * CHUNK + 13].into_iter().enumerate() {
        let bytes = pattern(n, i);
        let id = create(r.file, "a", n).await;
        let (at, b2, path) = (r.file, bytes.clone(), format!("/files/{id}"));
        let g = go(move || {
            let mut s = ask(at, "PUT", &path, "a", &[], Some(b2.len()));
            let (mut at, mut step) = (0, 1);
            while at < b2.len() {
                let to = (at + step).min(b2.len());
                s.write_all(&b2[at..to]).expect("piece");
                at = to;
                step = step * 7 % 65_537 + 1;
            }
            answer(s)
        })
        .await;
        assert_eq!(g.st, 204, "size {n}");
        assert_eq!(whole(r.file, "POST", format!("/files/{id}/done"), "a", vec![], vec![]).await.st, 200);
        assert!(std::fs::read(r.files.local().expect("local").path(&id, Variant::Original)).expect("disk") == bytes, "on disk · size {n}");
        assert!(whole(r.file, "GET", format!("/files/{id}"), "a", vec![], vec![]).await.body == bytes, "back · size {n}");
        if n > 10 {
            let (a, b) = (n / 3, n - 2);
            let g = whole(r.file, "GET", format!("/files/{id}"), "a", vec![("Range", format!("bytes={a}-{b}"))], vec![]).await;
            assert!(g.st == 206 && g.body == bytes[a..=b], "range · size {n}");
        }
    }
    until("buffers and windows are back", 5, || r.plane.down.free() == 64).await;
    assert!(r.plane.bufs.idle() >= 1 && r.plane.bufs.idle() <= WINDOW * 8, "buffers are kept and used again ({})", r.plane.bufs.idle());
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_reads_ahead_only_as_far_as_its_window() {
    let r = rig("ahead", Knobs { stall: Duration::from_secs(20), ..Default::default() }, true).await;
    let id = upload(r.file, "a", &pattern(60_000_000, 8)).await;
    let s = ask(r.file, "GET", &format!("/files/{id}"), "a", &[], None);
    until("streaming", 5, || r.plane.down.free() == 63).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(r.plane.bufs.made() <= WINDOW, "S-sym-IMPL-CHAT-FILE-GUARD-7① — a client that does not read holds {WINDOW} buffers at most ({})", r.plane.bufs.made());
    drop(s);
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn not_modified_comes_after_the_permission_check() {
    let r = rig("etag", Knobs::default(), true).await;
    let id = upload(r.file, "a", b"0123456789").await;
    let p = format!("/files/{id}");
    let g = whole(r.file, "GET", p.clone(), "a", vec![], vec![]).await;
    let tag = g.header("etag").expect("etag");
    assert_eq!((tag.clone(), g.header("cache-control")), (format!("\"{id}\""), Some("private, max-age=31536000, immutable".into())), "연:RULE-CHAT-FILE-DOWNLOAD");
    assert!(g.header("vary").is_some_and(|v| v.contains("Authorization")), "another user on the same browser asks again");
    let n = whole(r.file, "GET", p.clone(), "a", vec![("If-None-Match", tag.clone())], vec![]).await;
    assert_eq!((n.st, n.body.len(), n.header("etag")), (304, 0, Some(tag.clone())));
    let x = whole(r.file, "GET", p.clone(), "b", vec![("If-None-Match", tag.clone())], vec![]).await;
    assert_eq!((x.st, x.code()), (403, 3013), "S-sym-IMPL-CHAT-FILE-GUARD-8① — not bound yet, so b may not have it: no 304");
    let same = whole(r.file, "GET", p.clone(), "a", vec![("Range", "bytes=2-4".into()), ("If-Range", tag)], vec![]).await;
    assert_eq!((same.st, same.body.as_slice()), (206, &b"234"[..]));
    let other = whole(r.file, "GET", p, "a", vec![("Range", "bytes=2-4".into()), ("If-Range", "\"old\"".into())], vec![]).await;
    assert_eq!((other.st, other.body.len()), (200, 10), "a different tag gets the whole file");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test]
async fn the_engine_gives_up_waiting_skips_left_jobs_and_lives_through_a_panic() {
    let e = Engine::start("l1-eng", 1, 8, Duration::from_millis(200), 0).expect("engine");
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let e2 = e.clone();
    let stuck = tokio::spawn(async move { e2.run(move || rx.recv().is_ok()).await });
    tokio::time::sleep(Duration::from_millis(20)).await;
    let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let r2 = ran.clone();
    assert_eq!(e.run(move || r2.store(true, std::sync::atomic::Ordering::SeqCst)).await, Err(Fault::Busy), "the caller leaves when its time is over");
    assert_eq!(stuck.await.expect("join"), Err(Fault::Busy));
    tx.send(()).expect("free");
    assert_eq!(e.run(|| 7).await, Ok(7));
    assert!(!ran.load(std::sync::atomic::Ordering::SeqCst), "a job whose caller left is skipped");
    assert!(e.run(|| -> u8 { panic!("l1") }).await.is_err());
    assert_eq!(e.run(|| std::thread::current().name().map(str::to_string)).await, Ok(Some("l1-eng-0".into())), "the thread goes on after a panic");
}

#[tokio::test]
async fn old_half_received_files_are_swept_and_new_ones_stay() {
    let r = rig("parts", Knobs::default(), false).await;
    let part = r.dir.join("files").join(".part");
    for n in ["old", "new"] {
        std::fs::write(part.join(n), b"x").expect("part");
    }
    let f = std::fs::File::options().write(true).open(part.join("old")).expect("old");
    f.set_modified(std::time::SystemTime::now() - Duration::from_secs(25 * 3_600)).expect("mtime");
    r.files.sweep_once(common::now_ms()).await.expect("sweep");
    assert_eq!((part.join("old").exists(), part.join("new").exists()), (false, true), "S-sym-IMPL-CHAT-FILE-SWEEP-1② — leftovers of a dead hub go after a day · one being received stays");
    let h = Held::open(&r.plane.disk, None, &part.join("new")).await.expect("open");
    assert_eq!(h.len, 1);
    let _ = r.hub.ses.plane().expect("plane");
    let _ = std::fs::remove_dir_all(&r.dir);
}

fn base(r: &Rig) -> PathBuf {
    r.dir.join("files")
}

fn section(r: &Rig) -> FileSection {
    FileSection { driver: FileDriver::Local, base: base(r).display().to_string(), endpoint: None, region: None, max_bytes: None, max_uploads: None, max_downloads: None, listen: None, rec_keep_days: None }
}

fn encoded(img: &image::DynamicImage, f: image::ImageFormat) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, f).expect("encode");
    out.into_inner()
}

fn plain(w: u32, h: u32) -> image::DynamicImage {
    image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 251) as u8, (y % 241) as u8, 7])))
}

async fn put_only(r: &Rig, user: &'static str, bytes: &[u8]) -> String {
    let id = create(r.file, user, bytes.len()).await;
    assert_eq!(whole(r.file, "PUT", format!("/files/{id}"), user, vec![], bytes.to_vec()).await.st, 204);
    id
}

async fn finish(r: &Rig, user: &'static str, id: &str) -> (u16, Value) {
    let g = whole(r.file, "POST", format!("/files/{id}/done"), user, vec![], vec![]).await;
    (g.st, serde_json::from_slice(&g.body).unwrap_or(Value::Null))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_store_that_is_not_there_is_503_and_opens_by_itself() {
    let r = rig("store", Knobs::default(), false).await;
    let id = upload(r.file, "a", b"hello").await;
    let p = format!("/files/{id}");
    let local = r.files.local().expect("local");
    let mark = std::fs::read_to_string(base(&r).join(MARK)).expect("S-sym-IMPL-CHAT-FILE-DRIVER-1 the first start writes the store's name");
    assert_eq!(r.chat.store.file_store(None).expect("db"), Some(mark.trim().to_string()), "정:IMPL-CHAT-FILE-DRIVER — the chat store knows it too");

    std::fs::rename(base(&r), r.dir.join("unplugged")).expect("unmount");
    std::fs::create_dir(base(&r)).expect("the bare mount point");
    let g = whole(r.file, "GET", p.clone(), "a", vec![], vec![]).await;
    assert_eq!((g.st, g.header("retry-after").is_some()), (503, true), "S-sym-IMPL-CHAT-FILE-DRIVER-1① — a file on an unplugged mount is not 「no such file」");
    assert_eq!(whole(r.file, "POST", "/files".into(), "a", vec![], b"{\"space_id\":\"S\",\"name\":\"n\",\"size\":1,\"mime\":\"x\"}".to_vec()).await.st, 503);
    let row = create_row(&r, "a", 3);
    assert_eq!(whole(r.file, "PUT", format!("/files/{row}"), "a", vec![], b"abc".to_vec()).await.st, 503);
    r.files.watch_once().await;
    assert!(local.why().is_some_and(|w| w.contains(mark.trim())), "the log says what to do: {:?}", local.why());
    let _ = r.files.sweep_once(common::now_ms() + 3 * 86_400_000).await;
    assert!(r.chat.store.file_row(&id).expect("row").is_some(), "S-sym-IMPL-CHAT-FILE-DRIVER-1② — the sweep does not forget a row whose bytes it cannot see");
    assert_eq!(std::fs::read_dir(base(&r)).expect("bare").count(), 0, "S-sym-IMPL-CHAT-FILE-DRIVER-1③ — nothing is written into the bare folder");
    let live = go({ let at = r.main; move || { let mut s = std::net::TcpStream::connect(at).expect("connect"); s.write_all(b"GET /healthz/live HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").expect("ask"); answer(s).st } }).await;
    assert_eq!(live, 200, "S-sym-IMPL-CHAT-FILE-DRIVER-2① the hub itself is up");

    std::fs::remove_dir(base(&r)).expect("bare");
    std::fs::rename(r.dir.join("unplugged"), base(&r)).expect("mount");
    r.files.watch_once().await;
    let row = r.chat.store.file_row(&id).expect("row").expect("still there");
    assert!(local.why().is_none() && local.path(&row.id, Variant::Original).is_file());
    let id = upload(r.file, "a", b"back").await;
    assert_eq!(whole(r.file, "GET", format!("/files/{id}"), "a", vec![], vec![]).await.body, b"back", "S-sym-IMPL-CHAT-FILE-DRIVER-2② — it opens again by itself");
    let _ = std::fs::remove_dir_all(&r.dir);
}

fn create_row(r: &Rig, user: &str, size: u64) -> String {
    use oxhubd::chat::store::{FileRow, FileState, Origin, new_file_id};
    let now = common::now_ms();
    let row = FileRow { id: new_file_id(), space_id: "S".into(), uploader: user.into(), origin: Origin::Attach, name: "n".into(), mime: "x".into(), size, state: FileState::Created, w: None, h: None, thumb: false, msg_id: None, created_t: now, expires_at: now + 86_400_000 };
    r.chat.store.file_create(&row, true).expect("row");
    row.id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_a_foreign_and_a_read_only_store_stay_closed() {
    use std::os::unix::fs::PermissionsExt;
    let r = rig("closed", Knobs::default(), false).await;
    let name = std::fs::read_to_string(base(&r).join(MARK)).expect("mark");
    std::fs::rename(base(&r), r.dir.join("gone")).expect("away");
    let f = Files::open(&section(&r), r.chat.store.clone(), r.plane.clone()).expect("정:IMPL-CFG-SYSTEM-FILE — a store that is away is no boot failure");
    f.watch_once().await;
    let why = || f.local().expect("local").why().unwrap_or_default();
    assert!(why().contains("does not exist") && !base(&r).exists(), "S-sym-IMPL-CHAT-FILE-DRIVER-1③ — the base is not made: {}", why());
    std::fs::create_dir(base(&r)).expect("other");
    std::fs::write(base(&r).join(MARK), "ffffffffffffffffffffffffffffffff\n").expect("mark");
    f.watch_once().await;
    assert!(why().contains("mount the right store"), "{}", why());
    std::fs::write(base(&r).join(MARK), &name).expect("mark");
    std::fs::set_permissions(base(&r), std::fs::Permissions::from_mode(0o500)).expect("ro");
    f.watch_once().await;
    assert!(why().contains("not writable"), "{}", why());
    std::fs::set_permissions(base(&r), std::fs::Permissions::from_mode(0o755)).expect("rw");
    f.watch_once().await;
    assert_eq!(why(), "");
    let twin = Files::open(&section(&r), r.chat.store.clone(), r.plane.clone()).expect("twin");
    twin.watch_once().await;
    assert!(twin.local().expect("local").why().is_none(), "a second gateway on the same store opens it");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_store_that_hangs_costs_one_disk_thread_not_all() {
    let r = rig("hang", Knobs { disk_threads: 3, ..Default::default() }, false).await;
    let m = base(&r).join(MARK);
    std::fs::rename(&m, r.dir.join("mark")).expect("away");
    assert!(std::process::Command::new("mkfifo").arg(&m).status().expect("mkfifo").success());
    let fifo = Frozen(m.clone());
    r.files.watch_once().await;
    assert!(r.files.local().expect("local").why().is_some_and(|w| w.contains("does not answer")));
    let t = Instant::now();
    for _ in 0..6 {
        r.files.watch_once().await;
    }
    assert!(t.elapsed() < Duration::from_secs(1), "no second look while the first is stuck");
    assert_eq!(r.plane.disk.run(|| 1).await, Ok(1), "the other disk threads are free");
    let t = Instant::now();
    let g = whole(r.file, "GET", format!("/files/{}", "0".repeat(32)), "a", vec![], vec![]).await;
    assert!(g.st == 404 && t.elapsed() < Duration::from_secs(1));
    assert_eq!(whole(r.file, "POST", "/files".into(), "a", vec![], b"{\"space_id\":\"S\",\"name\":\"n\",\"size\":1,\"mime\":\"x\"}".to_vec()).await.st, 503, "requests are answered at once, not after a timeout");
    drop(fifo);
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_token_is_looked_at_before_the_body() {
    let r = rig("tok", Knobs { stall: Duration::from_millis(700), ..Default::default() }, true).await;
    let id = create(r.file, "a", 10).await;
    for (m, p) in [("POST", "/files".to_string()), ("PUT", format!("/files/{id}")), ("PUT", format!("/files/{id}/poster"))] {
        let at = r.file;
        let line = format!("{m} /media{p} HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\n\r\n");
        let t = Instant::now();
        let g = go(move || { let mut s = std::net::TcpStream::connect(at).expect("connect"); s.write_all(line.as_bytes()).expect("ask"); answer(s) }).await;
        assert!(g.st == 401 && t.elapsed() < Duration::from_millis(500), "S-sym-IMPL-CHAT-FILE-GUARD-10① — {m} {p}: refused at once and closed, not held for its body ({} after {:?})", g.st, t.elapsed());
    }
    let s = ask(r.file, "POST", "/files", "a", &[], Some(100));
    let t = Instant::now();
    let g = go(move || answer(s)).await;
    assert!(g.st == 400 && t.elapsed() < Duration::from_secs(3), "a body that does not come has an end too ({} after {:?})", g.st, t.elapsed());
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_trickled_upload_does_not_hold_its_slot() {
    let k = Knobs { uploads: 2, user_uploads: 2, stall: Duration::from_millis(800), wait: Duration::from_secs(5), ..Default::default() };
    let r = rig("trickle", k, true).await;
    let mut held = Vec::new();
    for _ in 0..2 {
        let id = create(r.file, "a", 1_000_000).await;
        held.push(ask(r.file, "PUT", &format!("/files/{id}"), "a", &[], Some(1_000_000)));
    }
    until("both slots taken", 5, || r.plane.up.free() == 0).await;
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let s2 = stop.clone();
    std::thread::spawn(move || {
        while !s2.load(std::sync::atomic::Ordering::Relaxed) {
            for s in &mut held {
                let _ = s.write_all(b"x");
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    });
    let id = create(r.file, "b", 5).await;
    let g = whole(r.file, "PUT", format!("/files/{id}"), "b", vec![], b"hello".to_vec()).await;
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(g.st, 204, "S-sym-IMPL-CHAT-FILE-GUARD-5① — one byte now and then does not keep a slot");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_poster_keeps_the_same_rules_as_bytes() {
    let r = rig("poster", Knobs { uploads: 1, user_uploads: 1, stall: Duration::from_millis(1_200), wait: Duration::from_millis(600), ..Default::default() }, true).await;
    let mut pic = encoded(&plain(600, 400), image::ImageFormat::Png);
    pic.resize(1_200_000, 0);
    let id = put_only(&r, "a", b"vid").await;
    let (at, path, p2) = (r.file, format!("/files/{id}/poster"), pic.clone());
    let slow = tokio::spawn(go(move || {
        let mut s = ask(at, "PUT", &path, "a", &[], Some(p2.len()));
        for c in p2.chunks(40_000) {
            if s.write_all(c).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(90));
        }
        answer(s).st
    }));
    until("the poster holds an upload slot", 5, || r.plane.up.free() == 0).await;
    let id2 = create(r.file, "b", 5).await;
    assert_eq!(whole(r.file, "PUT", format!("/files/{id2}"), "b", vec![], b"hello".to_vec()).await.st, 503, "정:IMPL-CHAT-FILE-GUARD — a poster counts as an upload");
    assert_eq!(slow.await.expect("join"), 204, "a poster that keeps moving is not cut, though it takes longer than the limit in all");
    let mut over = encoded(&plain(60, 40), image::ImageFormat::Png);
    over.resize(2 * 1024 * 1024 + 1, 0);
    let g = whole(r.file, "PUT", format!("/files/{id}/poster"), "a", vec![], over.clone()).await;
    assert_eq!((g.st, g.code()), (400, 1002), "연:RULE-CHAT-FILE-POSTER — over 2 MiB");
    over.truncate(2 * 1024 * 1024);
    assert_eq!(whole(r.file, "PUT", format!("/files/{id}/poster"), "a", vec![], over).await.st, 204, "2 MiB itself is fine");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_swept_while_it_is_received_leaves_no_bytes() {
    let r = rig("swept", Knobs::default(), true).await;
    let id = create(r.file, "a", 600_000).await;
    let mut s = ask(r.file, "PUT", &format!("/files/{id}"), "a", &[], Some(600_000));
    s.write_all(&vec![1u8; 300_000]).expect("half");
    let part = base(&r).join(".part");
    until("half received", 5, || std::fs::read_dir(&part).expect("parts").count() == 1).await;
    assert_eq!(r.files.sweep_once(common::now_ms() + 25 * 3_600_000).await.map_err(|c| c.num()), Ok((1, 1)), "stand check — the row went");
    s.write_all(&vec![1u8; 300_000]).expect("rest");
    let g = go(move || answer(s)).await;
    assert_eq!((g.st, g.code()), (404, 3019), "S-sym-IMPL-CHAT-FILE-DRIVER-4① — the bytes have no row any more");
    assert!(!r.files.local().expect("local").dir(&id).exists(), "S-sym-IMPL-CHAT-FILE-DRIVER-4② — and are not left behind");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_cannot_be_read_now_is_neither_missing_nor_no_picture() {
    use std::os::unix::fs::PermissionsExt;
    let r = rig("unread", Knobs::default(), true).await;
    let mode = |id: &str, m: u32| std::fs::set_permissions(r.files.local().expect("local").path(id, Variant::Original), std::fs::Permissions::from_mode(m)).expect("mode");
    let id = upload(r.file, "a", b"hello").await;
    mode(&id, 0);
    assert_eq!(whole(r.file, "GET", format!("/files/{id}"), "a", vec![], vec![]).await.st, 503, "S-sym-IMPL-CHAT-FILE-GUARD-11① — not 3019");
    mode(&id, 0o644);
    assert_eq!(whole(r.file, "GET", format!("/files/{id}"), "a", vec![], vec![]).await.st, 200);
    let id = put_only(&r, "a", &encoded(&plain(300, 200), image::ImageFormat::Png)).await;
    mode(&id, 0);
    assert_eq!(finish(&r, "a", &id).await.0, 503, "S-sym-IMPL-CHAT-FILE-GUARD-11② — the end is not settled as 「no picture」");
    mode(&id, 0o644);
    let (st, v) = finish(&r, "a", &id).await;
    assert_eq!((st, v["thumb"].as_bool(), v["w"].as_u64()), (200, Some(true), Some(300)), "asked again it is whole: {v}");
    let (d, unreadable) = (r.plane.disk.clone(), r.dir.clone());
    let m = go(move || oxhubd::chat::file::thumb::make(&d, &unreadable, false)).await;
    assert!(m.is_err(), "S-sym-IMPL-CHAT-FILE-GUARD-11② — a read that fails half way is told apart from 「no picture」: {m:?}");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn overlapping_ends_are_one_and_a_file_that_is_no_picture_does_not_stand_in_line() {
    let r = rig("line2", Knobs::default(), true).await;
    let id = put_only(&r, "a", &encoded(&plain(3_000, 3_000), image::ImageFormat::Png)).await;
    let second = put_only(&r, "a", &encoded(&plain(3_000, 3_001), image::ImageFormat::Png)).await;
    let small = put_only(&r, "b", b"OggS-not-a-picture").await;
    let mut calls = Vec::new();
    for _ in 0..24 {
        let (at, i) = (r.file, id.clone());
        calls.push(tokio::spawn(async move { whole(at, "POST", format!("/files/{i}/done"), "a", vec![], vec![]).await.st }));
    }
    until("the picture is being made", 5, || r.plane.thumbs.free() < 2).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(r.plane.thumbs.free() == 1 && r.plane.thumb.waiting() == 0, "S-sym-IMPL-CHAT-FILE-GUARD-9① — 24 calls on one id make one picture");
    let (at, i) = (r.file, second.clone());
    calls.push(tokio::spawn(async move { whole(at, "POST", format!("/files/{i}/done"), "a", vec![], vec![]).await.st }));
    until("both places are taken", 5, || r.plane.thumbs.free() == 0).await;
    let t = Instant::now();
    let (st, v) = finish(&r, "b", &small).await;
    assert!(st == 200 && v["thumb"] == json!(false) && t.elapsed() < Duration::from_millis(1_000), "S-sym-IMPL-CHAT-FILE-GUARD-9② — another user's recording does not wait for a picture ({st} after {:?})", t.elapsed());
    assert_eq!(r.plane.thumbs.free(), 0, "stand check — the pictures are still being made");
    for c in calls {
        assert_eq!(c.await.expect("join"), 200);
    }
    assert!(r.files.doing.is_empty() && r.plane.thumbs.users() == 0, "nothing is left behind");
    let _ = std::fs::remove_dir_all(&r.dir);
}

fn with_orientation(jpeg: &[u8], o: u8) -> Vec<u8> {
    let mut e = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
    e.extend_from_slice(&[o, 0, 0, 0, 0, 0, 0]);
    let mut v = jpeg[..2].to_vec();
    v.extend_from_slice(&[0xff, 0xe1]);
    v.extend_from_slice(&u16::try_from(e.len() + 2).expect("len").to_be_bytes());
    v.extend_from_slice(&e);
    v.extend_from_slice(&jpeg[2..]);
    v
}

fn quarters(w: u32, h: u32) -> image::RgbImage {
    image::RgbImage::from_fn(w, h, |x, y| match (x * 2 < w, y * 2 < h) {
        (true, true) => image::Rgb([230, 20, 20]),
        (false, true) => image::Rgb([20, 200, 20]),
        (true, false) => image::Rgb([20, 20, 230]),
        (false, false) => image::Rgb([230, 230, 20]),
    })
}

fn stored(up: &image::RgbImage, o: u8) -> image::RgbImage {
    let (w, h) = up.dimensions();
    let (row_end, col_end) = (matches!(o, 3 | 4 | 6 | 7), matches!(o, 2 | 3 | 7 | 8));
    let (sw, sh) = if o < 5 { (w, h) } else { (h, w) };
    image::RgbImage::from_fn(sw, sh, |c, r| {
        let (r, c) = (if row_end { sh - 1 - r } else { r }, if col_end { sw - 1 - c } else { c });
        *if o < 5 { up.get_pixel(c, r) } else { up.get_pixel(r, c) }
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pictures_stand_upright_in_all_eight_orientations() {
    let r = rig("exif", Knobs::default(), true).await;
    let mut cases: Vec<(u8, u32, u32)> = (1..=8).map(|o| (o, 200, 320)).collect();
    cases.extend([(5, 2_400, 1_000), (6, 2_400, 1_000), (7, 2_400, 1_000), (8, 2_400, 1_000), (2, 2_400, 1_000)]);
    for (o, w, h) in cases {
        let up = quarters(w, h);
        let j = encoded(&image::DynamicImage::ImageRgb8(stored(&up, o)), image::ImageFormat::Jpeg);
        let id = put_only(&r, "a", &with_orientation(&j, o)).await;
        let (_, v) = finish(&r, "a", &id).await;
        assert_eq!((v["w"].as_u64(), v["h"].as_u64()), (Some(u64::from(w)), Some(u64::from(h))), "연:RULE-CHAT-FILE-THUMB — orientation {o}: the size as it is seen");
        for (what, most) in [("preview", 1_920), ("thumbnail", 120)] {
            let g = whole(r.file, "GET", format!("/files/{id}/{what}"), "a", vec![], vec![]).await;
            let p = image::load_from_memory(&g.body).expect("jpeg").into_rgb8();
            let (pw, ph) = p.dimensions();
            assert!(pw <= most && (f64::from(pw) / f64::from(ph) - f64::from(w) / f64::from(h)).abs() < 0.05, "orientation {o} {what} {pw}x{ph}");
            for (x, y) in [(pw / 4, ph / 4), (pw * 3 / 4, ph / 4), (pw / 4, ph * 3 / 4), (pw * 3 / 4, ph * 3 / 4)] {
                let (got, want) = (p.get_pixel(x, y), up.get_pixel(x * w / pw, y * h / ph));
                assert!(got.0.iter().zip(want.0).all(|(a, b)| a.abs_diff(b) < 40), "연:RULE-CHAT-FILE-THUMB — orientation {o} {what}: {got:?} at {x},{y} should be {want:?}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_picture_file_over_the_limit_is_kept_without_a_thumbnail() {
    let r = rig("bigpic", Knobs::default(), true).await;
    let mut b = encoded(&plain(64, 48), image::ImageFormat::Jpeg);
    b.resize(65 * 1024 * 1024, 0);
    let id = put_only(&r, "a", &b).await;
    let (st, v) = finish(&r, "a", &id).await;
    assert_eq!((st, v["thumb"].as_bool(), v["w"].as_u64()), (200, Some(false), Some(64)), "연:RULE-CHAT-FILE-THUMB — a JPEG over 64 MiB: {v}");
    let mut b = encoded(&plain(64, 48), image::ImageFormat::Png);
    b.resize(65 * 1024 * 1024, 0);
    let id = put_only(&r, "a", &b).await;
    let (st, v) = finish(&r, "a", &id).await;
    assert_eq!((st, v["thumb"].as_bool()), (200, Some(true)), "a PNG is read as it goes — no limit on its file: {v}");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_store_with_little_room_left_takes_no_new_files() {
    let r = rig("room", Knobs::default(), true).await;
    let l = r.files.local().expect("local");
    let out = std::process::Command::new("df").args(["-k", &base(&r).display().to_string()]).output().expect("df");
    let free: u64 = String::from_utf8_lossy(&out.stdout).lines().last().and_then(|l| l.split_whitespace().nth(3).and_then(|v| v.parse::<u64>().ok())).expect("free") * 1024;
    assert_eq!(l.room(1).await, Ok(()));
    assert_eq!(l.room(free.saturating_sub(256 << 20)).await, Err(Fault::Busy), "S-sym-IMPL-CHAT-FILE-DRIVER-5① — under the floor of 512 MiB");
    let held = l.take(free.saturating_sub(256 << 20));
    assert_eq!(l.room(1).await, Err(Fault::Busy), "what is being received counts");
    let g = whole(r.file, "POST", "/files".into(), "a", vec![], b"{\"space_id\":\"S\",\"name\":\"n\",\"size\":1,\"mime\":\"x\"}".to_vec()).await;
    assert_eq!((g.st, g.header("retry-after").is_some()), (503, true));
    let id = create_row(&r, "a", 3);
    assert_eq!(whole(r.file, "PUT", format!("/files/{id}"), "a", vec![], b"abc".to_vec()).await.st, 503, "made before the store filled up");
    drop(held);
    assert_eq!(l.room(1).await, Ok(()));
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_signed_address_does_not_outlive_the_credentials() {
    assert_eq!(s3::life(86_400, None, 1_000_000), 86_400);
    assert_eq!(s3::life(86_400, Some(1_000_000 + 3_600_000), 1_000_000), 3_600, "정:IMPL-CHAT-FILE-DRIVER — a role's credentials end first");
    assert_eq!(s3::life(300, Some(1_000_000 + 3_600_000), 1_000_000), 300);
}

type Body = axum::body::Body;

async fn direct(r: &Rig, path: String, len: usize, body: Body) -> u16 {
    let q = axum::http::Request::builder().method("PUT").uri(format!("/media{path}")).header("authorization", format!("Bearer {}", token("a"))).header("content-length", len.to_string()).body(body).expect("request");
    tower::ServiceExt::oneshot(oxhubd::ops::http::router(r.hub.clone()), q).await.expect("answer").status().as_u16()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_is_worked_on_by_the_file_runtime_even_on_the_main_port() {
    let r = rig("hop", Knobs::default(), false).await;
    let id = create(r.main, "a", 3).await;
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let s2 = seen.clone();
    let body = Body::from_stream(futures_util::stream::once(async move {
        s2.lock().expect("seen").push(std::thread::current().name().unwrap_or("").to_string());
        Ok::<_, std::io::Error>(axum::body::Bytes::from_static(b"abc"))
    }));
    assert_eq!(direct(&r, format!("/files/{id}"), 3, body).await, 204);
    let seen = seen.lock().expect("seen").clone();
    assert!(!seen.is_empty() && seen.iter().all(|n| n.starts_with("oxfile-rt")), "S-sym-IMPL-CHAT-FILE-GUARD-4① — handlers run on the file runtime: {seen:?}");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_takes_no_more_than_two_batches_ahead_of_the_disk() {
    let r = rig("press", Knobs { disk_threads: 1, ..Default::default() }, false).await;
    let n = 64 * 65_536usize;
    let id = create(r.main, "a", n).await;
    let taken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (t2, disk) = (taken.clone(), r.plane.disk.clone());
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let mut gate = Some(rx);
    let body = Body::from_stream(futures_util::stream::iter(0..64).map(move |i| {
        if i == 0
            && let Some(g) = gate.take()
        {
            disk.post(move || {
                let _ = g.recv();
            });
        }
        t2.fetch_add(65_536, std::sync::atomic::Ordering::SeqCst);
        Ok::<_, std::io::Error>(axum::body::Bytes::from(vec![5u8; 65_536]))
    }));
    let path = format!("/files/{id}");
    let watch = async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        let got = taken.load(std::sync::atomic::Ordering::SeqCst);
        tx.send(()).expect("free");
        got
    };
    let (st, got) = tokio::join!(direct(&r, path, n, body), watch);
    assert!((CHUNK..=3 * CHUNK).contains(&got), "S-sym-IMPL-CHAT-FILE-GUARD-7② — while the disk stands still the socket is not read on ({got} bytes taken)");
    assert_eq!(st, 204);
    let _ = std::fs::remove_dir_all(&r.dir);
}
