// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-ROOM-STALL · 연:PUB.op.TRACK_SET · model: claude-opus-5-5
//! 1층 — 발행자가 `muted` 로 알린 전이중 트랙의 줄은 정체 판정 밖이다(알리고 멈춘 흐름 — 음소거 중 캡처를 멈춘 카메라는 RTP 0 이 정상) · 풀면 다시 판정 안이다 · 대조군: 같은 줄이 음소거 전에는 판정 안이다.

mod support;

use std::sync::atomic::Ordering;

use oxsig::msg::{Duplex, Kind};
use serde_json::json;

use support::*;

#[test]
fn a_muted_full_video_row_is_not_judged_for_stall() {
    let _g = serial();
    let r = room(&tag("rsm"));
    let v = subscriber(&tag("rsm-v"));
    enter(&v.p, &r);
    let p = subscriber(&tag("rsm-p"));
    enter(&p.p, &r);
    oxsfud::aff::set_pub_room(&p.p, Some(&r.id));
    let (sv, _) = published(&p.p, &r.id, Kind::Video, Duplex::Full);
    list(&sv, true);
    oxsfud::ops::media::resync_peer(&v.p, false);
    assert!(holds(&v.t, &sv.track_id, &r.id), "stand check — the subscriber loads the full video");
    let body = json!({ "room_id": r.id, "join_id": format!("j-{}", r.id), "arev": v.t.arev() });
    assert!(oxsfud::ops::media::ready(&ctx_of(&v.p), &body).is_ok(), "stand check — READY opens the subscriber's gate");
    sv.first_rtp_ms.store(oxsfud::fwd::rt::steady_ms(), Ordering::Release);
    let row = row_of(&v.t, Kind::Video, &sv.track_id);
    let now = oxsfud::fwd::rt::steady_ms();
    assert!(oxsfud::ops::timers::eligible_from(&r, &sv.track_id, &row, &v.p.user, now).is_some(), "S-sym-IMPL-ROOM-STALL-5 positive control — the unmuted full video row is judged for stall");
    let set = |m: bool| oxsfud::ops::media::track_set(&ctx_of(&p.p), &json!({ "room_id": r.id, "join_id": format!("j-{}", r.id), "track_id": sv.track_id, "muted": m }));
    assert!(set(true).is_ok(), "stand check — TRACK_SET muted true is accepted");
    assert!(oxsfud::ops::timers::eligible_from(&r, &sv.track_id, &row, &v.p.user, now).is_none(), "S-sym-IMPL-ROOM-STALL-5 a row of a track its publisher announced muted is out of the stall judgement — no sync_required while the camera is stopped");
    assert!(set(false).is_ok(), "stand check — TRACK_SET muted false is accepted");
    assert!(oxsfud::ops::timers::eligible_from(&r, &sv.track_id, &row, &v.p.user, now).is_some(), "S-sym-IMPL-ROOM-STALL-5 unmuting brings the row back into the stall judgement");
}
