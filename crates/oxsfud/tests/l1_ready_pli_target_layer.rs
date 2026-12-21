// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-SUB-READY-GATE · 정:IMPL-SIM-SWITCH · model: claude-opus-5-5
//! 1층 동작 — `READY` 의 방 단위 키프레임 요청은 시뮬캐스트 출처마다 그 구독자가 노릴 층 하나에만 간다: 그 출처를 실은 내 줄이 있으면 그 줄이 노리는 층(상한 · 살아 있는 층), 없으면 살아 있는 맨 위 층 · 층 셋에 다 청하지 않는다(선례 mediasoup 3.32.2 SimulcastProducerStreamManager RequestKeyFrameForTargetSpatialLayer · context 202612/20261216c N2). 그 줄이 아직 아무 층도 보내지 않았으면(재배정 리셋 뒤) 살아 있는 맨 아래 층도 함께 청한다 — 낮은 층부터 시작해 오른다(context 202612/20261218a 7절).

mod support;

use std::sync::atomic::Ordering;

use oxsfud::fwd::{LAYER_PAUSE, LAYER_TOP};
use oxsfud::rtcp::PLI_READY;
use oxsfud::sim::{LayerState, ready_layer, ready_layers};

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
    clear(&sp);
    ready_now(&o.p.subscribe, &r.id);
    assert_eq!(asked(&sp), vec![false, false, true], "S-sym-IMPL-SUB-READY-GATE-5⑤ a second newcomer's row (enter gives it the source · first load) gets its aim only");
}

#[test]
fn ready_layer_falls_to_a_layer_that_is_there() {
    assert_eq!(ready_layer(None, 0b111, 0b111), Some(2), "S-sym-IMPL-SUB-READY-GATE-4② no row — top");
    assert_eq!(ready_layer(Some(1), 0b111, 0b111), Some(1), "S-sym-IMPL-SUB-READY-GATE-4① the row's aim");
    assert_eq!(ready_layer(None, 0b001, 0b111), Some(0), "S-sym-IMPL-SUB-READY-GATE-4② top is not live — the live layer below");
    assert_eq!(ready_layer(None, 0, 0b011), Some(1), "S-sym-IMPL-SUB-READY-GATE-4② nothing live yet — the highest published layer");
    assert_eq!(ready_layer(Some(oxsfud::fwd::LAYER_PAUSE), 0b111, 0b111), Some(2), "S-sym-IMPL-SUB-READY-GATE-4② a paused aim does not drop the READY keyframe — top");
    assert_eq!(ready_layer(None, 0, 0), None, "no layer published — nothing to ask");
}

#[test]
fn a_fresh_row_asks_the_bottom_layer_and_its_aim() {
    assert_eq!(ready_layers(Some(LAYER_TOP), true, 0b111, 0b111), vec![0, 2], "S-sym-IMPL-SUB-READY-GATE-5① fresh row — the live bottom and the aim");
    assert_eq!(ready_layers(Some(LAYER_TOP), false, 0b111, 0b111), vec![2], "S-sym-IMPL-SUB-READY-GATE-4① a row already sending — the aim only");
    assert_eq!(ready_layers(Some(1), true, 0b110, 0b111), vec![1], "S-sym-IMPL-SUB-READY-GATE-5② the bottom live layer is the aim — one request");
    assert_eq!(ready_layers(Some(0), true, 0b111, 0b111), vec![0], "S-sym-IMPL-SUB-READY-GATE-5② a row capped at l — one request");
    assert_eq!(ready_layers(Some(LAYER_TOP), true, 0b101, 0b111), vec![0, 2], "S-sym-IMPL-SUB-READY-GATE-5① two live layers — l and h");
    assert_eq!(ready_layers(Some(LAYER_TOP), true, 0, 0b110), vec![1, 2], "S-sym-IMPL-SUB-READY-GATE-5④ nothing live yet — the lowest and the highest published");
    assert_eq!(ready_layers(Some(LAYER_PAUSE), true, 0b111, 0b111), vec![2], "S-sym-IMPL-SUB-READY-GATE-5③ a paused aim — top only, no bottom");
    assert_eq!(ready_layers(None, true, 0b111, 0b111), vec![2], "S-sym-IMPL-SUB-READY-GATE-4② no row — top only");
    assert_eq!(ready_layers(None, false, 0, 0), Vec::<u8>::new(), "no layer published — nothing to ask");
}
