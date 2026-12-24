// author: kodeholic (powered by Claude)
// spec: v1.6 · 운영:RULE-READ-BUS-LINKS · 정:RULE-MESH-LANE · 정:RULE-MESH-SESSION · model: claude-opus-5-6
//! 1층 — 버스 연결 판독(`/admin/bus/links`): 읽지 않는 상대에게 보내면 줄이 쌓이고 넘친 통지 · 요청이 그 연결에 세인다 · 다시 붙으면 새 신원에 0 부터다 · 버스를 못 읽으면 빈 목록이 아니라 오류다 · 유닛은 버스 이름을 갖는 것만 싣는다.

use std::sync::Arc;
use std::time::Duration;

use common::system::{Unit, UnitKind};
use oxhubd::bus::{Bus, BusCfg};
use oxhubd::ops::Hub;
use oxhubd::ops::admin::bus_links;
use oxhubd::ops::supervisor::{SupCfg, Supervisor};
use oxhubd::ses::token::Accounts;
use oxmesh::wire::{DeclKind, Hello, Msg, PROTO, Role};
use oxsig::Code;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{Instant, sleep};

const NS: &str = "buslinks";

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map(|a| a.port()).unwrap_or(0)
}

async fn hub(port: u16) -> Arc<Hub> {
    let policy = common::policy::Policy::parse("").expect("policy");
    let (bus, _rx) = Bus::open("n1", "e1", 30_000, BusCfg { listen: vec![format!("127.0.0.1:{port}")], advertise: vec![], connect: vec![], namespace: NS.into() }).await.expect("bus");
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
    let units: Vec<Unit> = common::system::ROLES
        .iter()
        .zip(1..)
        .map(|(r, order)| Unit { id: format!("u-{r}"), kind: UnitKind::Remote, order, role: r.to_string(), addr: Some("127.0.0.1:9".into()), cmd: Vec::new(), enabled: true, api_key: None })
        .collect();
    let sup = Supervisor::new(&units, cfg, fatal);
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
        base_path: String::new(),
        policy,
        ses,
        bus,
        sup,
        sender,
        namespace: NS.into(),
        shutdown,
        log_files: None,
        data_root: None,
        bot_account: None,
        hook,
    })
}

async fn peer(port: u16, sno: u64) -> TcpStream {
    let mut s = TcpStream::connect(("127.0.0.1", port)).await.expect("tcp");
    let hello = Msg::Hello(Hello { proto: PROTO, role: Role::Router, node: "a0".into(), boot: 7, sno, lease_ms: 10_000, listen: Vec::new(), peers: Vec::new() });
    let keys = common::keyspace::Keys::new(NS);
    for m in [
        hello,
        Msg::Declare { kind: DeclKind::Sub, id: 1, expr: format!("{NS}/flood/**") },
        Msg::Declare { kind: DeclKind::Qabl, id: 2, expr: keys.q_node("a0", "x") },
        Msg::Declare { kind: DeclKind::Token, id: 3, expr: keys.node_token("a0", "h0") },
        Msg::DeclareDone,
    ] {
        s.write_all(&m.frames().1.concat()).await.expect("raw send");
    }
    let mut first = [0u8; 4];
    s.read_exact(&mut first).await.expect("answer");
    s
}

async fn row(h: &Hub) -> Option<Value> {
    let v = bus_links(h).await.expect("links");
    v["peers"].as_array().and_then(|a| a.iter().find(|p| p["node"] == "a0").cloned())
}

async fn row_when(h: &Hub, what: &str, f: impl Fn(&Value) -> bool) -> Value {
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        let r = row(h).await;
        if let Some(r) = r.as_ref().filter(|r| f(r)) {
            return r.clone();
        }
        assert!(Instant::now() < until, "not reached in 8 s: {what} · last {r:?}");
        sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_hub_that_closes_its_own_bus_does_not_call_itself_isolated() {
    let isolated = |h: &Hub| h.bus.view.lock().expect("view").isolated.is_some();
    let port = free_port();
    let h = hub(port).await;
    let p = peer(port, 1).await;
    row_when(&h, "the peer is linked", |_| true).await;
    drop(p);
    let until = Instant::now() + Duration::from_secs(8);
    while !isolated(&h) {
        assert!(Instant::now() < until, "stand check — a lost router session is isolation");
        sleep(Duration::from_millis(20)).await;
    }
    let port = free_port();
    let h = hub(port).await;
    let _p = peer(port, 1).await;
    row_when(&h, "the peer is linked", |_| true).await;
    sleep(Duration::from_millis(250)).await;
    assert!(h.bus.view.lock().expect("view").seen_other && !isolated(&h), "stand check — another node is seen and linked");
    h.bus.close().await;
    sleep(Duration::from_millis(500)).await;
    assert!(!isolated(&h), "RULE-BUS-PRESENCE 5 — closing the bus ourselves is not isolation");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_peer_that_stops_reading_shows_queue_drops_and_refusals_on_its_own_link() {
    let port = free_port();
    let h = hub(port).await;
    let first = peer(port, 1).await;
    let start = row_when(&h, "the peer is linked", |_| true).await;
    assert_eq!(start["session"], serde_json::json!({ "dialer": "a0", "boot": 7, "sno": 1 }), "O-sym-RULE-READ-BUS-LINKS-2① the link carries the identity both ends share");
    assert_eq!((start["role"].as_str(), start["dropped"].as_u64(), start["refused"].as_u64()), (Some("router"), Some(0), Some(0)));

    let sender = common::bus::Client::open("n1", "rec", &format!("127.0.0.1:{port}")).await.expect("client");
    while sender.router_session().await.is_none() {
        sleep(Duration::from_millis(20)).await;
    }
    let key = format!("{NS}/flood/a");
    let mut last = start.clone();
    for i in 0..400 {
        for _ in 0..if i < 40 { 32 } else { 512 } {
            sender.put(&key, vec![0u8; if i < 40 { 15_000 } else { 8 }]).expect("put");
        }
        sleep(Duration::from_millis(10)).await;
        last = row(&h).await.expect("linked");
        if last["dropped"].as_u64() > Some(0) {
            break;
        }
    }
    assert_eq!(sender.dropped(), 0, "stand check — the drops are the hub's, not the sender's");
    assert!(last["queued"]["data"].as_u64() > Some(4_000) && last["dropped"].as_u64() > Some(0), "O-sym-RULE-READ-BUS-LINKS-2② a peer that does not read fills the data queue, and what overflows is counted on that link: {last}");
    assert_eq!(last["session"], start["session"], "O-sym-RULE-READ-BUS-LINKS-2② the full queue does not close the link");

    assert!(h.bus.known_nodes().contains(&("a0".to_string(), true)), "stand check — the hub sees the peer as a live node, so requests are sent");
    let asks: Vec<_> = (0..4_200)
        .map(|_| {
            let b = h.bus.clone();
            tokio::spawn(async move { b.query_for("a0", "x", Vec::new(), Duration::from_secs(5)).await })
        })
        .collect();
    let last = row_when(&h, "requests over the limit are refused", |r| r["refused"].as_u64() > Some(0)).await;
    assert!(last["queued"]["request"].as_u64() > Some(4_000), "O-sym-RULE-READ-BUS-LINKS-2③ requests line up before they are refused: {last}");
    for a in asks {
        a.abort();
    }

    let _second = peer(port, 2).await;
    let next = row_when(&h, "the peer is linked again", |r| r["session"]["sno"] == 2).await;
    assert_eq!((next["dropped"].as_u64(), next["refused"].as_u64()), (Some(0), Some(0)), "O-sym-RULE-READ-BUS-LINKS-2④ a new link starts from 0: {next}");
    assert!(next["age_ms"].as_u64() < last["age_ms"].as_u64(), "O-sym-RULE-READ-BUS-LINKS-2④ its age starts again: {next}");
    drop(first);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unreadable_bus_is_an_error_not_an_empty_list() {
    let h = hub(free_port()).await;
    let ok = bus_links(&h).await.expect("positive control — an open bus answers even with no peers");
    assert_eq!(ok["peers"], serde_json::json!([]));
    h.bus.close().await;
    let f = bus_links(&h).await.expect_err("O-sym-RULE-READ-BUS-LINKS-1 a closed bus must not answer with an empty list — that reads as 「all links down」");
    assert_eq!(f.code, Code::InternalError.num(), "O-sym-RULE-READ-BUS-LINKS-1");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn units_are_listed_by_the_name_they_use_on_the_bus() {
    let h = hub(free_port()).await;
    let v = bus_links(&h).await.expect("links");
    let got: Vec<(String, String, String)> = v["units"].as_array().cloned().unwrap_or_default().iter().map(|u| (u["unit"].as_str().unwrap_or("").into(), u["role"].as_str().unwrap_or("").into(), u["peer"].as_str().unwrap_or("").into())).collect();
    let want = [("u-sfu", "sfu", "n1.sfud"), ("u-rec", "rec", "n1.rec"), ("u-bot", "bot", "n1.bot")].map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())).to_vec();
    assert_eq!(got, want, "O-sym-RULE-READ-BUS-LINKS-4 units that live inside the hub (bus · log) are not on the bus, so they are not listed");
    assert_eq!(v["lease_ms"].as_u64(), Some(10_000), "O-sym-RULE-READ-BUS-LINKS-3 the lease the reader derives its limits from");
}
