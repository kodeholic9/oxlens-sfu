// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-BUS-KEYSPACE · 연:RULE-TRN-SESSION-HEADER-SCOPE · 운영:RULE-CTL-ROOM · model: claude-opus-5-5
//! 1층 — 외부 값이 버스 키 조각 · 방 찾기가 되는 길은 hub 의 검사 하나를 지난다: `X-OxLens-Session: *` 는 배포 안 남의 세션에 맞지 않고(토큰 없이 남의 신원 금지) · 운영 방 입구(스냅샷 · reap · destroy)의 금지 문자 `room_id` 는 `3001` 이 아니라 `1002` 다.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request};
use http_body_util::BodyExt;
use oxhubd::bus::{Bus, BusCfg};
use oxhubd::ops::Hub;
use oxhubd::ops::supervisor::{Role, SupCfg, Supervisor, UnitState};
use oxhubd::ses::token::Accounts;
use tower::ServiceExt;

const BASE: &str = "/media";

async fn hub() -> Arc<Hub> {
    let policy = common::policy::Policy::parse("").expect("policy");
    let (bus, _rx) = Bus::open("n1", "e1", 1_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: "kp".into() }).await.expect("bus");
    bus.declare_self().await.expect("self");
    let ses = oxhubd::ses::Ctx::new(policy.clone(), Accounts { keys: Vec::new(), jwt_secret: None }, bus.clone(), 1 << 20);
    let (fatal, _) = tokio::sync::mpsc::unbounded_channel();
    let cfg = SupCfg {
        node: "n1".into(),
        hub_inst: "e1".into(),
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
    sup.mark_state(Role::Bus, UnitState::Running, "l1");
    let sender = common::log::Sender::start(common::log::SenderConfig {
        node: "n1".into(),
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
    let hook = Arc::new(oxhubd::hook::Hook::new("e1", Vec::new(), 100));
    Arc::new(Hub {
        node: "n1".into(),
        inst: "e1".into(),
        build: "l1".into(),
        base_path: BASE.into(),
        policy,
        ses,
        bus,
        sup,
        sender,
        namespace: "kp".into(),
        shutdown,
        log_files: None,
        data_root: None,
        bot_account: None,
        hook,
    })
}

async fn call(app: &axum::Router, method: Method, path: &str, sid: Option<&str>) -> (u16, serde_json::Value) {
    let mut b = Request::builder().method(method).uri(path);
    if let Some(s) = sid {
        b = b.header("x-oxlens-session", s);
    }
    let mut req = b.body(Body::empty()).expect("request");
    req.extensions_mut().insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))));
    let res = tokio::time::timeout(Duration::from_secs(5), app.clone().oneshot(req)).await.expect("hub 가 5초 안에 답한다").expect("router");
    let status = res.status().as_u16();
    let bytes = res.into_body().collect().await.map(|b| b.to_bytes()).unwrap_or_default();
    (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wildcard_session_header_is_nobody_not_someone_else() {
    let h = hub().await;
    h.bus.declare_sess("alice", "5f3c9a0e7d1b4c2a").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let app = oxhubd::ops::http::router(h.clone());
    let (st, _) = call(&app, Method::GET, &format!("{BASE}/rooms"), Some("5f3c9a0e7d1b4c2a")).await;
    assert_eq!(st, 200, "positive control — alice's own session id reaches the room list without a token");
    for wild in ["*", "**"] {
        let (st, body) = call(&app, Method::GET, &format!("{BASE}/rooms"), Some(wild)).await;
        assert_ne!(st, 200, "정:RULE-BUS-KEYSPACE X-OxLens-Session {wild:?} must not authenticate as someone else's session");
        assert_eq!(body["code"], 2008, "정:RULE-BUS-KEYSPACE {wild:?} is no session — SESSION_NOT_FOUND ({body})");
    }
    h.bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ops_room_entries_refuse_a_forbidden_room_id_as_1002_not_3001() {
    let h = hub().await;
    let app = oxhubd::ops::http::router(h.clone());
    let (_, plain) = call(&app, Method::GET, "/admin/rooms/nope/snapshot", None).await;
    assert_eq!(plain["code"], 3001, "positive control — a well-formed unknown room is ROOM_NOT_FOUND");
    for (m, p) in [
        (Method::GET, "/admin/rooms/a*b/snapshot"),
        (Method::POST, "/admin/rooms/a*b/reap/u1"),
        (Method::POST, "/admin/rooms/a$b/destroy?if_version=e1:1"),
    ] {
        let (st, body) = call(&app, m.clone(), p, None).await;
        assert_eq!((st, body["code"].clone()), (400, serde_json::json!(1002)), "정:RULE-BUS-KEYSPACE {m} {p} — a forbidden room_id is INVALID_PAYLOAD at every hub entry ({body})");
    }
    h.bus.close().await;
}
