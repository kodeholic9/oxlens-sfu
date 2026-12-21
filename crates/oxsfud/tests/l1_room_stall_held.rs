// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-ROOM-STALL · 정:RULE-FWD-STEPS · 정:RULE-SIM-TICK · model: claude-opus-5-5
//! 1층 — 정체 판정의 자격은 전달과 같은 판정이다: 서버가 스스로 멈춘 층(자동 `Pause` 목표)은 판정 밖이고 그 줄은 전달도 흘리지 않는다 · 풀면 판정 안이다(context 202612/20261210c 수리 M4 — U2-18).

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use oxsfud::fwd::{LAYER_PAUSE, LAYER_TOP};
use oxsfud::r#pub::{PubStream, PubTrack, StreamInit};
use oxsfud::sim::LayerState;
use oxsig::msg::{Duplex, Kind};
use serde_json::json;

use support::*;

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
        red_pt: None,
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
    st.first_rtp_ms.store(common::clock::steady_ms(), Ordering::Release);
    let row = row_of(&v.t, Kind::Video, &st.track_id);
    let now = common::clock::steady_ms();
    row.lstate.store(LayerState { layer: 0, target: 0, since: now, start: oxsfud::sim::Start::Aim }.pack(), Ordering::Release);
    assert!(oxsfud::ops::timers::eligible_from(&r, &st.track_id, &row, &v.p.user, now).is_some(), "positive control — a flowing simulcast row is judged for stall");
    row.auto_cap.store(LAYER_PAUSE, Ordering::Release);
    assert!(
        !oxsfud::sim::admit(&row, &t, true, now),
        "stand check — the forwarding path does not send on a row whose automatic layer target is Pause"
    );
    row.lstate.store(LayerState { layer: 0, target: 0, since: now, start: oxsfud::sim::Start::Aim }.pack(), Ordering::Release);
    assert!(
        oxsfud::ops::timers::eligible_from(&r, &st.track_id, &row, &v.p.user, now).is_none(),
        "정:IMPL-ROOM-STALL 「오탐 방지」 a row whose automatic layer target is Pause is out of the judgement before the next packet moves its layer state — the server stopped that flow itself"
    );
    row.auto_cap.store(LAYER_TOP, Ordering::Release);
    assert!(oxsfud::ops::timers::eligible_from(&r, &st.track_id, &row, &v.p.user, now).is_some(), "정:IMPL-ROOM-STALL lifting the automatic Pause brings the row back into the judgement");
    oxsfud::gc::leave(&v.p, &r.id, oxsfud::gc::Why::Leave, false);
    oxsfud::gc::leave(&p.p, &r.id, oxsfud::gc::Why::Leave, false);
}
