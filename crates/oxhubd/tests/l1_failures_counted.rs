// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-SES-DATA · 정:IMPL-ERR-ISSUERS · 정:RULE-BUS-REQUEST · 정:RULE-BUS-PLACEMENT · 정:IMPL-BUS-FAULTS · 정:RULE-BUS-EVENTS · 운영:RULE-FMT-NO-INVENT · 운영:RULE-READ-USER-PROBE · 운영:RULE-CTL-CUT · 운영:RULE-READ-BOT-DIAG · model: claude-opus-5-5
//! 1층 동작 — 실패를 삼키지 않는다: 버스 조회 실패는 「없음」이 아니라 셈 · 실패 응답이다 · HTTP 실패도 코드별로 센다 · 종료 중 `BIND` 는 받지 않는다 · 방 중복은 드러나고 산 쪽 라우팅을 지킨다 · 모르는 op 통지는 사건마다 한 번 센다 · 봇 진단 파일은 글자가 깨져도 · 기간을 걸어도 그대로 넘긴다 · 못 읽는 인증서 항목은 건너뛰지 않는다(context 202612/20261210c 수리 M2 — U1-5 · U1-14 · U6-5 · U6-8 · U6-15 · U7-17 · U8-9 · U8-10).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request};
use common::system::ApiKey;
use oxhubd::bus::view::{TokenEv, View};
use oxhubd::bus::{Bus, BusCfg};
use oxhubd::ops::Hub;
use oxhubd::ops::supervisor::{SupCfg, Supervisor};
use oxhubd::ses::conn::{Conn, Held, Out};
use oxhubd::ses::token::Accounts;
use oxhubd::ses::{Ctx, bind};
use oxsig::Code;
use oxsig::msg::TokenReq;
use oxsig::op::Op;
use serde_json::json;
use tokio::sync::{Notify, mpsc};
use tower::ServiceExt;

fn key() -> ApiKey {
    ApiKey { key: "k".into(), secret: "s".into(), name: None, participant_types: vec![0], hidden_allowed: false, ops_allowed: false, hook_allowed: false, subscribe: None, facts: None }
}

fn accounts() -> Accounts {
    Accounts { keys: vec![key()], jwt_secret: None }
}

fn token(user: &str) -> String {
    accounts()
        .issue(&TokenReq { api_key: "k".into(), api_secret: "s".into(), user_id: user.into(), participant_type: None, hidden: None, metadata: None, permission: None }, 60, 2048)
        .expect("token")
        .token
}

fn conn(id: u64) -> (Conn, mpsc::Receiver<Out>) {
    let (tx, rx) = mpsc::channel(256);
    (Conn { id, tx, over: Arc::new(Notify::new()), held: Held::new(1 << 20) }, rx)
}

async fn bus(node: &str, ns: &str, connect: Vec<String>) -> Arc<Bus> {
    bus_at(node, ns, "127.0.0.1:0", connect).await
}

async fn bus_at(node: &str, ns: &str, listen: &str, connect: Vec<String>) -> Arc<Bus> {
    let (b, _rx) = Bus::open(node, &format!("{node}-e"), 30_000, BusCfg { listen: vec![listen.into()], advertise: vec![], connect, namespace: ns.into() }).await.expect("bus");
    b.declare_self().await.expect("self");
    b
}

fn hub_of(b: Arc<Bus>, data_root: Option<std::path::PathBuf>) -> Arc<Hub> {
    let policy = common::policy::Policy::parse("").expect("policy");
    let ses = Ctx::new(policy.clone(), accounts(), b.clone(), 1 << 20);
    let (fatal, _) = tokio::sync::mpsc::unbounded_channel();
    let cfg = SupCfg {
        node: b.node.clone(),
        hub_inst: b.inst.clone(),
        build_label: None,
        backoff_ms: vec![100],
        intensity_max: 5,
        intensity_window: Duration::from_secs(60),
        hello_timeout: Duration::from_secs(1),
        extra_args: Vec::new(),
        sfu_args: Vec::new(),
        launch: Vec::new(),
    };
    let sup = Supervisor::new(&[], cfg, fatal);
    let sender = common::log::Sender::start(common::log::SenderConfig {
        node: b.node.clone(),
        proc_name: "oxhubd",
        epoch: None,
        sink: common::log::Sink::Stdout,
        log_dir: None,
        line_max: 2_047,
        queue_max: 64,
        spool_max: 0,
        level: common::policy::LoggingLevel::Warn,
    });
    let (shutdown, _) = tokio::sync::mpsc::unbounded_channel();
    let hook = Arc::new(oxhubd::hook::Hook::new(&b.inst, Vec::new(), 100));
    Arc::new(Hub {
        node: b.node.clone(),
        inst: b.inst.clone(),
        build: "l1".into(),
        base_path: String::new(),
        policy,
        ses,
        bus: b.clone(),
        sup,
        sender,
        namespace: "m2".into(),
        shutdown,
        log_files: None,
        data_root,
        bot_account: None,
        hook,
    })
}

async fn until(ms: u64, mut f: impl AsyncFnMut() -> bool) -> bool {
    let end = tokio::time::Instant::now() + Duration::from_millis(ms);
    while tokio::time::Instant::now() < end {
        if f().await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bind_whose_eviction_lookup_fails_counts_it() {
    let b = bus("n1", "m2evict", Vec::new()).await;
    let ctx = Ctx::new(common::policy::Policy::default(), accounts(), b.clone(), 1 << 20);
    b.close().await;
    let (c, _rx) = conn(1);
    let body = serde_json::to_vec(&json!({ "token": token("ev-u") })).expect("body");
    let s = tokio::time::timeout(Duration::from_secs(10), bind(&ctx, &c, Op::Bind.as_u16(), 1, 0, &body)).await.expect("bind answers");
    assert!(s.is_some(), "stand check — the session is issued on this hub");
    assert_eq!(
        ctx.counters.session_end_fail.load(Ordering::Relaxed),
        1,
        "정:IMPL-SES-DATA 「세션을 끝내거나 넘기는 요청의 실패는 삼키지 않는다」 — the token lookup for the eviction on other nodes failed, so it is counted (session_end_fail), not read as 「no other session」"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bind_while_the_hub_shuts_down_is_left_with_server_shutdown() {
    let b = bus("n1", "m2down", Vec::new()).await;
    let ctx = Ctx::new(common::policy::Policy::default(), accounts(), b.clone(), 1 << 20);
    oxhubd::ses::shutdown_all(&ctx);
    let (c, mut rx) = conn(1);
    let body = serde_json::to_vec(&json!({ "token": token("sd-u") })).expect("body");
    let s = bind(&ctx, &c, Op::Bind.as_u16(), 1, 0, &body).await;
    let mut left = None;
    while let Ok(o) = rx.try_recv() {
        if let Out::Leave { code, .. } = o {
            left = Some(code.num());
        }
    }
    assert!(s.is_none() && ctx.sessions().is_empty(), "정:IMPL-ERR-ISSUERS — no new session is issued while the hub shuts down");
    assert_eq!(left, Some(Code::ServerShutdown.num()), "정:IMPL-ERR-ISSUERS — the socket is told SERVER_SHUTDOWN like every bound one");
    b.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_http_failure_is_counted_by_its_code() {
    let h = hub_of(bus("n1", "m2http", Vec::new()).await, None);
    let app = oxhubd::ops::http::router(h.clone());
    let req = Request::builder().method(Method::GET).uri("/rooms").body(Body::empty()).expect("request");
    let res = tokio::time::timeout(Duration::from_secs(5), app.oneshot(req)).await.expect("answers").expect("router");
    assert_eq!(res.status().as_u16(), 401, "stand check — no credentials");
    let n = h.ses.counters.codes.lock().map(|g| g.get(&Code::TokenInvalid.num()).copied().unwrap_or(0)).unwrap_or(0);
    assert_eq!(n, 1, "정:IMPL-ERR-ISSUERS 「코드별 계수기를 둔다」 — an HTTP failure answer is counted by its code like a WS one");
    h.bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn probe_and_cut_do_not_answer_not_connected_when_the_other_node_did_not_answer() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").expect("port").local_addr().expect("addr").port();
    let at = format!("tcp/127.0.0.1:{port}");
    let b1 = bus_at("n1", "m2cut", &at, Vec::new()).await;
    let b2 = bus("n2", "m2cut", vec![at]).await;
    b2.declare_sess("pc-u", "5f3c9a0e7d1b4c2b").await;
    let h = hub_of(b1.clone(), None);
    let p = oxhubd::bus::key_piece("user_id", "pc-u").expect("piece");
    let seen = until(5_000, async || {
        b1.view.lock().map(|v| v.node_live("n2")).unwrap_or(false) && b1.sessions_of_user(p).await.is_ok_and(|v| v.iter().any(|(n, _)| n == "n2"))
    })
    .await;
    assert!(seen, "stand check — n1 sees n2 live and the user's session token on n2");
    let probe = oxhubd::ops::admin::probe(&h, "pc-u").await;
    let cut = oxhubd::ops::admin::cut(&h, "pc-u").await;
    for (what, r) in [("probe", &probe), ("cut", &cut)] {
        let code = r.as_ref().err().map(|f| f.code);
        assert!(
            code.is_some() && code != Some(Code::SessionNotFound.num()),
            "운영:RULE-FMT-NO-INVENT 정:RULE-BUS-REQUEST — {what}: the node holding the session did not answer, so it is not 「미접속」(404 is for 「no token」 only): {r:?}"
        );
    }
    b2.close().await;
    b1.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn user_media_follows_the_session_to_the_hub_it_is_on() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").expect("port").local_addr().expect("addr").port();
    let at = format!("tcp/127.0.0.1:{port}");
    let b1 = bus_at("n1", "c8media", &at, Vec::new()).await;
    let (b2, rx2) = Bus::open("n2", "n2-e", 30_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![at], namespace: "c8media".into() }).await.expect("bus");
    b2.declare_self().await.expect("self");
    let (h1, h2) = (hub_of(b1.clone(), None), hub_of(b2.clone(), None));
    tokio::spawn(oxhubd::ops::dispatch(h2.clone(), rx2));
    let (c, _rx) = conn(1);
    let body = serde_json::to_vec(&json!({ "token": token("um-u") })).expect("body");
    let s = bind(&h2.ses, &c, Op::Bind.as_u16(), 1, 0, &body).await.expect("stand check — a session on n2");
    s.st.lock().expect("st").epochs.insert("n2".into(), "ep-n2".into());
    let p = oxhubd::bus::key_piece("user_id", "um-u").expect("piece");
    let seen = until(5_000, async || {
        b1.view.lock().map(|v| v.node_live("n2")).unwrap_or(false) && b1.sessions_of_user(p).await.is_ok_and(|v| v.iter().any(|(n, _)| n == "n2"))
    })
    .await;
    assert!(seen, "stand check — n1 sees n2 live and the user's session token on n2");
    let got = oxhubd::ops::admin::user_media(&h1, "um-u").await;
    assert_eq!(
        got.as_ref().ok().map(|v| v["links"].clone()),
        Some(json!([{ "sfu_id": "ep-n2", "error": Code::SfuUnavailable.num() }])),
        "운영:RULE-READ-USER-MEDIA 「그 사용자가 붙은 미디어 서버마다」 · 정:RULE-BUS-REQUEST 세션 귀속 op — a hub without the session follows the sess token to the hub it is on (that hub's media server did not answer, so its place carries the error): {got:?}"
    );
    b2.close().await;
    b1.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_media_server_that_did_not_answer_the_user_list_leaves_an_error_in_its_place() {
    let h = hub_of(bus("n1", "m2users", Vec::new()).await, None);
    let (c, _rx) = conn(1);
    let body = serde_json::to_vec(&json!({ "token": token("ul-u") })).expect("body");
    let s = bind(&h.ses, &c, Op::Bind.as_u16(), 1, 0, &body).await.expect("stand check — a session");
    s.st.lock().expect("st").epochs.insert("n1".into(), "ep-gone".into());
    let v = oxhubd::ops::admin::users(&h).await;
    let links = v["users"][0]["links"].clone();
    assert_eq!(
        links,
        json!([{ "sfu_id": "ep-gone", "error": Code::SfuUnavailable.num() }]),
        "운영:RULE-FMT-NO-INVENT 「못 닿은 곳은 그 자리에 error」 — the media server of that session did not answer; an empty list reads as 「no link」"
    );
    h.bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_duplicate_room_shows_and_keeps_the_surviving_holder() {
    let rp = |n: &str| TokenEv::RoomPut { room: "r1".into(), node: n.into(), inst: format!("{n}-e") };
    let mut v = View::new("a", "a-h", 30_000);
    v.on_token(TokenEv::NodePut { node: "b".into(), inst: "b-h".into() }, 0);
    v.on_token(TokenEv::NodePut { node: "c".into(), inst: "c-h".into() }, 0);
    v.on_token(rp("b"), 0);
    v.on_token(rp("c"), 10);
    assert_eq!(v.duplicates, 1, "stand check — the duplicate is detected");
    v.on_token(TokenEv::RoomDel { room: "r1".into(), node: "c".into(), inst: "c-e".into() }, 20);
    let s = v.settle(5_000);
    assert!(s.dropped_rooms.is_empty(), "정:IMPL-BUS-FAULTS — the later holder left but b still holds the room: {:?}", s.dropped_rooms);
    assert_eq!(v.room_node("r1").map(|l| l.node.as_str()), Some("b"), "정:RULE-BUS-PLACEMENT — routing falls back to the holder whose token is alive (no ROOM_NOT_FOUND for a live room)");
    let h = hub_of(bus("n1", "m2dup", Vec::new()).await, None);
    if let Ok(mut g) = h.bus.view.lock() {
        g.on_token(TokenEv::NodePut { node: "b".into(), inst: "b-h".into() }, 0);
        g.on_token(rp("b"), 0);
        g.on_token(rp("n1"), 1);
    }
    let bv = oxhubd::ops::admin::bus_view(&h, None).await.expect("bus view");
    assert_eq!(bv.get("duplicates").and_then(|x| x.as_u64()), Some(1), "정:RULE-BUS-PLACEMENT 「탐지 · 계수 · 경보」 — the count is read on /admin/bus: {bv}");
    h.bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unknown_op_notice_is_counted_once_per_event() {
    let b = bus("n1", "m2op", Vec::new()).await;
    let ctx = Ctx::new(common::policy::Policy::default(), accounts(), b.clone(), 1 << 20);
    let n = common::envelope::Notice { op: 0x7ff0, body: json!({}), exclude: Vec::new(), room_id: Some("r1".into()), sfu_id: None };
    let m0 = b.malformed.load(Ordering::Relaxed);
    oxhubd::ses::deliver_room(&ctx, "r1", &n);
    assert_eq!(b.malformed.load(Ordering::Relaxed), m0 + 1, "정:RULE-BUS-EVENTS 「못 읽는 것은 버리고 센다」 — once per event, even with no local session in the room");
    b.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bot_diagnostics_file_with_a_cut_last_character_is_still_handed_over() {
    let root = std::env::temp_dir().join(format!("m2-botdiag-{}", std::process::id()));
    let dir = root.join("bot").join("r1");
    std::fs::create_dir_all(&dir).expect("dir");
    let mut raw = br#"{"line":"probe","ts":100}"#.to_vec();
    raw.extend_from_slice(b"\n{\"line\":\"probe\",\"ts\":2");
    raw.extend_from_slice(&[0xed, 0x95]);
    std::fs::write(dir.join("n1.jsonl"), &raw).expect("write");
    let h = hub_of(bus("n1", "m2diag", Vec::new()).await, Some(root.clone()));
    let all = oxhubd::ops::admin::bot_diag(&h, "r1", None, None).await.expect("answer");
    let files = all["files"].as_array().cloned().unwrap_or_default();
    assert_eq!(files.len(), 1, "운영:RULE-READ-BOT-DIAG — a file whose appended last line was cut mid-character is still there, not 「no file」: {all}");
    assert_eq!(files[0]["lines"].as_array().map(|l| l.len()), Some(2), "운영:RULE-READ-BOT-DIAG 「깨진 줄도 고르지 · 고치지 않는다」 — both lines are handed over");
    let (lines, _) = oxhubd::ops::admin::pick_diag_lines("{\"ts\":100}\n{\"ts\":2", Some(50), None, 10);
    assert_eq!(lines.len(), 2, "운영:RULE-READ-BOT-DIAG — a time range does not filter out a line that is not JSON (the tool counts it)");
    let _ = std::fs::remove_dir_all(&root);
    h.bus.close().await;
}

#[test]
fn an_unreadable_certificate_entry_is_not_skipped() {
    let k = rcgen::KeyPair::generate().expect("key");
    let cert = rcgen::CertificateParams::new(vec!["localhost".to_string()]).expect("params").self_signed(&k).expect("self signed");
    let dir = std::env::temp_dir().join(format!("m2-pem-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let good = dir.join("good.pem");
    let bad = dir.join("bad.pem");
    let key = dir.join("key.pem");
    std::fs::write(&good, cert.pem()).expect("write");
    std::fs::write(&bad, format!("{}-----BEGIN CERTIFICATE-----\n!!!!\n-----END CERTIFICATE-----\n", cert.pem())).expect("write");
    std::fs::write(&key, k.serialize_pem()).expect("write");
    let s = |p: &std::path::Path| p.to_string_lossy().to_string();
    assert!(oxhubd::hook::zgate::link::acceptor(&s(&good), &s(&key), &s(&good)).is_ok(), "stand check — a readable certificate file is taken");
    assert!(
        oxhubd::hook::zgate::link::acceptor(&s(&bad), &s(&key), &s(&good)).is_err(),
        "정:RULE-OPS-OBSERVE — an entry of the certificate file that does not read fails the load; skipping it leaves a gate that is not what the file says"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
