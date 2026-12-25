// author: kodeholic (powered by Claude)
// spec: v1.14 · 운영:RULE-RISK-CONFIRM · 운영:RULE-CTL-SUPERVISOR · 운영:RULE-ERR-ADMIN-CODES · 운영:RULE-CTL-LOG-LEVEL · 정:RULE-OPS-SUPERVISOR · 정:IMPL-OPS-REC-UNIT · model: claude-opus-5-5
//! 1층 운영 제어 — 동작으로 잰다(`/admin` 라우터에 요청을 보내 답과 감독자 · 유닛이 받은 것을 본다): 버스 유닛 `stop` · `kill` 은 node 종료라 `confirm`(hub id) 없이는 받지 않고 받으면 `to` 는 이룰 상태 `Stopping` · 녹음 · 봇 유닛 `kill` 도 `if_epoch` 확인값 · `status` 는 녹음 · 봇 유닛의 `epoch` 도 낸다 · 없는 유닛은 경로마다 `404` `3010` · 로그 수준 덮기는 녹음 · 봇 유닛에도 닿는다.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request};
use common::envelope::handle::handle_server::{Handle, HandleServer};
use common::envelope::handle::{CallReq, CallRes, HelloReq, HelloRes};
use common::envelope::{CallKind, Envelope, Reply};
use common::system::{Unit, UnitKind};
use http_body_util::BodyExt;
use oxhubd::bus::{Bus, BusCfg, Local};
use oxhubd::ops::Hub;
use oxhubd::ops::supervisor::{Role, SupCfg, Supervisor, UnitState};
use oxhubd::ses::token::Accounts;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tower::ServiceExt;

const REC: &str = "rec-n1";

fn rec_unit(addr: &str) -> Unit {
    Unit { id: REC.into(), kind: UnitKind::Process, order: 3, role: "rec".into(), addr: Some(addr.into()), cmd: vec!["true".into()], enabled: true, api_key: None }
}

async fn hub(units: &[Unit]) -> (Arc<Hub>, mpsc::UnboundedReceiver<String>) {
    let policy = common::policy::Policy::parse("").expect("policy");
    let (bus, _rx) = Bus::open("n1", "e1", 1_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: "uc".into() }).await.expect("bus");
    let ses = oxhubd::ses::Ctx::new(policy.clone(), Accounts { keys: Vec::new(), jwt_secret: None }, bus.clone(), 1 << 20);
    let (fatal, fatal_rx) = mpsc::unbounded_channel();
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
    let sup = Supervisor::new(units, cfg, fatal);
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
    let (shutdown, _) = mpsc::unbounded_channel();
    let hook = Arc::new(oxhubd::hook::Hook::new("e1", Vec::new(), 100));
    let h = Arc::new(Hub {
        node: "n1".into(),
        inst: "e1".into(),
        build: "l1".into(),
        base_path: "/media".into(),
        policy,
        ses,
        bus,
        sup,
        sender,
        namespace: "uc".into(),
        shutdown,
        log_files: None,
        data_root: None,
        bot_account: None,
        hook,
    });
    (h, fatal_rx)
}

async fn call(app: &axum::Router, method: Method, path: &str, body: Option<Value>) -> (u16, Value) {
    let b = Request::builder().method(method).uri(path).header("content-type", "application/json");
    let mut req = b.body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty)).expect("request");
    req.extensions_mut().insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))));
    let res = tokio::time::timeout(Duration::from_secs(5), app.clone().oneshot(req)).await.expect("hub 가 5초 안에 답한다").expect("router");
    let status = res.status().as_u16();
    let bytes = res.into_body().collect().await.map(|b| b.to_bytes()).unwrap_or_default();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[derive(Clone, Default)]
struct Fake {
    seen: Arc<Mutex<Vec<(String, Value)>>>,
}

#[tonic::async_trait]
impl Handle for Fake {
    async fn hello(&self, _: tonic::Request<HelloReq>) -> Result<tonic::Response<HelloRes>, tonic::Status> {
        Ok(tonic::Response::new(HelloRes { epoch: "e-rec".into(), build: "b".into() }))
    }

    async fn call(&self, req: tonic::Request<CallReq>) -> Result<tonic::Response<CallRes>, tonic::Status> {
        let env = Envelope::decode(&req.into_inner().envelope).map_err(|e| tonic::Status::invalid_argument(e.to_string()))?;
        self.seen.lock().expect("seen").push((format!("{:?}", env.kind), env.body.clone()));
        let reply = if env.kind == CallKind::LogLevel { Reply::ok(json!({ "from": "info", "to": "debug", "until": null })) } else { Reply::fail(oxsig::Code::UnknownOp.failure()) };
        Ok(tonic::Response::new(CallRes { reply: reply.encode() }))
    }
}

async fn fake_unit() -> (String, Fake) {
    let port = std::net::TcpListener::bind("127.0.0.1:0").expect("bind").local_addr().expect("addr").port();
    let addr = format!("127.0.0.1:{port}");
    let fake = Fake::default();
    let svc = HandleServer::new(fake.clone());
    let at: SocketAddr = addr.parse().expect("addr");
    tokio::spawn(async move {
        let _ = tonic::transport::Server::builder().add_service(svc).serve(at).await;
    });
    for _ in 0..50 {
        if tokio::net::TcpStream::connect(&addr).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    (addr, fake)
}

async fn running_rec(h: &Hub, addr: &str) {
    h.sup.mark_state(Role::Rec, UnitState::Running, "l1");
    let u = h.sup.unit(REC).expect("rec unit");
    u.rec.lock().expect("rec").epoch = Some("e-rec".into());
    let client = common::envelope::handle::handle_client::HandleClient::connect(format!("http://{addr}")).await.expect("connect");
    u.handle.lock().expect("handle").replace(Local { client, epoch: "e-rec".into(), unit: REC.into() });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_bus_unit_stop_and_kill_end_the_node_only_with_the_hub_id_and_answer_stopping() {
    let (h, mut fatal) = hub(&[]).await;
    let app = oxhubd::ops::http::router(h.clone());
    for which in ["stop", "kill"] {
        let (st, body) = call(&app, Method::POST, &format!("/admin/supervisor/{which}/bus"), None).await;
        assert_eq!((st, body["code"].clone()), (400, json!(1003)), "S-sym-RULE-OPS-SUPERVISOR-7① 운영:RULE-RISK-CONFIRM — 버스 유닛 {which} 는 node 종료(되돌릴 수 없음)라 확인값 confirm 없이는 MISSING_FIELD: {body}");
        let (st, body) = call(&app, Method::POST, &format!("/admin/supervisor/{which}/bus?confirm=n2"), None).await;
        assert_eq!((st, body["code"].clone(), body["details"].clone()), (409, json!(3009), json!({ "expected": "n2", "actual": "n1" })), "S-sym-RULE-OPS-SUPERVISOR-7① 다른 hub id 는 PRECONDITION_FAILED: {body}");
        assert!(fatal.try_recv().is_err(), "S-sym-RULE-OPS-SUPERVISOR-7① 확인값이 없거나 틀리면 node 를 내리지 않는다");
    }
    let (st, body) = call(&app, Method::POST, "/admin/supervisor/kill/bus?confirm=n1", None).await;
    assert_eq!((st, body), (200, json!({ "id": "bus", "from": "Running", "to": "Stopping" })), "S-sym-RULE-OPS-SUPERVISOR-7② 운영:CTL.http.SUP_KILL — 맞는 hub id 면 받고 `to` 는 이룰 상태(그 node 종료가 시작된다 · `Down` 이 아니다)");
    assert_eq!(fatal.try_recv().ok().as_deref(), Some("bus unit kill"), "S-sym-RULE-OPS-SUPERVISOR-7② 정:RULE-OPS-SUPERVISOR 버스 유닛 kill — 그 node 전체 종료");
    h.bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rec_unit_shows_its_epoch_and_its_kill_needs_it() {
    let (addr, _fake) = fake_unit().await;
    let (h, _fatal) = hub(&[rec_unit(&addr)]).await;
    running_rec(&h, &addr).await;
    let app = oxhubd::ops::http::router(h.clone());
    let (_, st) = call(&app, Method::GET, "/admin/supervisor/status", None).await;
    let row = st["units"].as_array().and_then(|a| a.iter().find(|u| u["id"] == REC).cloned()).unwrap_or_default();
    assert_eq!(row["epoch"], "e-rec", "운영:CTL.http.SUP_STATUS — 기동 신원이 있고 Running 이면 녹음 유닛도 epoch 를 낸다(kill 확인값의 입력): {row}");
    let (code, body) = call(&app, Method::POST, &format!("/admin/supervisor/kill/{REC}"), None).await;
    assert_eq!((code, body["code"].clone()), (400, json!(1003)), "운영:RULE-RISK-CONFIRM — 녹음 · 봇 유닛 kill 도 if_epoch 필수: {body}");
    let (code, body) = call(&app, Method::POST, &format!("/admin/supervisor/kill/{REC}?if_epoch=old"), None).await;
    assert_eq!((code, body["code"].clone(), body["details"].clone()), (409, json!(3009), json!({ "expected": "old", "actual": "e-rec" })), "낡은 epoch 는 PRECONDITION_FAILED: {body}");
    h.bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kill_asks_for_the_confirm_value_only_while_the_unit_has_a_boot_identity() {
    let (addr, _fake) = fake_unit().await;
    let kill = format!("/admin/supervisor/kill/{REC}");
    let (h, _fatal) = hub(&[rec_unit(&addr)]).await;
    let app = oxhubd::ops::http::router(h.clone());
    for st in [UnitState::Inactive, UnitState::Starting, UnitState::Down, UnitState::Stopped, UnitState::Blocked, UnitState::Disabled] {
        h.sup.mark_state(Role::Rec, st, "l1");
        for path in [kill.clone(), format!("{kill}?if_epoch=e-rec")] {
            let (code, body) = call(&app, Method::POST, &path, None).await;
            assert_eq!(
                (code, body["code"].clone(), body["details"].clone()),
                (409, json!(3009), json!({ "expected": "Running", "actual": st.as_str() })),
                "O-sym-RULE-ERR-ADMIN-CODES-2① 기동 신원이 없는 유닛은 확인값과 상관없이 유닛 상태로 거절한다({path}): {body}"
            );
            assert_eq!(body["message"].as_str().is_some_and(|m| m.contains("disabled")), st == UnitState::Disabled, "정:RULE-OPS-SUPERVISOR Disabled — 거절에 사유를 싣는다: {body}");
        }
    }
    h.bus.close().await;

    let (h, _fatal) = hub(&[rec_unit(&addr)]).await;
    let app = oxhubd::ops::http::router(h.clone());
    running_rec(&h, &addr).await;
    for (st, last) in [(UnitState::Running, None), (UnitState::Stopping, Some(json!({ "expected": "Running", "actual": "Stopping" })))] {
        h.sup.mark_state(Role::Rec, st, "l1");
        let (code, body) = call(&app, Method::POST, &kill, None).await;
        assert_eq!((code, body["code"].clone()), (400, json!(1003)), "O-sym-RULE-ERR-ADMIN-CODES-2② 신원이 있으면 {st:?} 여도 확인값을 먼저 본다: {body}");
        let (code, body) = call(&app, Method::POST, &format!("{kill}?if_epoch=old"), None).await;
        assert_eq!((code, body["details"].clone()), (409, json!({ "expected": "old", "actual": "e-rec" })), "O-sym-RULE-ERR-ADMIN-CODES-2② {st:?} — 낡은 확인값은 지금 신원과 견준다: {body}");
        if let Some(want) = last {
            let (code, body) = call(&app, Method::POST, &format!("{kill}?if_epoch=e-rec"), None).await;
            assert_eq!((code, body["code"].clone(), body["details"].clone()), (409, json!(3009), want), "O-sym-RULE-ERR-ADMIN-CODES-2② 확인값이 맞으면 유닛 상태로 거절한다: {body}");
        }
    }
    h.bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unknown_unit_is_404_3010_on_every_path() {
    let (h, _fatal) = hub(&[]).await;
    let app = oxhubd::ops::http::router(h.clone());
    for (m, path) in [
        (Method::POST, "/admin/supervisor/load/nosuch"),
        (Method::POST, "/admin/supervisor/stop/nosuch"),
        (Method::POST, "/admin/supervisor/kill/nosuch?if_epoch=x"),
        (Method::GET, "/admin/sfus/nosuch/rooms"),
    ] {
        let (st, body) = call(&app, m, path, None).await;
        assert_eq!((st, body["code"].clone()), (404, json!(3010)), "운영:RULE-ERR-ADMIN-CODES 없는 유닛 — 경로마다 같은 404 · 3010({path}): {body}");
    }
    h.bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_log_level_override_reaches_the_rec_unit() {
    let (addr, fake) = fake_unit().await;
    let (h, _fatal) = hub(&[rec_unit(&addr)]).await;
    running_rec(&h, &addr).await;
    let app = oxhubd::ops::http::router(h.clone());
    let (st, body) = call(&app, Method::POST, "/admin/log-level", Some(json!({ "level": "debug", "ttl_secs": 60 }))).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(body["units"], json!(["hub", REC]), "운영:RULE-CTL-LOG-LEVEL hub 가 자기와 유닛 전부에 — 녹음 유닛도 전파한 유닛에 든다: {body}");
    let seen = fake.seen.lock().expect("seen").clone();
    assert!(
        seen.iter().any(|(k, b)| k == "LogLevel" && b["level"] == "debug" && b["until"] == body["until"]),
        "정:IMPL-OPS-REC-UNIT 운영 표면 — 유닛이 받은 것은 LogLevel {{level, until}} 그대로(벽시계 until): {seen:?}"
    );
    h.bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn drops_are_per_unit_with_reason_names_and_an_error_for_a_unit_that_did_not_answer() {
    let (addr, _fake) = fake_unit().await;
    let (h, _fatal) = hub(&[rec_unit(&addr)]).await;
    running_rec(&h, &addr).await;
    let app = oxhubd::ops::http::router(h.clone());
    let (st, body) = call(&app, Method::GET, "/admin/drops", None).await;
    assert_eq!(st, 200, "{body}");
    let units = body["units"].as_array().cloned().unwrap_or_default();
    let hub = units.iter().find(|u| u["unit"] == "hub").cloned().unwrap_or_default();
    let names: Vec<&String> = hub.as_object().map(|o| o.keys().filter(|k| k.as_str() != "unit").collect()).unwrap_or_default();
    let name_ok = |k: &str| (k.starts_with("code_") && k.len() == 9 && k[5..].bytes().all(|b| b.is_ascii_digit())) || (k.bytes().next().is_some_and(|b| b.is_ascii_lowercase()) && k.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'));
    assert!(!names.is_empty() && names.iter().all(|k| name_ok(k) && hub[k.as_str()].is_u64()), "운영:READ.http.DROPS — hub 줄은 사유 이름 → 수(0 도 그대로): {hub}");
    for want in ["log_queue_full", "log_spool_full", "bus_ev_drop", "notice_no_socket"] {
        assert!(hub.get(want).is_some(), "정:RULE-OPS-DROPS hub 이름 {want}: {hub}");
    }
    let rec = units.iter().find(|u| u["unit"] == REC).cloned().unwrap_or_default();
    assert!(rec["error"].is_u64() && rec.get("talk_drop").is_none(), "운영:RULE-FMT-NO-INVENT — 답하지 못한 유닛은 error 칸(지어 낸 0 이 아니다): {rec}");
    h.bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unreadable_bus_is_an_error_not_an_empty_peer_list() {
    let (h, _fatal) = hub(&[]).await;
    let app = oxhubd::ops::http::router(h.clone());
    let (st, body) = call(&app, Method::GET, "/admin/bus", None).await;
    assert_eq!((st, body["peers"].clone()), (200, json!([])), "positive control — an open bus answers even with no peers: {body}");
    h.bus.close().await;
    for path in ["/admin/bus", "/admin/bus/links"] {
        let (st, body) = call(&app, Method::GET, path, None).await;
        assert_eq!((st, body["code"].clone()), (500, json!(5003)), "O-sym-RULE-READ-BUS-8① 못 읽은 버스를 빈 peers 로 답하면 「모두 끊겼다」로 읽힌다({path}): {body}");
    }
}
