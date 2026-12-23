// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-OPS-MATRIX · 운영:RULE-READ-ROOM-MATRIX · model: claude-opus-5-6
//! 1층 동작 — 방 행렬: 상태 bit 조건(사람 · 트랙 · 칸 순수 함수) · 키프레임 기다림의 시작 · 되새김 · 끝 · 다시 청함 · 못 받는 까닭 셋 · 변경 기록(차례 · 커서 · 밀려남) · 조회 경로로 본 실제 줄(흐름 · 첫 키프레임 기다림 · 굶음 · 일시정지 · 발언권 없음 · 층이 멎음 · 넘기지 못함) · 읽기를 멈추면 감시가 꺼짐.

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use common::envelope::{CallKind, Envelope};
use oxsfud::fwd::{KEY_RENEW_MS, KeyWait};
use oxsfud::ops::matrix::*;
use oxsfud::r#pub::{PubStream, PubTrack};
use oxsfud::room::Room;
use oxsig::msg::{Duplex, Kind};
use serde_json::{Value, json};

use support::*;

const NOW: u64 = 1_000_000;

fn link(heard_ago: u64) -> LinkIn {
    LinkIn { had_path: true, usable: true, closed: false, suspect: false, heard: NOW - heard_ago }
}

#[test]
fn people_bits_follow_what_was_heard_on_each_link() {
    assert_eq!(people_bits(&link(0), &link(0), NOW), 0, "정:RULE-OPS-MATRIX both links heard just now — nothing is true");
    assert_eq!(people_bits(&link(LINK_QUIET_MS), &link(0), NOW), 0, "정:RULE-OPS-MATRIX the quiet limit itself is not over");
    assert_eq!(people_bits(&link(LINK_QUIET_MS + 1), &link(0), NOW), SUB_DOWN, "정:RULE-OPS-MATRIX only the receiving link went quiet");
    assert_eq!(people_bits(&link(0), &link(LINK_QUIET_MS + 1), NOW), PUB_DOWN, "정:RULE-OPS-MATRIX only the sending link went quiet");
    assert_eq!(people_bits(&LinkIn { suspect: true, ..link(0) }, &LinkIn { closed: true, ..link(0) }, NOW), SUB_DOWN | PUB_DOWN, "정:RULE-OPS-MATRIX Suspect · closed count without waiting");
    assert_eq!(people_bits(&LinkIn::default(), &LinkIn::default(), NOW), CONNECTING, "정:RULE-OPS-MATRIX a link that never stood is connecting, not down");
    assert_eq!(people_bits(&LinkIn { usable: false, ..link(0) }, &link(0), NOW), CONNECTING, "정:RULE-OPS-MATRIX path without keys or a table is still connecting");
}

#[test]
fn track_bits_look_at_the_floor_not_at_the_gate() {
    let t = TrackIn { half: false, floor: false, muted: false, last_rtp: NOW - PUB_QUIET_MS, since: NOW - 60_000 };
    assert_eq!(track_bits(&t, NOW), 0, "정:RULE-OPS-MATRIX the quiet limit itself is not over");
    assert_eq!(track_bits(&TrackIn { last_rtp: t.last_rtp - 1, ..t }, NOW), PUB_SILENT);
    assert_eq!(track_bits(&TrackIn { last_rtp: 0, since: NOW - 10, ..t }, NOW), 0, "정:RULE-OPS-MATRIX a track just seen has time to start");
    assert_eq!(track_bits(&TrackIn { half: true, last_rtp: 0, ..t }, NOW), NO_FLOOR, "S-sym-RULE-OPS-MATRIX-3① no floor is not a silence");
    assert_eq!(track_bits(&TrackIn { half: true, floor: true, last_rtp: 0, ..t }, NOW), PUB_SILENT, "S-sym-RULE-OPS-MATRIX-3② the holder who sends nothing is silent");
    assert_eq!(track_bits(&TrackIn { muted: true, last_rtp: 0, ..t }, NOW), PUB_MUTED | PUB_SILENT, "S-sym-RULE-OPS-MATRIX-1 independent facts stand together");
}

#[test]
fn cell_bits_are_independent_and_follow_their_limits() {
    let flow = |sent, expected, steady| CellIn { flow: Some(Flow { sent, expected, steady }), ..Default::default() };
    assert_eq!(cell_bits(&CellIn::default()), 0, "정:RULE-OPS-MATRIX before the second look no increase is claimed");
    assert_eq!(cell_bits(&flow(50, 50, true)), FLOW);
    assert_eq!(cell_bits(&flow(0, ZERO_MIN, true)), SENT_ZERO);
    assert_eq!(cell_bits(&flow(0, ZERO_MIN - 1, true)), 0, "정:RULE-OPS-MATRIX one packet across the period edge is not a stop");
    assert_eq!(cell_bits(&flow(44, 50, true)), FLOW | DEGRADED);
    assert_eq!(cell_bits(&flow(45, 50, true)), FLOW, "정:RULE-OPS-MATRIX ninety percent is not degraded");
    assert_eq!(cell_bits(&flow(1, 50, false)), FLOW, "정:RULE-OPS-MATRIX a period with a layer or talker change is not judged");
    assert_eq!(cell_bits(&CellIn { waited: Some(STARVE_MS), ..Default::default() }), KEY_WAIT);
    assert_eq!(cell_bits(&CellIn { waited: Some(STARVE_MS + 1), ..Default::default() }), KEY_WAIT | KEY_STARVED);
    assert_eq!(cell_bits(&CellIn { again: REPEAT_MIN, ..flow(50, 50, true) }), FLOW | KEY_REPEAT);
    assert_eq!(cell_bits(&CellIn { again: REPEAT_MIN - 1, ..Default::default() }), 0);
    assert_eq!(cell_bits(&CellIn { low_for: Some(LAYER_HOLD_MS), gone_for: Some(LAYER_HOLD_MS + 1), ..Default::default() }), LAYER_GONE, "정:RULE-OPS-MATRIX a low layer while climbing is not yet LAYER_LOW");
    assert_eq!(cell_bits(&CellIn { leak: true, not_ready: true, bwe_pause: true, ..Default::default() }), GATE_LEAK | NOT_READY | BWE_PAUSE, "S-sym-RULE-OPS-MATRIX-1 every true fact is told");
}

#[test]
fn absent_rows_tell_why() {
    assert_eq!(absent_bits(true, false), UNPLACED);
    assert_eq!(absent_bits(true, true), SUB_PAUSED);
    assert_eq!(absent_bits(false, false), CODEC_UNABLE);
    assert_eq!(absent_bits(false, true), CODEC_UNABLE | SUB_PAUSED, "S-sym-RULE-OPS-MATRIX-1 both reasons");
}

#[test]
fn layer_low_compares_with_what_the_viewer_asked() {
    let l = LayerIn { cur: 0, cap: 2, live: 0b111, ever: 0b111 };
    assert!(layer_low(&l), "S-sym-RULE-OPS-MATRIX-5 the server gives less than the viewer asked");
    assert!(!layer_low(&LayerIn { cap: 0, ..l }), "정:RULE-OPS-MATRIX the viewer asked for the low layer");
    assert!(!layer_low(&LayerIn { live: 0b001, ..l }), "정:RULE-OPS-MATRIX nothing higher arrives");
    assert!(!layer_gone(&l));
    assert!(layer_gone(&LayerIn { live: 0b001, ..l }), "정:RULE-OPS-MATRIX the upper layers used to arrive");
    assert!(!layer_gone(&LayerIn { live: 0b001, ever: 0b001, ..l }), "정:RULE-OPS-MATRIX a layer never sent is not gone");
    assert!(!layer_gone(&LayerIn { live: 0b001, cap: 0, ..l }), "정:RULE-OPS-MATRIX above what the viewer asked does not count");
    assert!(!layer_low(&LayerIn { cur: oxsfud::fwd::LAYER_PAUSE, ..l }));
}

#[test]
fn key_wait_starts_renews_and_ends() {
    let k = KeyWait::default();
    assert_eq!(k.waiting_since(NOW), None);
    k.on_drop(NOW);
    for i in 1..20 {
        k.on_drop(NOW + i * 100);
    }
    assert_eq!(k.waiting_since(NOW + 1_900), Some(NOW), "정:RULE-OPS-MATRIX repeated drops keep the first moment");
    assert_eq!(k.waiting_since(NOW + 1_900 + KEY_RENEW_MS), Some(NOW));
    assert_eq!(k.waiting_since(NOW + 1_901 + KEY_RENEW_MS), None, "S-sym-RULE-OPS-MATRIX-4① no renewal — nobody is waiting any more");
    k.on_drop(NOW + 9_000);
    assert_eq!(k.waiting_since(NOW + 9_000), Some(NOW + 9_000), "S-sym-RULE-OPS-MATRIX-4② a new wait does not inherit the old moment");
    k.on_key(90_000);
    assert_eq!(k.waiting_since(NOW + 9_001), None);
    k.on_key(90_000);
    assert_eq!(k.keys.load(Ordering::Relaxed), 1, "정:RULE-OPS-MATRIX two packets of one keyframe count once");
    assert_eq!(k.again.load(Ordering::Relaxed), 0);
    k.on_ask(NOW + 9_200);
    k.on_ask(NOW + 9_300);
    assert_eq!((k.asks.load(Ordering::Relaxed), k.again.load(Ordering::Relaxed)), (2, 1), "정:RULE-OPS-MATRIX one wait begun again after a keyframe");
}

#[test]
fn a_first_wait_asked_by_the_viewer_is_not_a_repeat() {
    let k = KeyWait::default();
    k.on_ask(NOW);
    assert_eq!(k.again.load(Ordering::Relaxed), 0);
    assert_eq!(k.waiting_since(NOW + 10), Some(NOW));
}

#[test]
fn starvation_names_where_the_keyframe_stopped() {
    assert_eq!(starve_why(100, 50, 40), 1, "정:RULE-OPS-MATRIX no request left after the wait began");
    assert_eq!(starve_why(100, 50, 120), 2, "정:RULE-OPS-MATRIX asked but none came");
    assert_eq!(starve_why(100, 130, 120), 3, "정:RULE-OPS-MATRIX one came but did not pass");
}

#[test]
fn the_change_record_is_read_from_a_cursor() {
    let mut c = Changes::default();
    let key = |u: &str| (Some(u.to_string()), None);
    c.push(1_000, key("a"), Some(0), Some(SUB_DOWN));
    c.push(2_000, key("b"), None, Some(0));
    let (all, cut) = c.after(None);
    assert_eq!((all.len(), cut), (2, false));
    let (rest, cut) = c.after(Some(1));
    assert_eq!((rest.len(), rest[0].seq, cut), (1, 2, false), "정:RULE-OPS-MATRIX only what came after the cursor");
    for i in 0..CHANGES_MAX as u64 {
        c.push(3_000 + i, key("c"), Some(0), Some(1));
    }
    assert_eq!(c.ring.len(), CHANGES_MAX);
    assert!(c.after(Some(1)).1, "정:RULE-OPS-MATRIX asked for what was pushed out — truncated");
    assert!(!c.after(Some(2)).1, "정:RULE-OPS-MATRIX everything after this cursor is still held");
    c.push(3_000 + CHANGES_AGE_MS + CHANGES_MAX as u64, key("d"), None, Some(0));
    assert_eq!(c.ring.len(), 1, "정:RULE-OPS-MATRIX older than five minutes are dropped");
    assert_eq!(parse_cursor(Some("7-12"), 7), (Some(12), false));
    assert_eq!(parse_cursor(Some("6-12"), 7), (None, true), "정:RULE-OPS-MATRIX a cursor of an earlier watch gets everything and says so");
    assert_eq!(parse_cursor(Some("zz"), 7), (None, true));
    assert_eq!(parse_cursor(None, 7), (None, false));
}

fn ask(room: &str, since: Option<&str>) -> Value {
    let mut e = Envelope::new(CallKind::Admin);
    e.method = Some("GET".into());
    e.path = Some(format!("/admin/rooms/{room}/matrix"));
    e.body = json!({ "since": since });
    oxsfud::ops::admin::handle(&e).expect("matrix")
}

fn person<'a>(v: &'a Value, user: &str) -> &'a Value {
    v["people"].as_array().expect("people").iter().find(|p| p["user_id"] == user).expect("person")
}

fn cell<'a>(v: &'a Value, user: &str, track: &str) -> Option<&'a Value> {
    let u = v["people"].as_array()?.iter().position(|p| p["user_id"] == user)?;
    let t = v["tracks"].as_array()?.iter().position(|p| p["track_id"] == track)?;
    v["cells"].as_array()?.iter().find(|c| c["u"] == u && c["t"] == t)
}

fn bits(v: &Value) -> u32 {
    v["bits"].as_u64().expect("bits") as u32
}

struct Cam {
    s: Sub,
    st: Arc<PubStream>,
    t: Arc<PubTrack>,
    seq: std::sync::atomic::AtomicU16,
}

fn camera(r: &Room, name: &str, duplex: Duplex) -> Cam {
    media_up();
    let s = subscriber(&tag(name));
    enter(&s.p, r);
    oxsfud::aff::set_pub_room(&s.p, Some(&r.id));
    let (st, t) = published(&s.p, &r.id, Kind::Video, duplex);
    oxsfud::r#pub::index_add(&s.p.publish, &t);
    list(&st, duplex == Duplex::Full);
    Cam { s, st, t, seq: 1.into() }
}

fn send(c: &Cam, key: bool) {
    let n = c.seq.fetch_add(1, Ordering::Relaxed);
    let mut d = vec![0x80, 102, (n >> 8) as u8, n as u8];
    d.extend_from_slice(&(n as u32 * 3_000).to_be_bytes());
    d.extend_from_slice(&c.t.ssrc.to_be_bytes());
    d.extend_from_slice(&[if key { 0x65 } else { 0x41 }, 1, 2, 3]);
    let w = media_up().workers[0].clone();
    oxsfud::fwd::on_rtp(&w, &c.s.p.publish, bytes::Bytes::from(d), common::clock::mono_us());
}

fn viewer(r: &Room, name: &str) -> Sub {
    let v = subscriber(&tag(name));
    v.t.mark_seeded(false);
    v.t.codecs();
    enter(&v.p, r);
    sending(&v.p.subscribe);
    oxsfud::ops::media::resync_peer(&v.p, false);
    assert!(
        wait_until(|| v.t.loaded().iter().all(|(_, _, r)| r.applied.load(Ordering::Acquire) == r.rev())),
        "stand check — the worker applied the row commands"
    );
    v.t.ready(&r.id, v.t.arev(), common::clock::steady_ms());
    v
}

#[test]
fn a_flowing_camera_is_only_flow() {
    let _g = serial();
    let r = room(&tag("mx-flow"));
    let a = camera(&r, "mx-a", Duplex::Full);
    let b = viewer(&r, "mx-b");
    let first = ask(&r.id, None);
    assert_eq!(first["settled"], false, "정:RULE-OPS-MATRIX the first look has no increase to tell");
    assert_eq!(bits(cell(&first, &b.p.user, &a.st.track_id).expect("cell")), 0);
    send(&a, true);
    for _ in 0..30 {
        send(&a, false);
    }
    tick_now(&r);
    let v = ask(&r.id, None);
    let c = cell(&v, &b.p.user, &a.st.track_id).expect("cell");
    assert_eq!((bits(c), &c["sent"], &c["expected"], &c["keys"]), (FLOW, &json!(31), &json!(31), &json!(1)), "정:RULE-OPS-MATRIX what came in went out {c}");
    assert_eq!(v["settled"], true);
    assert_eq!(v["tracks"][0]["layers"][0]["packets"], 31);
    assert!(cell(&v, &a.s.p.user, &a.st.track_id).is_none(), "운영:RULE-READ-ROOM-MATRIX nobody receives their own track");
    assert!(bits(person(&v, &a.s.p.user)) & CONNECTING != 0, "정:RULE-OPS-MATRIX the publisher's receiving link never stood");
    assert_eq!(bits(person(&v, &b.p.user)), 0);
    b.p.subscribe.path_ms.store(1, Ordering::Release);
    row_of(&b.t, Kind::Video, &a.st.track_id).rr_at.store(0, Ordering::Relaxed);
    send(&a, false);
    tick_now(&r);
    let v = ask(&r.id, None);
    let c = cell(&v, &b.p.user, &a.st.track_id).expect("cell");
    assert_eq!((bits(person(&v, &b.p.user)), bits(c) & 0xffff), (SUB_DOWN, 0), "S-sym-RULE-OPS-MATRIX-2 the lost link is told once, on the person — not on every cell {c}");
}

#[test]
fn a_viewer_without_the_first_keyframe_waits_then_starves() {
    let _g = serial();
    let r = room(&tag("mx-key"));
    let a = camera(&r, "mx-a", Duplex::Full);
    let b = viewer(&r, "mx-b");
    ask(&r.id, None);
    let row = row_of(&b.t, Kind::Video, &a.st.track_id);
    for _ in 0..5 {
        send(&a, false);
    }
    tick_now(&r);
    let v = ask(&r.id, None);
    let c = cell(&v, &b.p.user, &a.st.track_id).expect("cell");
    assert_eq!(bits(c), KEY_WAIT | SENT_ZERO, "정:RULE-OPS-MATRIX packets come but none passes before a keyframe {c}");
    std::thread::sleep(Duration::from_millis(STARVE_MS / 2));
    send(&a, false);
    std::thread::sleep(Duration::from_millis(STARVE_MS / 2 + 50));
    send(&a, false);
    tick_now(&r);
    let v = ask(&r.id, None);
    let c = cell(&v, &b.p.user, &a.st.track_id).expect("cell");
    assert_eq!(bits(c) & (KEY_WAIT | KEY_STARVED), KEY_WAIT | KEY_STARVED, "{c}");
    assert!(c["waited_ms"].as_u64().expect("waited") > STARVE_MS);
    assert!([1, 2].contains(&c["why"].as_u64().expect("why")), "정:RULE-OPS-MATRIX no keyframe ever arrived {c}");
    send(&a, true);
    tick_now(&r);
    let v = ask(&r.id, None);
    let c = cell(&v, &b.p.user, &a.st.track_id).expect("cell");
    assert_eq!(bits(c) & (KEY_WAIT | KEY_STARVED), 0, "정:RULE-OPS-MATRIX the keyframe ended the wait {c}");
    assert_eq!(row.key.waiting_since(common::clock::steady_ms()), None);
    let seen: Vec<(Option<u64>, Option<u64>)> = v["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .filter(|x| x["user_id"] == b.p.user.as_str() && x["track_id"] == a.st.track_id.as_str())
        .map(|x| (x["from"].as_u64(), x["to"].as_u64()))
        .collect();
    assert_eq!(seen.last().and_then(|x| x.1), Some(bits(c) as u64), "정:RULE-OPS-MATRIX the record ends where the cell is now {seen:?}");
    let next = ask(&r.id, v["cursor"].as_str());
    assert_eq!((next["changes"].as_array().map(|c| c.len()), &next["truncated"]), (Some(0), &json!(false)), "정:RULE-OPS-MATRIX nothing new after the cursor");
}

#[test]
fn a_paused_viewer_has_a_reason_instead_of_a_row() {
    let _g = serial();
    let r = room(&tag("mx-pause"));
    let a = camera(&r, "mx-a", Duplex::Full);
    let b = viewer(&r, "mx-b");
    b.t.set_pref(&a.st.track_id, None, Some(true));
    oxsfud::ops::media::resync_peer(&b.p, false);
    let v = ask(&r.id, None);
    let c = cell(&v, &b.p.user, &a.st.track_id).expect("cell");
    assert_eq!((bits(c), c.get("mid")), (SUB_PAUSED, None), "정:RULE-OPS-MATRIX the viewer stopped it — {c}");
}

#[test]
fn a_half_duplex_track_has_cells_only_while_it_talks() {
    let _g = serial();
    let r = room(&tag("mx-half"));
    let a = camera(&r, "mx-a", Duplex::Half);
    let b = viewer(&r, "mx-b");
    let v = ask(&r.id, None);
    assert_eq!(bits(&v["tracks"][0]), NO_FLOOR, "S-sym-RULE-OPS-MATRIX-3① {}", v["tracks"][0]);
    assert!(cell(&v, &b.p.user, &a.st.track_id).is_none());
    assert_eq!(v["floor"]["video"], Value::Null);
    r.slot(Kind::Video).bind(Some(Arc::new(a.s.p.user.clone())), 1);
    tick_now(&r);
    send(&a, true);
    for _ in 0..9 {
        send(&a, false);
    }
    tick_now(&r);
    let v = ask(&r.id, None);
    assert_eq!(v["floor"]["video"], a.s.p.user.as_str());
    let c = cell(&v, &b.p.user, &a.st.track_id).expect("cell while talking");
    assert_eq!((bits(c), &c["sent"], &c["expected"]), (FLOW, &json!(10), &json!(10)), "{c}");
    r.slot(Kind::Video).release();
    tick_now(&r);
    let v = ask(&r.id, None);
    assert!(cell(&v, &b.p.user, &a.st.track_id).is_none(), "운영:RULE-READ-ROOM-MATRIX the cell leaves with the floor");
    let row = r.slot(Kind::Video).rows.load().iter().find(|x| x.user == b.p.user).cloned().expect("slot row");
    row.sent.fetch_add(3, Ordering::Relaxed);
    tick_now(&r);
    let v = ask(&r.id, None);
    let c = cell(&v, &b.p.user, &a.st.track_id).expect("leak cell");
    assert_eq!(bits(c), GATE_LEAK | FLOW, "정:RULE-OPS-MATRIX packets left while nobody held the floor {c}");
}

#[test]
fn a_simulcast_viewer_tells_a_layer_that_stopped() {
    let _g = serial();
    let r = room(&tag("mx-sim"));
    let sp = sim_publisher(&r, "mx-a");
    let (v, _) = sim_viewer(&r, &sp.st, "mx-b");
    sending(&v.p.subscribe);
    v.t.ready(&r.id, v.t.arev(), common::clock::steady_ms());
    ask(&r.id, None);
    for l in 0..=2 {
        ingest(&sp, l, 0, true, 200);
    }
    tick_now(&r);
    let m = ask(&r.id, None);
    let c = cell(&m, &v.p.user, &sp.st.track_id).expect("cell");
    assert_eq!((c["layer"].as_u64(), c["cap"].as_u64(), bits(c) & (LAYER_GONE | LAYER_LOW)), (Some(2), Some(2), 0), "stand check — the top layer passes {c}");
    std::thread::sleep(Duration::from_millis(oxsfud::sim::INBAND_MS + 50));
    let end = std::time::Instant::now() + Duration::from_millis(LAYER_HOLD_MS + 300);
    let mut key = true;
    while std::time::Instant::now() < end {
        ingest(&sp, 0, 0, key, 200);
        key = false;
        tick_now(&r);
        std::thread::sleep(Duration::from_millis(200));
    }
    let m = ask(&r.id, None);
    let c = cell(&m, &v.p.user, &sp.st.track_id).expect("cell");
    assert_eq!((c["layer"].as_u64(), bits(c) & (LAYER_GONE | LAYER_LOW | FLOW)), (Some(0), LAYER_GONE | FLOW), "정:RULE-OPS-MATRIX the upper layers used to arrive and stopped {c}");
}

#[test]
fn the_watch_stops_when_nobody_reads() {
    let _g = serial();
    let r = room(&tag("mx-lease"));
    assert!(!watched(&r), "stand check — nobody watches a new room");
    let v = ask(&r.id, None);
    assert!(watched(&r), "정:RULE-OPS-MATRIX reading is watching");
    assert_eq!(v["lease_ms"], LEASE_MS);
    drive(async { tokio::time::sleep(Duration::from_millis(LEASE_MS + PERIOD_MS * 2 + 200)).await });
    assert!(!watched(&r), "S-sym-RULE-OPS-MATRIX-6 nobody read for the lease — the watch is gone");
    let again = ask(&r.id, v["cursor"].as_str());
    assert_eq!(again["truncated"], true, "정:RULE-OPS-MATRIX the memory of the old watch is not pretended");
}

#[test]
fn a_watched_room_goes_with_its_last_owner() {
    let _g = serial();
    let r = room(&tag("mx-gone"));
    ask(&r.id, None);
    drive(async { tokio::time::sleep(Duration::from_millis(PERIOD_MS + 200)).await });
    assert!(watched(&r), "stand check — the watch is running");
    let held = Arc::downgrade(&r);
    assert!(oxsfud::ops::sfu().expect("sfu").rooms.remove(&r), "stand check — the room left the room set");
    drop(r);
    assert!(held.upgrade().is_none(), "정:IMPL-ROOM-LIFE a running watch does not keep the removed room alive");
}

#[test]
fn an_unknown_room_is_refused() {
    let _g = serial();
    sfu();
    let mut e = Envelope::new(CallKind::Admin);
    e.method = Some("GET".into());
    e.path = Some("/admin/rooms/none/matrix".into());
    assert_eq!(oxsfud::ops::admin::handle(&e).expect_err("refused").code, 3001);
}
