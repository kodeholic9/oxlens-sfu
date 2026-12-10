// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:ROOM.http.CREATE_ROOM · model: claude-opus-5-5
//! 1층 — 방 생성 `capacity` 는 1 ~ 1000 이다: `0`(아무도 못 드는 방)도 초과와 같이 `1002` 로 거절하고 배치 · 미디어 서버까지 가지 않는다.

use oxhubd::bus::{Bus, BusCfg};
use oxhubd::room::{Supported, create};
use oxsig::Code;
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn capacity_zero_is_refused_like_an_overflow() {
    let policy = common::policy::Policy::parse("").expect("policy");
    let (bus, _rx) = Bus::open("n1", "e1", 1_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: "cz".into() }).await.expect("bus");
    let sup = Supported { record: None, bot: None };
    for (cap, why) in [(0u32, "0"), (1_001, "over 1000")] {
        let f = create(&bus, &policy, sup, json!({ "room_id": "r1", "name": "r1", "capacity": cap })).await.expect_err("refused");
        assert_eq!((f.code, f.message.as_deref()), (Code::InvalidPayload.num(), Some("capacity")), "연:ROOM.http.CREATE_ROOM — capacity {why} is 1002");
    }
    let f = create(&bus, &policy, sup, json!({ "room_id": "r1", "name": "r1", "capacity": 1 })).await.expect_err("no media server in this stand");
    assert_ne!(f.message.as_deref(), Some("capacity"), "positive control — capacity 1 passes the check ({f:?})");
    bus.close().await;
}
