// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:LINK.type.ServerConfig · 정:IMPL-ROOM-SERVER-CONFIG · 정책:media · model: claude-opus-5-5
//! 1층 제어 층 — 입장 응답 `server_config.ice` 에 클라 연결 확인 주기 둘(정책:media.stun_interval_ms · 정책:media.stun_idle_interval_ms)이 실린다 · 정책 값이 그대로 나간다 · 범위 · 교차 규칙을 어기면 기동 실패(context 202612/20261219a P2 ③).

mod support;

use std::sync::Arc;

use common::envelope::CallKind;
use oxsfud::ops;
use oxsfud::room::Room;
use serde_json::{Value, json};

use support::*;

fn create(id: &str) -> Arc<Room> {
    let mut e = envelope(CallKind::CreateRoom, None, None);
    e.body = json!({ "room_id": id, "name": id });
    let res = drive(ops::rooms::create(&e));
    assert!(res.is_ok(), "stand check — create {id}: {res:?}");
    sfu().rooms.get(id).expect("stand check — the created room is in the room set")
}

fn ice(v: &Value) -> (u64, u64) {
    let i = &v["server_config"]["ice"];
    (i["stun_interval_ms"].as_u64().expect("stun_interval_ms"), i["stun_idle_interval_ms"].as_u64().expect("stun_idle_interval_ms"))
}

#[test]
fn the_join_answer_carries_the_policy_check_intervals() {
    let _g = serial();
    let r = create(&tag("stun"));
    let a = subscriber(&tag("stun-a"));
    let j = ops::rooms::join(&ctx_of(&a.p), &json!({ "room_id": r.id })).expect("stand check — a joins");
    let m = &sfu().policy.media;
    assert_eq!(ice(&j), (m.stun_interval_ms as u64, m.stun_idle_interval_ms as u64), "PL-KEY-MEDIA-STUN-INTERVAL-MS PL-KEY-MEDIA-STUN-IDLE-INTERVAL-MS the join answer carries the policy values in server_config.ice");
}

#[test]
fn the_check_interval_keys_have_their_defaults_ranges_and_order() {
    let d = common::policy::Policy::default().media;
    assert_eq!((d.stun_interval_ms, d.stun_idle_interval_ms), (2_500, 10_000), "PL-KEY-MEDIA-STUN-INTERVAL-MS PL-KEY-MEDIA-STUN-IDLE-INTERVAL-MS defaults 2,500 · 10,000");
    let p = common::policy::Policy::parse("[media]\nstun_interval_ms = 4000\nstun_idle_interval_ms = 12000\n").expect("policy");
    assert_eq!((p.media.stun_interval_ms, p.media.stun_idle_interval_ms), (4_000, 12_000), "PL-KEY-MEDIA-STUN-INTERVAL-MS PL-KEY-MEDIA-STUN-IDLE-INTERVAL-MS each key reaches its own field");
    for bad in ["stun_interval_ms = 499", "stun_interval_ms = 10001", "stun_idle_interval_ms = 999", "stun_idle_interval_ms = 14001"] {
        assert!(common::policy::Policy::parse(&format!("[media]\n{bad}\n")).is_err(), "PL-KEY-MEDIA-STUN-INTERVAL-MS PL-KEY-MEDIA-STUN-IDLE-INTERVAL-MS out of range fails start ({bad})");
    }
    assert!(common::policy::Policy::parse("[media]\nstun_interval_ms = 9000\nstun_idle_interval_ms = 8000\n").is_err(), "PL-KEY-MEDIA-STUN-IDLE-INTERVAL-MS an idle interval shorter than the active one fails start");
}
