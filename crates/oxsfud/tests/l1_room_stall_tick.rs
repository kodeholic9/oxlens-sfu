// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-ROOM-STALL · 정:RULE-FWD-STEPS · 정:RULE-SIM-TICK · model: claude-opus-5-5
//! 1층 — 정체 판정의 틱 판정(순수 함수 `stall_tick`): 처음 본 줄은 창만 연다 · 시작점 앞에서 연 창은 버리고 새로 연다 · 반 주기(2,500ms) 문턱 전에는 창을 그대로 둔다 · 문턱을 넘긴 첫 틱에서 송신 계수를 견준다 · 슬롯 줄은 화자 RTP 가 창 안에 있을 때만 정체다 · 감지 상한은 멎은 뒤 2주기 · 자격은 전달과 같은 판정 — 서버가 스스로 멈춘 층(자동 `Pause` 목표)은 판정 밖이고 그 줄은 전달도 흘리지 않는다(context 202612/20261210c 수리 M4 — U2-18 · U2-19).

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use oxsfud::fwd::{LAYER_PAUSE, LAYER_TOP};
use oxsfud::ops::timers::{STALL_MS, stall_tick};
use oxsfud::r#pub::{PubStream, PubTrack, StreamInit};
use oxsfud::sim::LayerState;
use oxsig::msg::{Duplex, Kind};
use serde_json::json;

use support::*;

#[test]
fn a_tick_opens_waits_half_a_period_and_then_compares_the_counter() {
    let t0 = 1_000_000;
    assert_eq!(stall_tick(None, 7, t0, t0 - 10, None), (false, (7, t0)), "정:IMPL-ROOM-STALL a row seen for the first time only opens its window");
    assert_eq!(stall_tick(Some((7, t0 - 100)), 7, t0, t0 - 50, None), (false, (7, t0)), "정:IMPL-ROOM-STALL a window opened before the start point is dropped and opened anew");
    let half = STALL_MS / 2;
    assert_eq!(stall_tick(Some((7, t0)), 7, t0 + half - 1, t0, None), (false, (7, t0)), "정:IMPL-ROOM-STALL before half a period the window stays — an early tick does not judge");
    assert_eq!(stall_tick(Some((7, t0)), 7, t0 + half, t0, None), (true, (7, t0 + half)), "정:IMPL-ROOM-STALL the first tick past half a period compares — a counter that did not move is a stall");
    assert_eq!(stall_tick(Some((7, t0)), 9, t0 + STALL_MS, t0, None), (false, (9, t0 + STALL_MS)), "정:IMPL-ROOM-STALL a counter that moved is no stall — the window opens again from the tick");
}

#[test]
fn a_slot_row_is_a_stall_only_when_the_speaker_spoke_inside_the_window() {
    let (t0, now) = (1_000_000, 1_000_000 + STALL_MS);
    let judge = |rtp| stall_tick(Some((7, t0)), 7, now, t0, Some(rtp)).0;
    assert!(!judge(0), "정:IMPL-ROOM-STALL no speaker RTP yet (right after the grant) — not a stall");
    assert!(!judge(t0), "정:IMPL-ROOM-STALL the speaker's last RTP is not inside the window — a silent speaker is the floor's business");
    assert!(judge(t0 + 1), "정:IMPL-ROOM-STALL the speaker's RTP passed the gate inside the window and nothing went down — a stall");
}

#[test]
fn a_stopped_counter_is_detected_within_two_periods_even_with_early_ticks() {
    let start = 0;
    let stop = 7_000;
    let mut win = None;
    let mut fired = None;
    let mut tick = 0;
    for k in 0..10 {
        tick = if k % 2 == 0 { k * STALL_MS } else { k * STALL_MS - 1 };
        let sent = tick.min(stop) / 10;
        let (fire, next) = stall_tick(win, sent, tick, start, None);
        win = Some(next);
        if fire {
            fired = Some(tick);
            break;
        }
    }
    let at = fired.unwrap_or_else(|| panic!("정:IMPL-ROOM-STALL a stopped counter is detected (last tick {tick})"));
    assert!(at > stop && at - stop <= 2 * STALL_MS, "정:IMPL-ROOM-STALL detection bound — at most two periods after the counter stopped, early ticks included (stop {stop} · detected {at})");
}

fn sim_stream(p: &oxsfud::link::Peer, room: &str) -> (Arc<PubStream>, Arc<PubTrack>) {
    let s = sfu();
    let st = PubStream::new(StreamInit {
        track_id: tag("stl-sim"),
        user: p.user.clone(),
        session: p.session.clone(),
        kind: Kind::Video,
        mid: "9".into(),
        pt: 102,
        rtx_pt: Some(103),
        codec: Some("H264".into()),
        fmtp: Some("packetization-mode=1;profile-level-id=42e01f".into()),
        source: None,
        simulcast: true,
        duplex: Duplex::Full,
        room: room.into(),
        ssrc: 0,
        rtx_ssrc: None,
    });
    s.tracks.lock().expect("tracks").insert(st.track_id.clone(), st.clone());
    s.pubs.ctx(&p.user).streams.lock().expect("streams").insert(st.track_id.clone(), st.clone());
    let t = PubTrack::new(st.clone(), 0x0b0a_0001, None, Some(0), &p.publish);
    st.tracks.lock().expect("tracks").push(t.clone());
    st.listed.store(true, Ordering::Release);
    (st, t)
}

#[test]
fn a_row_the_server_paused_by_itself_is_out_of_the_judgement_and_is_not_forwarded() {
    let _g = serial();
    let r = room(&tag("stl"));
    let v = subscriber(&tag("stl-v"));
    enter(&v.p, &r);
    let p = subscriber(&tag("stl-p"));
    enter(&p.p, &r);
    oxsfud::aff::set_pub_room(&p.p, Some(&r.id));
    let (st, t) = sim_stream(&p.p, &r.id);
    oxsfud::ops::media::resync_peer(&v.p, false);
    assert!(holds(&v.t, &st.track_id, &r.id), "stand check — the subscriber loads the simulcast video");
    let body = json!({ "room_id": r.id, "join_id": format!("j-{}", r.id), "arev": v.t.arev() });
    assert!(oxsfud::ops::media::ready(&ctx_of(&v.p), &body).is_ok(), "stand check — READY opens the subscriber's gate");
    st.first_rtp_ms.store(common::now_ms(), Ordering::Release);
    let row = row_of(&v.t, Kind::Video, &st.track_id);
    let now = common::now_ms();
    row.lstate.store(LayerState { layer: 0, target: 0, since: now }.pack(), Ordering::Release);
    assert!(oxsfud::ops::timers::eligible_from(&r, &st.track_id, &row, now).is_some(), "positive control — a flowing simulcast row is judged for stall");
    row.auto_cap.store(LAYER_PAUSE, Ordering::Release);
    assert!(
        !oxsfud::sim::admit(&row, &t, true, now),
        "stand check — the forwarding path does not send on a row whose automatic layer target is Pause"
    );
    row.lstate.store(LayerState { layer: 0, target: 0, since: now }.pack(), Ordering::Release);
    assert!(
        oxsfud::ops::timers::eligible_from(&r, &st.track_id, &row, now).is_none(),
        "정:IMPL-ROOM-STALL 「오탐 방지」 a row whose automatic layer target is Pause is out of the judgement before the next packet moves its layer state — the server stopped that flow itself"
    );
    row.auto_cap.store(LAYER_TOP, Ordering::Release);
    assert!(oxsfud::ops::timers::eligible_from(&r, &st.track_id, &row, now).is_some(), "정:IMPL-ROOM-STALL lifting the automatic Pause brings the row back into the judgement");
    oxsfud::gc::leave(&v.p, &r.id, oxsfud::gc::Why::Leave, false);
    oxsfud::gc::leave(&p.p, &r.id, oxsfud::gc::Why::Leave, false);
}
