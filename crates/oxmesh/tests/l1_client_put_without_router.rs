// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-MESH-LANE · 정:RULE-OPS-DROPS · model: claude-opus-5-5
//! 1층 동작 — router 에 붙지 못한 client 의 put 은 갈 곳이 없다: 오류로 돌려줄 수 없으니(put 은 큐에 넘기는 데까지) 버림 셈(`dropped()` — 운영 `bus_ev_drop`)에 든다(context 202612/20261210c 수리 M2 — U6-6).

use std::time::Duration;

use oxmesh::{Config, Mesh};
use tokio::time::sleep;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_put_of_a_client_without_a_router_is_counted_as_dropped() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let dead = l.local_addr().expect("addr").to_string();
    drop(l);
    let c = Mesh::open(Config::client("n1.sfud", &dead)).await.expect("open client");
    sleep(Duration::from_millis(300)).await;
    assert_eq!(c.info().await.map(|i| i.sessions.len()).unwrap_or(99), 0, "stand check — the client is not attached to any router");
    for _ in 0..100 {
        c.put("ox/t/int/ev/room/r1", vec![0; 8]).expect("put is handed to the queue");
    }
    sleep(Duration::from_millis(300)).await;
    assert_eq!(c.dropped(), 100, "정:RULE-MESH-LANE 「셈이 그 대신이다」 · 운영 bus_ev_drop — puts that had nowhere to go are counted, not lost without a trace");
    c.close().await;
}
