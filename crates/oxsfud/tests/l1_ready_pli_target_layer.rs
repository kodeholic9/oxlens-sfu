// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-SUB-READY-GATE · 정:IMPL-SIM-SWITCH · model: claude-opus-5-5
//! 1층 동작 — `READY` 의 방 단위 키프레임 요청은 이 연결의 줄이 실제로 열린 전이중 영상에만 간다(닫힌 줄에 온 키프레임은 버려지고 다음 요청은 엔진 바닥 + 여유만큼 미뤄진다 — context 202612/20261230a). 시뮬캐스트 출처면 그 줄이 노리는 층 하나(상한 · 살아 있는 층)이고 층 셋에 다 청하지 않는다(선례 mediasoup 3.32.2 SimulcastProducerStreamManager RequestKeyFrameForTargetSpatialLayer · context 202612/20261216c N2). 그 줄이 아직 아무 층도 보내지 않았으면(재배정 리셋 뒤) 살아 있는 맨 아래 층도 함께 청한다 — 낮은 층부터 시작해 오른다(context 202612/20261218a 7절).

mod support;

use std::sync::atomic::Ordering;

use oxsfud::fwd::{LAYER_PAUSE, LAYER_TOP};
use oxsfud::rtcp::PLI_READY;
use oxsfud::sim::{LayerState, ready_layer, ready_layers};
use oxsig::msg::Kind;

use serde_json::json;

use support::*;

fn asked(sp: &SimPub) -> Vec<bool> {
    sp.layers.iter().map(|t| t.pli_want.load(Ordering::Acquire) & PLI_READY != 0).collect()
}

fn clear(sp: &SimPub) {
    for t in &sp.layers {
        t.pli_want.store(0, Ordering::Release);
    }
}

fn ready_now(conn: &oxsfud::link::Transport, room: &str) {
    conn.ready_owed.lock().expect("owed").push(room.to_string());
    oxsfud::ops::media::ready_owed(conn);
}

#[test]
fn ready_asks_a_keyframe_on_the_layer_the_subscriber_aims_at_only() {
    let _g = serial();
    let r = room(&tag("rtl"));
    let sp = sim_publisher(&r, "rtl-pub");
    for rid in 0..=oxsfud::fwd::LAYER_TOP {
        ingest(&sp, rid, 0, true, 600);
    }
    let (v, row) = sim_viewer(&r, &sp.st, "rtl-v");
    v.t.ready(&r.id, v.t.arev(), common::clock::steady_ms());
    clear(&sp);
    ready_now(&v.p.subscribe, &r.id);
    assert_eq!(asked(&sp), vec![false, false, true], "S-sym-IMPL-SUB-READY-GATE-5⑤ 정:IMPL-SUB-READY-GATE a newcomer's row (first load · nothing sent yet) gets its aim only — a first load does not start low");
    row.lstate.store(LayerState { layer: LAYER_PAUSE, target: LAYER_TOP, since: 0, start: oxsfud::sim::Start::Low }.pack(), Ordering::Release);
    clear(&sp);
    ready_now(&v.p.subscribe, &r.id);
    assert_eq!(asked(&sp), vec![true, false, true], "S-sym-IMPL-SUB-READY-GATE-5① 정:IMPL-SUB-READY-GATE a row reset by the reassign (another source before) gets the live bottom layer too — it starts low and climbs to the aim (top · no cap) · m is not asked");
    row.lstate.store(LayerState { layer: LAYER_TOP, target: LAYER_TOP, since: 0, start: oxsfud::sim::Start::Aim }.pack(), Ordering::Release);
    clear(&sp);
    ready_now(&v.p.subscribe, &r.id);
    assert_eq!(asked(&sp), vec![false, false, true], "S-sym-IMPL-SUB-READY-GATE-4① 정:IMPL-SUB-READY-GATE a row already sending gets one layer — the one it aims at — not every layer of the simulcast source");
    row.cap.store(1, Ordering::Release);
    clear(&sp);
    ready_now(&v.p.subscribe, &r.id);
    assert_eq!(asked(&sp), vec![false, true, false], "S-sym-IMPL-SUB-READY-GATE-4① a row capped at m gets its READY keyframe on m");
    let (o, _orow) = sim_viewer(&r, &sp.st, "rtl-o");
    o.t.ready(&r.id, o.t.arev(), common::clock::steady_ms());
    clear(&sp);
    ready_now(&o.p.subscribe, &r.id);
    assert_eq!(asked(&sp), vec![false, false, true], "S-sym-IMPL-SUB-READY-GATE-5⑤ a second newcomer's row (enter gives it the source · first load) gets its aim only");
}

fn ready_at(v: &Sub, room: &str, arev: u64) {
    let body = json!({ "room_id": room, "join_id": format!("j-{room}"), "arev": arev });
    let res = oxsfud::ops::media::ready(&ctx_of(&v.p), &body);
    assert!(res.is_ok(), "stand check — READY accepted: {res:?}");
}

fn pause(v: &Sub, track: &str, on: bool) -> u64 {
    assert!(v.t.set_pref(track, None, Some(on)), "stand check — the pause preference changed");
    oxsfud::ops::media::resync_peer(&v.p, false);
    v.t.arev()
}

fn two_sources(name: &str) -> (std::sync::Arc<oxsfud::room::Room>, SimPub, SimPub) {
    let r = room(&tag(name));
    let a = sim_publisher(&r, &format!("{name}-a"));
    let b = sim_publisher(&r, &format!("{name}-b"));
    for sp in [&a, &b] {
        for rid in 0..=LAYER_TOP {
            ingest(sp, rid, 0, true, 600);
        }
    }
    (r, a, b)
}

#[test]
fn ready_asks_only_sources_whose_row_it_has_opened() {
    let _g = serial();
    let (r, a, b) = two_sources("rop");
    let (v, _) = sim_viewer(&r, &a.st, "rop-v");
    sending(&v.p.subscribe);
    let one = pause(&v, &b.st.track_id, true);
    ready_at(&v, &r.id, one);
    clear(&a);
    clear(&b);
    let off = pause(&v, &a.st.track_id, true);
    ready_at(&v, &r.id, off);
    assert_eq!((asked(&a), asked(&b)), (vec![false; 3], vec![false; 3]), "S-sym-IMPL-SUB-READY-GATE-6① 정:IMPL-SUB-READY-GATE a paused source has no row — READY asks nothing of it");
    let on = pause(&v, &b.st.track_id, false);
    assert!(on > off, "stand check — the resume took a new table revision");
    let row = row_of(&v.t, Kind::Video, &b.st.track_id);
    assert_eq!(oxsfud::fwd::row_gate(&b.st, &row), Some("row_gate"), "stand check — the new row is loaded and still shut");
    ready_at(&v, &r.id, off);
    assert_eq!(asked(&b), vec![false; 3], "S-sym-IMPL-SUB-READY-GATE-6② 정:IMPL-SUB-READY-GATE a READY of an older table does not open the row — it asks nothing: the keyframe would be dropped at the shut row and the next ask waits out the engine floor");
    ready_at(&v, &r.id, on);
    assert_eq!(oxsfud::fwd::row_gate(&b.st, &row), None, "stand check — this READY opened the row");
    assert!(asked(&b)[LAYER_TOP as usize], "S-sym-IMPL-SUB-READY-GATE-6③ 정:IMPL-SUB-READY-GATE the READY that opens the row asks its keyframe");
}

#[test]
fn ready_reads_the_row_of_its_own_connection() {
    let _g = serial();
    let (r, a, _b) = two_sources("rown");
    let (v, _) = sim_viewer(&r, &a.st, "rown-v");
    ready_at(&v, &r.id, v.t.arev());
    let o = subscriber_as(&v.p.user, "rown-sid-2");
    enter(&o.p, &r);
    let row = row_of(&o.t, Kind::Video, &a.st.track_id);
    sending(&o.p.subscribe);
    clear(&a);
    ready_at(&o, &r.id, 0);
    assert!(oxsfud::fwd::row_gate(&a.st, &row).is_some(), "stand check — the row of the same user's new connection is still shut");
    assert_eq!(asked(&a), vec![false; 3], "S-sym-IMPL-SUB-READY-GATE-6④ 정:IMPL-SUB-READY-GATE an open row left by the same user's old connection does not count");
}

#[test]
fn a_deferred_ready_asks_the_rows_open_when_the_path_comes_up() {
    let _g = serial();
    let (r, a, b) = two_sources("rdef");
    let (v, _) = sim_viewer(&r, &a.st, "rdef-v");
    pause(&v, &b.st.track_id, true);
    ready_at(&v, &r.id, v.t.arev());
    clear(&a);
    clear(&b);
    let on = pause(&v, &b.st.track_id, false);
    sending(&v.p.subscribe);
    oxsfud::ops::media::ready_owed(&v.p.subscribe);
    assert_eq!((asked(&a)[LAYER_TOP as usize], asked(&b)), (true, vec![false; 3]), "S-sym-IMPL-SUB-READY-GATE-6⑤ 정:IMPL-SUB-READY-GATE the deferred READY asks the open row and leaves the row shut since");
    ready_at(&v, &r.id, on);
    assert!(asked(&b)[LAYER_TOP as usize], "S-sym-IMPL-SUB-READY-GATE-6③ the READY that opens that row asks it");
}

#[test]
fn ready_layer_falls_to_a_layer_that_is_there() {
    assert_eq!(ready_layer(LAYER_TOP, 0b111, 0b111), Some(2), "S-sym-IMPL-SUB-READY-GATE-4① no cap — top");
    assert_eq!(ready_layer(1, 0b111, 0b111), Some(1), "S-sym-IMPL-SUB-READY-GATE-4① the row's aim");
    assert_eq!(ready_layer(LAYER_TOP, 0b001, 0b111), Some(0), "S-sym-IMPL-SUB-READY-GATE-4② top is not live — the live layer below");
    assert_eq!(ready_layer(LAYER_TOP, 0, 0b011), Some(1), "S-sym-IMPL-SUB-READY-GATE-4② nothing live yet — the highest published layer");
    assert_eq!(ready_layer(LAYER_PAUSE, 0b111, 0b111), Some(2), "S-sym-IMPL-SUB-READY-GATE-4② a paused aim does not drop the READY keyframe — top");
    assert_eq!(ready_layer(LAYER_TOP, 0, 0), None, "no layer published — nothing to ask");
}

#[test]
fn a_fresh_row_asks_the_bottom_layer_and_its_aim() {
    assert_eq!(ready_layers(LAYER_TOP, true, 0b111, 0b111), vec![0, 2], "S-sym-IMPL-SUB-READY-GATE-5① fresh row — the live bottom and the aim");
    assert_eq!(ready_layers(LAYER_TOP, false, 0b111, 0b111), vec![2], "S-sym-IMPL-SUB-READY-GATE-4① a row already sending — the aim only");
    assert_eq!(ready_layers(1, true, 0b110, 0b111), vec![1], "S-sym-IMPL-SUB-READY-GATE-5② the bottom live layer is the aim — one request");
    assert_eq!(ready_layers(0, true, 0b111, 0b111), vec![0], "S-sym-IMPL-SUB-READY-GATE-5② a row capped at l — one request");
    assert_eq!(ready_layers(LAYER_TOP, true, 0b101, 0b111), vec![0, 2], "S-sym-IMPL-SUB-READY-GATE-5① two live layers — l and h");
    assert_eq!(ready_layers(LAYER_TOP, true, 0, 0b110), vec![1, 2], "S-sym-IMPL-SUB-READY-GATE-5④ nothing live yet — the lowest and the highest published");
    assert_eq!(ready_layers(LAYER_PAUSE, true, 0b111, 0b111), vec![2], "S-sym-IMPL-SUB-READY-GATE-5③ a paused aim — top only, no bottom");
    assert_eq!(ready_layers(LAYER_TOP, false, 0, 0), Vec::<u8>::new(), "no layer published — nothing to ask");
}
