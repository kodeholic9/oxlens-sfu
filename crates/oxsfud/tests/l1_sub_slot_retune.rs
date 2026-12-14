// author: kodeholic (powered by Claude)
// spec: v1.12 · 정:IMPL-SUB-TABLE · 연:RULE-SUB-FILL · 연:RULE-ROOM-BUDGET-SPLIT · 연:RULE-SUB-TABLE-SERVER · model: claude-opus-5-5
//! 1층 구독 표 — 슬롯 줄도 채우는 순서 셋(①같은 부류 · kind 의 빈 줄(코덱과 상관없이) ②새 줄(슬롯 몫 안) ③몫이 찼으면 `4005`): H264 방 20 을 든 채 하나 나가고 VP8 방에 들면 `4005` 없이 비운 줄을 그대로 쓰고 줄은 40 그대로 · 몫이 남아도 빈 줄이 먼저 · 줄의 SDP 재료(표의 코덱 목록)는 그대로다(context 202611/20261124b 이슈 I3 · 202612/20261214b 안 B).

mod support;

use std::sync::Arc;

use common::envelope::CallKind;
use oxsfud::ops;
use oxsfud::room::Room;
use oxsig::msg::{Kind, MlineEntry};
use serde_json::{Value, json};

use support::*;

fn create(id: &str, video: &str) -> Arc<Room> {
    let mut e = envelope(CallKind::CreateRoom, None, None);
    e.body = json!({ "room_id": id, "name": id, "media_codecs": { "video": video } });
    let res = drive(ops::rooms::create(&e));
    assert!(res.is_ok(), "stand check — create {id}: {res:?}");
    sfu().rooms.get(id).expect("stand check — the created room is in the room set")
}

fn join(u: &Sub, r: &Room) -> Result<Value, oxsig::Failure> {
    ops::rooms::join(&ctx_of(&u.p), &json!({ "room_id": r.id }))
}

fn leave(u: &Sub, r: &Room) {
    assert!(ops::rooms::leave(&ctx_of(&u.p), &json!({ "room_id": r.id })).is_ok(), "stand check — leave {}", r.id);
}

fn lines(u: &Sub) -> Vec<MlineEntry> {
    u.t.snapshot("l1").mlines
}

fn video_of(u: &Sub, room: &str) -> Option<MlineEntry> {
    lines(u).into_iter().find(|m| m.kind == Kind::Video && m.room_id.as_deref() == Some(room))
}

#[test]
fn a_vp8_room_after_twenty_h264_rooms_less_one_retunes_the_free_slot_row() {
    let _g = serial();
    assert_eq!(sfu().policy.media.slot_mid_reserve, 40, "stand check — the policy default slot share is 40");
    let u = subscriber(&tag("sret-u"));
    let rooms: Vec<Arc<Room>> = (0..20).map(|i| create(&tag(&format!("sret-h{i}")), "H264")).collect();
    for r in &rooms {
        assert!(join(&u, r).is_ok(), "stand check — H264 room {} joins inside the slot share", r.id);
    }
    assert_eq!(lines(&u).len(), 40, "stand check — twenty slot rooms load forty slot rows");
    let codecs = u.t.snapshot("l1").codecs;
    let freed = video_of(&u, &rooms[7].id).expect("stand check — the room to leave has a video slot row");
    leave(&u, &rooms[7]);
    let arev = u.t.arev();
    let vp8 = create(&tag("sret-v"), "VP8");
    let got = join(&u, &vp8);
    assert!(got.is_ok(), "정:IMPL-SUB-TABLE with the slot share full and a free slot row, a VP8 room joins without 4005: {got:?}");
    assert_eq!(lines(&u).len(), 40, "정:IMPL-SUB-TABLE no new row past the share — the free slot rows are reused (40 stays 40)");
    let row = video_of(&u, &vp8.id).expect("정:IMPL-SUB-TABLE the VP8 room's video is loaded on a slot row");
    assert_eq!(row.mid, freed.mid, "정:IMPL-SUB-TABLE the VP8 video takes the freed slot row (mid {}), got mid {}", freed.mid, row.mid);
    assert_eq!((row.ssrc, row.rtx_ssrc, row.stream_id.clone()), (freed.ssrc, freed.rtx_ssrc, freed.stream_id.clone()), "연:RULE-SUB-TABLE-SERVER the reused row keeps its SDP material");
    assert_eq!(u.t.snapshot("l1").codecs, codecs, "연:RULE-SUB-TABLE-SERVER the codec list is the connection's — no retune, no SDP change");
    assert!(codecs.video.iter().any(|c| c.codec == "VP8") && codecs.video.iter().any(|c| c.codec == "H264"), "연:SUB.type.MlineTable the slot rows carry both video codecs: {codecs:?}");
    assert!(u.t.arev() > arev, "정:IMPL-SUB-TABLE loading the row is a table change (arev rises)");
}

#[test]
fn with_share_left_a_new_slot_row_comes_before_retuning_a_free_one() {
    let _g = serial();
    let u = subscriber_slots(&tag("sret-n"), &tag("sid-sret-n"), 10);
    let a = create(&tag("sret-na"), "H264");
    let b = create(&tag("sret-nb"), "H264");
    assert!(join(&u, &a).is_ok() && join(&u, &b).is_ok(), "stand check — two H264 rooms join");
    let freed = video_of(&u, &b.id).expect("stand check — the room to leave has a video slot row");
    leave(&u, &b);
    let vp8 = create(&tag("sret-nv"), "VP8");
    assert!(join(&u, &vp8).is_ok(), "stand check — the VP8 room joins with share left");
    let row = video_of(&u, &vp8.id).expect("stand check — the VP8 video is loaded");
    assert_eq!(row.mid, freed.mid, "정:IMPL-SUB-TABLE ① before ② — even with share left the VP8 video takes the freed row whatever its earlier codec: {row:?}");
    assert_eq!(lines(&u).len(), 4, "정:IMPL-SUB-TABLE ① empty rows first — the freed audio and video rows are both reused (no new row)");
}

#[test]
fn with_the_share_full_and_no_free_slot_row_the_join_is_still_mid_limit() {
    let _g = serial();
    let u = subscriber_slots(&tag("sret-f"), &tag("sid-sret-f"), 4);
    let a = create(&tag("sret-fa"), "H264");
    let b = create(&tag("sret-fb"), "H264");
    assert!(join(&u, &a).is_ok() && join(&u, &b).is_ok(), "stand check — two H264 rooms fill a share of four");
    let before = (lines(&u), u.t.snapshot("l1").codecs);
    let vp8 = create(&tag("sret-fv"), "VP8");
    let f = join(&u, &vp8).expect_err("정:IMPL-SUB-TABLE ③ needs a free row — none is free, the join is refused");
    assert_eq!(f.code, 4005, "정:IMPL-SUB-TABLE ③ with no free slot row the share still refuses with 4005: {f:?}");
    assert_eq!(f.details, Some(json!({ "limit": 4, "current": 4 })), "정:IMPL-SUB-TABLE ③ details are slot row counts: {f:?}");
    assert_eq!((lines(&u), u.t.snapshot("l1").codecs), before, "정:IMPL-SUB-TABLE ③ a refused join changes nothing");
}
