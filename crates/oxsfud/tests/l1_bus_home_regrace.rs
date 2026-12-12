// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:IMPL-BUS-HOME-LOST · 정:RULE-BUS-PRESENCE · model: claude-opus-5-5
//! 1층 — 홈 잃음 grace 는 고립이 풀리면 처음부터 다시 잰다. 프로세스 안 라우터(127.0.0.1:0)에 sfud 버스를 붙이고 라우터가 남의 node 토큰을 세웠다 거둔다. 버스는 프로세스에 하나라 이 파일에는 이 시험만 둔다.

mod support;

use std::time::{Duration, Instant};

use common::keyspace::Keys;
use oxmesh::Mesh;

use support::*;

const NS: &str = "l1rg";

fn home(node: &str, inst: &str) -> Option<(bool, u64)> {
    oxsfud::bus::get().and_then(|b| b.home_alive(node, inst))
}

fn wait_until(f: impl Fn() -> bool) -> bool {
    drive(async {
        let until = Instant::now() + WAIT;
        while Instant::now() < until {
            if f() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        f()
    })
}

#[test]
fn a_home_lost_during_an_isolation_gets_a_fresh_grace_when_the_isolation_ends() {
    let s = sfu();
    let keys = Keys::new(NS);
    let (router, x, h) = drive(async {
        let mut cfg = oxmesh::Config::router("l1rg-router");
        cfg.listen = vec!["127.0.0.1:0".into()];
        let mesh = Mesh::open(cfg).await.expect("in-process router");
        let at = mesh.bound().first().expect("router bound address").to_string();
        oxsfud::bus::Bus::open(&s.node, &s.epoch, NS, &at).await.expect("sfud bus on the in-process router");
        let x = mesh.declare_token(&keys.node_token("rg-x", "hx")).await.expect("node x token");
        let h = mesh.declare_token(&keys.node_token("rg-h", "hh")).await.expect("node h token");
        (mesh, x, h)
    });
    assert!(wait_until(|| home("rg-x", "hx").is_some_and(|e| e.0) && home("rg-h", "hh").is_some_and(|e| e.0)), "stand check — the sfud sees both other nodes");
    drive(async move { drop(h) });
    assert!(wait_until(|| home("rg-h", "hh").is_some_and(|e| !e.0)), "stand check — the home token is gone");
    let gone_at = home("rg-h", "hh").map(|e| e.1).unwrap_or_default();
    drive(async move { drop(x) });
    assert!(wait_until(|| oxsfud::bus::get().is_some_and(|b| b.isolated())), "stand check — every other node token is gone: isolated");
    drive(async { tokio::time::sleep(Duration::from_millis(50)).await });
    let x2 = drive(router.declare_token(&keys.node_token("rg-x", "hx")));
    assert!(wait_until(|| oxsfud::bus::get().is_some_and(|b| !b.isolated())), "stand check — another node is back: the isolation is over");
    let regraced = home("rg-h", "hh").map(|e| e.1).unwrap_or_default();
    assert!(
        regraced > gone_at,
        "S-sym-IMPL-BUS-HOME-LOST-3① — a home that was gone when the isolation ended starts its grace again ({gone_at} → {regraced}) · another node's token arriving before the home's must not reap a live home"
    );
    drive(async move { drop(x2) });
}
