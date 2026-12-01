// author: kodeholic (powered by Claude)
// spec: v1.14 · 운영:RULE-AUTH-THREE · 정:IMPL-CFG-SYSTEM-FILE · 연:RULE-TRN-ENDPOINTS · 정:IMPL-SES-TOKEN-ISSUE · model: claude-opus-5-5
//! 1층 — 운영 경로는 hub 의 루트에만 있다: `base_path`(`/media`)가 있는 hub 의 라우터에 loopback 요청을 넣어 `{base}/admin/*` · `{base}/healthz/*` 가 라우트 없음(404 · 빈 본문)이고,
//! 루트 `/admin/*` · `/healthz/*` 와 `{base}` 밑 클라 경로는 라우트가 있음(404 아님) · `{base}` 밑 그 밖의 경로(`/rec_unit/session_token`)는 404 임을 본다 — 접두를 통째 넘기는 리버스 프록시가 운영 API 를 밖에 열지 않게.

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
    let (bus, _rx) = Bus::open("n1", "e1", 1_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: "ro".into() }).await.expect("bus");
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
        namespace: "ro".into(),
        shutdown,
        log_files: None,
        data_root: None,
        bot_account: None,
        hook,
    })
}

async fn call(app: &axum::Router, method: Method, path: &str) -> (u16, usize) {
    let mut req = Request::builder().method(method).uri(path).body(Body::empty()).expect("request");
    req.extensions_mut().insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))));
    let res = tokio::time::timeout(Duration::from_secs(5), app.clone().oneshot(req)).await.expect("hub 가 5초 안에 답한다").expect("router");
    let status = res.status().as_u16();
    let body = res.into_body().collect().await.map(|b| b.to_bytes().len()).unwrap_or(0);
    (status, body)
}

const OPS_GET: [&str; 10] = [
    "/healthz/live",
    "/healthz/ready",
    "/admin/sfus",
    "/admin/rooms",
    "/admin/users",
    "/admin/snapshot",
    "/admin/drops",
    "/admin/transit",
    "/admin/bus",
    "/admin/supervisor/status",
];

const OPS_ALL: [&str; 13] = [
    "/admin/history",
    "/admin/rooms/r1/snapshot",
    "/admin/sfus/e1/rooms",
    "/admin/users/u1/media",
    "/admin/users/u1/probe",
    "/admin/users/u1/cut",
    "/admin/rooms/r1/reap/u1",
    "/admin/rooms/r1/destroy",
    "/admin/supervisor/load/e1",
    "/admin/supervisor/stop/e1",
    "/admin/supervisor/kill/e1",
    "/admin/supervisor/shutdown",
    "/admin/log-level",
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ops_paths_live_only_at_the_root_not_under_the_client_base() {
    let app = oxhubd::ops::http::router(hub().await);

    let mut under = Vec::new();
    for p in OPS_GET.iter().chain(OPS_ALL.iter()) {
        let (st, len) = call(&app, Method::GET, &format!("{BASE}{p}")).await;
        if (st, len) != (404, 0) {
            under.push(format!("GET {BASE}{p} → {st} (본문 {len}B)"));
        }
    }
    assert!(under.is_empty(), "O-sym-RULE-AUTH-THREE-3① — 운영 경로는 클라 접두 밑에 없다(라우트 없음 404 · 빈 본문):\n{}", under.join("\n"));

    let mut root = Vec::new();
    for p in OPS_GET {
        let (st, _) = call(&app, Method::GET, p).await;
        if st == 404 {
            root.push(format!("GET {p} → 404"));
        }
    }
    assert!(root.is_empty(), "O-sym-RULE-AUTH-THREE-3② — 운영 경로는 루트에 그대로 있다:\n{}", root.join("\n"));

    let client = [
        (Method::GET, "/ws"),
        (Method::POST, "/auth/token"),
        (Method::GET, "/rooms"),
        (Method::GET, "/rooms/r1"),
        (Method::GET, "/rec/s1/f1.ogg"),
    ];
    let mut gone = Vec::new();
    for (m, p) in client {
        let (st, len) = call(&app, m.clone(), &format!("{BASE}{p}")).await;
        if (st, len) == (404, 0) {
            gone.push(format!("{m} {BASE}{p} → 404"));
        }
    }
    assert!(gone.is_empty(), "O-sym-RULE-AUTH-THREE-3③ — 클라 경로는 {{base}} 밑에 있다:\n{}", gone.join("\n"));
    let (st, len) = call(&app, Method::POST, &format!("{BASE}/rec_unit/session_token")).await;
    assert_eq!((st, len), (404, 0), "O-sym-RULE-AUTH-THREE-3③ 정:IMPL-SES-TOKEN-ISSUE — {{base}} 밑에는 클라 경로만 · 녹음 유닛도 {{base}}/auth/token 을 부르므로 따로 둔 토큰 경로가 없다(404)");
}
