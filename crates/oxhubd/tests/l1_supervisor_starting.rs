// author: kodeholic (powered by Claude)
// spec: v1.12 · 정:RULE-OPS-SUPERVISOR · 정:RULE-OPS-SURFACE · model: claude-opus-5-5
//! 1층 감독자 — 동작으로 잰다: 유닛은 `Starting` 을 거쳐서만 `Running` 이 된다(붙는 동안 `Starting` · hello 가 답한 뒤에만 `Running` 과 그 기동 신원) · `Running` 이 되기 전 창(`Inactive` · `Starting`)에는 준비 판정이 거짓이다(`/healthz/ready` 503)(context 202611/20261124b 서버 규칙 갈래).

use std::time::Duration;

use common::system::{Unit, UnitKind};
use oxhubd::ops::supervisor::{Role, SupCfg, Supervisor, UnitState};

#[derive(Clone)]
struct Hello;

#[tonic::async_trait]
impl common::envelope::handle::handle_server::Handle for Hello {
    async fn hello(&self, _: tonic::Request<common::envelope::handle::HelloReq>) -> Result<tonic::Response<common::envelope::handle::HelloRes>, tonic::Status> {
        Ok(tonic::Response::new(common::envelope::handle::HelloRes { epoch: "e-remote".into(), build: "b".into() }))
    }

    async fn call(&self, _: tonic::Request<common::envelope::handle::CallReq>) -> Result<tonic::Response<common::envelope::handle::CallRes>, tonic::Status> {
        Err(tonic::Status::unimplemented("l1"))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_unit_is_starting_until_its_hello_answers_and_only_then_running() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").expect("bind").local_addr().expect("addr").port();
    let addr = format!("127.0.0.1:{port}");
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let cfg = SupCfg {
        node: "n1".into(),
        hub_inst: "i1".into(),
        build_label: None,
        backoff_ms: vec![100],
        intensity_max: 5,
        intensity_window: Duration::from_secs(60),
        hello_timeout: Duration::from_secs(5),
        extra_args: Vec::new(),
        sfu_args: Vec::new(),
        launch: Vec::new(),
    };
    let unit = Unit { id: "n1".into(), kind: UnitKind::Remote, order: 1, role: "sfu".into(), addr: Some(addr.clone()), cmd: Vec::new(), enabled: true, api_key: None };
    let s = Supervisor::new(&[unit], cfg, tx);
    let (bus, _brx) = oxhubd::bus::Bus::open("n1", "i1", 1_000, oxhubd::bus::BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: "st".into() }).await.expect("bus");
    s.mark_state(Role::Bus, UnitState::Running, "l1");
    let u = s.unit("n1").expect("unit");
    assert_eq!(u.state(), UnitState::Inactive, "stand check — held, not started");
    s.start_sfu(bus.clone());
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(u.state(), UnitState::Starting, "S-sym-RULE-OPS-SUPERVISOR-2① 띄운(붙는) 뒤 준비 신호 전에는 Starting — Inactive 에서 Running 으로 직행하지 않는다");
    assert_eq!(u.epoch(), None, "Running 전에는 기동 신원(epoch)을 내지 않는다");
    assert_eq!(s.down_units(), vec!["n1".to_string()], "S-sym-RULE-OPS-SUPERVISOR-2② Starting 창은 준비가 아니다(503)");
    let at: std::net::SocketAddr = addr.parse().expect("addr");
    tokio::spawn(async move {
        let _ = tonic::transport::Server::builder().add_service(common::envelope::handle::handle_server::HandleServer::new(Hello)).serve(at).await;
    });
    for _ in 0..300 {
        if u.state() == UnitState::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!((u.state(), u.epoch().as_deref()), (UnitState::Running, Some("e-remote")), "S-sym-RULE-OPS-SUPERVISOR-2① Running 은 hello 가 답한 뒤 — 그 답의 기동 신원과 함께");
    assert!(s.down_units().is_empty(), "준비 = Running");
    bus.close().await;
}

#[test]
fn ready_is_false_until_the_unit_is_running() {
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let cfg = SupCfg {
        node: "n1".into(),
        hub_inst: "i1".into(),
        build_label: None,
        backoff_ms: vec![100],
        intensity_max: 5,
        intensity_window: Duration::from_secs(60),
        hello_timeout: Duration::from_secs(1),
        extra_args: Vec::new(),
        sfu_args: Vec::new(),
        launch: Vec::new(),
    };
    let unit = Unit { id: "n1".into(), kind: UnitKind::Process, order: 3, role: "sfu".into(), addr: None, cmd: vec!["true".into()], enabled: true, api_key: None };
    let s = Supervisor::new(&[unit], cfg, tx);
    s.mark_state(Role::Bus, UnitState::Running, "l1");
    assert_eq!(s.unit("n1").map(|u| u.state()), Some(UnitState::Inactive), "stand check — a unit never started is Inactive");
    assert_eq!(s.down_units(), vec!["n1".to_string()], "S-sym-RULE-OPS-SUPERVISOR-2② an Inactive media server keeps the node out of ready (503)");
    s.mark_state(Role::Sfu, UnitState::Starting, "l1");
    assert_eq!(s.down_units(), vec!["n1".to_string()], "S-sym-RULE-OPS-SUPERVISOR-2② the Starting window is still not ready (503)");
    s.mark_state(Role::Sfu, UnitState::Running, "l1");
    assert!(s.down_units().is_empty(), "S-sym-RULE-OPS-SUPERVISOR-2② ready only once the unit is Running (positive control)");
}
