// author: kodeholic (powered by Claude)
// spec: v1.14 · 운영:RULE-CTL-LOG-LEVEL · 운영:CTL.http.LOG_LEVEL · model: claude-opus-5-5
//! 1층 — `POST /admin/log-level` 의 입력 꼴: `ttl_secs` 가 u32 꼴이 아니면(문자열 · 음수) 말없이 기한 없음으로 받지 않고 `1002` · `level` 이 없으면 `1003` · 맞는 꼴이면 `until` 이 선다.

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
    let (bus, _rx) = Bus::open("n1", "e1", 1_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: "ll".into() }).await.expect("bus");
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
        namespace: "ll".into(),
        shutdown,
        log_files: None,
        data_root: None,
        bot_account: None,
        hook,
    })
}

async fn post(app: &axum::Router, body: serde_json::Value) -> (u16, serde_json::Value) {
    let mut req = Request::builder().method(Method::POST).uri("/admin/log-level").header("content-type", "application/json").body(Body::from(body.to_string())).expect("request");
    req.extensions_mut().insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))));
    let res = tokio::time::timeout(Duration::from_secs(5), app.clone().oneshot(req)).await.expect("hub 가 5초 안에 답한다").expect("router");
    let status = res.status().as_u16();
    let bytes = res.into_body().collect().await.map(|b| b.to_bytes()).unwrap_or_default();
    (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn log_level_input_shape_is_checked_not_silently_unbounded() {
    let h = hub().await;
    let app = oxhubd::ops::http::router(h.clone());
    let (st, ok) = post(&app, serde_json::json!({ "level": "debug", "ttl_secs": 60 })).await;
    assert_eq!(st, 200, "positive control — a well-formed override ({ok})");
    assert!(ok["until"].is_u64(), "운영:CTL.http.LOG_LEVEL — ttl_secs gives an end time ({ok})");
    for bad in [serde_json::json!("60"), serde_json::json!(-1), serde_json::json!(1.5)] {
        let (st, body) = post(&app, serde_json::json!({ "level": "debug", "ttl_secs": bad })).await;
        assert_eq!((st, body["code"].clone()), (400, serde_json::json!(1002)), "운영:CTL.http.LOG_LEVEL — ttl_secs {bad} is INVALID_PAYLOAD, not an override with no end ({body})");
    }
    let (st, body) = post(&app, serde_json::json!({ "ttl_secs": 60 })).await;
    assert_eq!((st, body["code"].clone()), (400, serde_json::json!(1003)), "운영:CTL.http.LOG_LEVEL — no level is MISSING_FIELD ({body})");
    h.bus.close().await;
}
