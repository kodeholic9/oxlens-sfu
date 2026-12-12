// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-ROOM-LIFE · 연:RULE-ROOM-CREATE-PROC · model: claude-opus-5-5
//! 1층 — 있는 방을 다시 만들면(멱등 반환) 사람 없는 방의 만료 셈을 처음부터 다시 센다. 그대로 두면 마지막 사람이 나간 뒤 TTL 안에 만들고 들어가는 앱이 만들기가 돌려준 방을 쓸기가 거둔 뒤 입장해 `ROOM_NOT_FOUND` 를 받는다(3층 반복 9 판 중 3 · context 202611/20261128c 「ROOM_NOT_FOUND — 서버 로그로 확정」).

mod support;

use std::sync::Arc;

use common::envelope::CallKind;
use oxsfud::ops;
use oxsfud::room::Room;
use serde_json::json;

use support::*;

const SWEEP: u64 = 5_000;

fn create(id: &str, unused: u32, departure: u32) -> Arc<Room> {
    let mut e = envelope(CallKind::CreateRoom, None, None);
    e.body = json!({ "room_id": id, "name": id, "unused_ttl_secs": unused, "departure_ttl_secs": departure });
    let res = drive(ops::rooms::create(&e));
    assert!(res.is_ok(), "stand check — create {id}: {res:?}");
    sfu().rooms.get(id).expect("stand check — the room is in the room set")
}

#[test]
fn creating_a_left_room_again_restarts_its_departure_count() {
    let _g = serial();
    let id = tag("cra-dep");
    let r = create(&id, 3_600, 10);
    r.join(member("a"), None).expect("registered");
    r.remove("a");
    let t0 = r.created_at + 1_000_000;
    assert!(!r.ttl_due(t0, SWEEP), "stand check — the first sweep after everyone left only records it");
    assert!(!r.ttl_due(t0 + SWEEP, SWEEP), "stand check — one sweep is 5s < 10s");
    let again = create(&id, 3_600, 10);
    assert!(Arc::ptr_eq(&again, &r), "연:RULE-ROOM-CREATE-PROC the same room_id returns the room that is there");
    assert!(!r.ttl_due(t0 + 2 * SWEEP, SWEEP), "S-sym-IMPL-ROOM-LIFE-10① a create of the left room restarts the count — this sweep records again instead of taking the room");
    assert!(!r.ttl_due(t0 + 3 * SWEEP, SWEEP), "S-sym-IMPL-ROOM-LIFE-10① one sweep after the new record — 5s < 10s");
    assert!(r.ttl_due(t0 + 4 * SWEEP, SWEEP), "S-sym-IMPL-ROOM-LIFE-10① the departure TTL still ends the room, counted from the create");
}

#[test]
fn creating_a_never_joined_room_again_measures_unused_from_that_create() {
    let _g = serial();
    let id = tag("cra-unused");
    let r = create(&id, 7, 5);
    std::thread::sleep(std::time::Duration::from_millis(5));
    assert!(common::now_ms() > r.created_at, "stand check — the second create comes after the first");
    let before = oxsfud::fwd::rt::steady_ms();
    create(&id, 7, 5);
    let after = oxsfud::fwd::rt::steady_ms();
    assert!(!r.ttl_due(before + 6_999, SWEEP), "S-sym-IMPL-ROOM-LIFE-10② unused is measured from the latest create — not yet");
    assert!(r.ttl_due(after + 7_000, SWEEP), "S-sym-IMPL-ROOM-LIFE-10② unused TTL after the latest create ends the room");
}

#[test]
fn creating_a_room_with_people_in_it_changes_nothing() {
    let _g = serial();
    let id = tag("cra-busy");
    let r = create(&id, 3_600, 0);
    r.join(member("a"), None).expect("registered");
    create(&id, 3_600, 0);
    r.remove("a");
    let t0 = r.created_at + 1_000_000;
    assert!(!r.ttl_due(t0, SWEEP), "positive control — the room was busy at the create, the first sweep after it empties records it");
    assert!(r.ttl_due(t0 + SWEEP, SWEEP), "positive control — a 0s departure TTL takes it on the next sweep");
}
