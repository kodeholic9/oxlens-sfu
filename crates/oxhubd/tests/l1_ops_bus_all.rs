// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:RULE-BUS-REQUEST · 운영:RULE-READ-BUS-ALL · model: claude-opus-5-5
//! 1층 — 전 node 버스 판독(`/admin/bus?all=1`)은 아는 node 를 빠뜨리지 않는다: 지금 안 산 node 는 행에서 빠지지 않고 그 자리에 `error` 를 적는다(같은 파일의 `history` 와 같은 꼴).

use std::sync::Arc;
use std::time::Duration;

use oxhubd::bus::view::TokenEv;
use oxhubd::bus::{Bus, BusCfg};
use oxhubd::ops::Hub;
use oxhubd::ops::supervisor::{SupCfg, Supervisor};
use oxhubd::ses::token::Accounts;
use oxsig::Code;

async fn hub() -> Arc<Hub> {
    let policy = common::policy::Policy::parse("").expect("policy");
    let (bus, _rx) = Bus::open("n1", "e1", 30_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: "busall".into() }).await.expect("bus");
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
        namespace: "busall".into(),
        shutdown,
        log_files: None,
        data_root: None,
        bot_account: None,
        hook,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_known_node_that_is_not_live_keeps_its_row_with_an_error() {
    let h = hub().await;
    if let Ok(mut v) = h.bus.view.lock() {
        v.on_token(TokenEv::NodePut { node: "n2".into(), inst: "h2".into() }, 0);
        v.on_token(TokenEv::NodeDel { node: "n2".into(), inst: "h2".into() }, 10);
        v.settle(2_000);
    }
    assert!(h.bus.known_nodes().contains(&("n2".to_string(), false)), "stand check — n2 is known and not live");
    let all = oxhubd::ops::admin::bus_all(&h, None).await;
    let rows = all["nodes"].as_array().cloned().unwrap_or_default();
    let n2: Vec<_> = rows.iter().filter(|r| r["node"] == "n2").collect();
    assert_eq!(n2.len(), 1, "정:RULE-BUS-REQUEST 운영:RULE-READ-BUS-ALL — 아는 node 가 지금 안 살아도 행에서 빠지지 않는다 {rows:?}");
    assert_eq!(n2[0]["error"].as_u64(), Some(u64::from(Code::SfuUnavailable.num())), "정:RULE-BUS-REQUEST — 못 닿은 node 자리에 error 를 적는다 · 빠뜨리면 「0 건」으로 읽힌다");
    assert!(rows.iter().any(|r| r["node"] == "n1" && r.get("bus").is_some()), "positive control — the asking hub's own row is there");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_that_cannot_read_its_own_bus_answers_an_error_row() {
    let h = hub().await;
    let open = oxhubd::ops::admin::bus_all(&h, None).await;
    assert_eq!(open["nodes"][0]["bus"]["peers"], serde_json::json!([]), "positive control — an open bus answers even with no peers: {open}");
    h.bus.close().await;
    let all = oxhubd::ops::admin::bus_all(&h, None).await;
    let want = serde_json::json!([{ "node": "n1", "error": Code::InternalError.num() }]);
    assert_eq!(all["nodes"], want, "O-sym-RULE-READ-BUS-8② 제 버스를 못 읽은 node 의 줄은 bus 없이 error");
}
