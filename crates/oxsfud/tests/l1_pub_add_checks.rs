// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:RULE-PUB-PUBLISH-PROC · 연:PUB.type.PublishTrack · 연:PUB.op.PUBLISH_TRACKS · 연:PUB.op.TRACK_SET · 연:PUB.S.set_3011 · 연:PUB.S.set_noop · 연:PUB.S.set_3002 · 연:PUB.S.rx_3002 · 연:RULE-PUB-REMOVE-FORM · 정:IMPL-PUB-ADD · 정:IMPL-PUB-TRACK-SET · model: claude-opus-5-5
//! 1층 발행 길목 — 항목 검사(`ssrc` ↔ `simulcast` · 반이중 시뮬캐스트 · audio 코덱) · 전체 거절은 아무것도 남기지 않는다(같은 mid 다시 낸 항목의 거절도) · `TRACK_SET` 실패 차례(3011 이 noop 앞 · 3006 · 1007) · 트랙을 그 트랙의 방이 아닌 방으로 지목하면 3002 이고 아무것도 바뀌지 않는다(반이중은 흐르는 발행 방 · 방을 잃은 반이중은 들어가 있는 방).

mod support;

use std::sync::atomic::Ordering;

use oxsfud::ops;
use oxsig::msg::{Duplex, Kind};
use serde_json::{Value, json};

use support::*;

const H264: &str = "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f";

fn jid(r: &str) -> String {
    format!("j-{r}")
}

fn add(p: &oxsfud::link::Peer, room: &str, tracks: Value) -> Result<Value, oxsig::Failure> {
    ops::media::publish(&ctx_of(p), &json!({ "room_id": room, "join_id": jid(room), "rid_extmap_id": 10, "mid_extmap_id": 4, "tracks": tracks }))
}

fn active(user: &str) -> usize {
    sfu().pubs.get(user).map(|x| x.active()).unwrap_or(0)
}

fn code(r: &Result<Value, oxsig::Failure>) -> Option<u16> {
    r.as_ref().err().map(|f| f.code)
}

#[test]
fn item_shape_checks_refuse_the_whole_request() {
    let _g = serial();
    let r = room(&tag("chk"));
    let u = subscriber(&tag("chk-u"));
    enter(&u.p, &r);
    oxsfud::aff::set_pub_room(&u.p, Some(&r.id));
    let cases = [
        (json!([{ "kind": "video", "ssrc": 0, "mid": "1", "pt": 96, "codec": "H264", "fmtp": H264 }]), 1003, "연:PUB.type.PublishTrack 시뮬캐스트가 아닌데 ssrc 0"),
        (json!([{ "kind": "audio", "ssrc": 0, "mid": "1", "pt": 111 }]), 1003, "연:PUB.type.PublishTrack audio 도 ssrc 0 이면 1003"),
        (json!([{ "kind": "video", "ssrc": 77, "mid": "1", "pt": 96, "codec": "H264", "fmtp": H264, "simulcast": true }]), 1003, "연:PUB.type.PublishTrack simulcast:true 인데 ssrc ≠ 0"),
        (json!([{ "kind": "video", "ssrc": 0, "mid": "1", "pt": 96, "codec": "H264", "fmtp": H264, "simulcast": true, "duplex": "half" }]), 1003, "연:PUB.type.PublishTrack 반이중은 시뮬캐스트가 없다"),
        (json!([{ "kind": "audio", "ssrc": 5, "mid": "1", "pt": 0, "codec": "PCMU" }]), 1006, "연:RULE-PUB-PUBLISH-PROC audio 도 방 코덱과 같아야 한다"),
        (
            json!([{ "kind": "audio", "ssrc": 6, "mid": "2", "pt": 111, "codec": "opus" }, { "kind": "video", "ssrc": 0, "mid": "3", "pt": 96, "codec": "H264", "fmtp": H264 }]),
            1003,
            "연:RULE-PUB-PUBLISH-PROC 뒤 항목 하나가 걸리면 앞 항목도 안 받는다",
        ),
    ];
    for (tracks, want, why) in cases {
        let before = active(&u.p.user);
        let res = add(&u.p, &r.id, tracks);
        assert_eq!(code(&res), Some(want), "{why}: {res:?}");
        assert_eq!(active(&u.p.user), before, "{why} — 거절된 요청이 발행을 남겼다");
    }
    let ok = add(&u.p, &r.id, json!([{ "kind": "audio", "ssrc": 9, "mid": "4", "pt": 111, "codec": "OPUS" }, { "kind": "audio", "ssrc": 11, "mid": "5", "pt": 111 }]));
    assert!(ok.is_ok(), "연:RULE-PUB-PUBLISH-PROC opus 는 이름만(대소문자 무관) · audio codec 은 없어도 된다(대조): {ok:?}");
    let room_codec = add(&u.p, &r.id, json!([{ "kind": "audio", "ssrc": 13, "mid": "6", "pt": 0, "codec": "PCMU" }]));
    let d = room_codec.as_ref().err().and_then(|f| f.details.clone()).unwrap_or_default();
    assert_eq!(d["codec"], json!("opus"), "연:RULE-PUB-PUBLISH-PROC CODEC_MISMATCH details.codec 는 그 방의 코덱: {room_codec:?}");
}

#[test]
fn full_video_takes_any_supported_codec_and_half_takes_the_room_codec() {
    let _g = serial();
    let r = room(&tag("mc"));
    let u = subscriber(&tag("mc-u"));
    enter(&u.p, &r);
    oxsfud::aff::set_pub_room(&u.p, Some(&r.id));
    let vp8 = add(&u.p, &r.id, json!([{ "kind": "video", "ssrc": 21, "mid": "1", "pt": 96, "codec": "VP8" }]));
    assert!(vp8.is_ok(), "연:RULE-PUB-PUBLISH-PROC a full-duplex VP8 video is taken in an H264 room: {vp8:?}");
    let half = add(&u.p, &r.id, json!([{ "kind": "video", "ssrc": 23, "mid": "2", "pt": 96, "codec": "VP8", "duplex": "half" }]));
    assert_eq!(code(&half), Some(1006), "연:RULE-PUB-PUBLISH-PROC a half-duplex video must be the room codec: {half:?}");
    assert_eq!(half.as_ref().err().and_then(|f| f.details.clone()).unwrap_or_default()["codec"], json!("H264"), "연:RULE-PUB-PUBLISH-PROC the half case names the room codec");
    let high = add(&u.p, &r.id, json!([{ "kind": "video", "ssrc": 25, "mid": "3", "pt": 100, "codec": "H264", "fmtp": "packetization-mode=1;profile-level-id=640c1f" }]));
    assert_eq!(code(&high), Some(1006), "연:RULE-PUB-PUBLISH-PROC a full-duplex H264 outside the supported shape is refused: {high:?}");
    let d = high.as_ref().err().and_then(|f| f.details.clone()).unwrap_or_default();
    assert_eq!((d["codec"].clone(), d["fmtp"].clone()), (json!("H264"), json!(oxsfud::trk::FMTP_H264)), "연:RULE-PUB-PUBLISH-PROC the full shape case names the supported H264 line, not the room");
}

#[test]
fn a_live_mid_sent_again_with_another_codec_is_refused_with_its_track_id() {
    let _g = serial();
    let r = room(&tag("smc"));
    let u = subscriber(&tag("smc-u"));
    enter(&u.p, &r);
    oxsfud::aff::set_pub_room(&u.p, Some(&r.id));
    let first = add(&u.p, &r.id, json!([{ "kind": "video", "ssrc": 31, "mid": "1", "pt": 102, "codec": "H264", "fmtp": "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f" }]));
    let tid = first.as_ref().ok().and_then(|v| v["tracks"][0]["track_id"].as_str().map(String::from)).expect("stand check — the H264 video is published");
    let before = active(&u.p.user);
    let retry = add(&u.p, &r.id, json!([{ "kind": "video", "ssrc": 31, "mid": "1", "pt": 102, "codec": "h264", "fmtp": "profile-level-id=42e01f;packetization-mode=1" }]));
    assert_eq!(retry.as_ref().ok().and_then(|v| v["tracks"][0]["track_id"].as_str().map(String::from)), Some(tid.clone()), "연:PROP-PUB-RESEND-IDEMPOTENT a retry differing only in fmtp text and name case answers with the same track: {retry:?}");
    for (why, tracks) in [
        ("shortcut — every item is a live mid", json!([{ "kind": "video", "ssrc": 31, "mid": "1", "pt": 96, "codec": "VP8" }])),
        ("main path — mixed with a new item", json!([{ "kind": "audio", "ssrc": 33, "mid": "2", "pt": 111 }, { "kind": "video", "ssrc": 31, "mid": "1", "pt": 96, "codec": "VP8" }])),
    ] {
        let res = add(&u.p, &r.id, tracks);
        assert_eq!(code(&res), Some(1006), "연:RULE-PUB-PUBLISH-PROC {why}: the same mid with another codec name is refused: {res:?}");
        let d = res.as_ref().err().and_then(|f| f.details.clone()).unwrap_or_default();
        assert_eq!((d["codec"].clone(), d["track_id"].clone()), (json!("H264"), json!(tid)), "연:RULE-PUB-PUBLISH-PROC {why}: details name the live publication's codec and track_id");
        assert_eq!(active(&u.p.user), before, "연:RULE-PUB-PUBLISH-PROC {why}: nothing is built or replaced");
    }
}

#[test]
fn track_set_half_refuses_a_video_of_another_codec_than_the_room() {
    let _g = serial();
    let r = room(&tag("tsc"));
    let u = subscriber(&tag("tsc-u"));
    enter(&u.p, &r);
    oxsfud::aff::set_pub_room(&u.p, Some(&r.id));
    let res = add(&u.p, &r.id, json!([{ "kind": "video", "ssrc": 41, "mid": "1", "pt": 96, "codec": "VP8" }, { "kind": "video", "ssrc": 43, "mid": "2", "pt": 102, "codec": "H264", "fmtp": "packetization-mode=1;profile-level-id=42e01f" }]));
    let ids: Vec<String> = res.as_ref().ok().and_then(|v| v["tracks"].as_array().cloned()).unwrap_or_default().iter().filter_map(|t| t["track_id"].as_str().map(String::from)).collect();
    assert_eq!(ids.len(), 2, "stand check — a VP8 and an H264 full-duplex video: {res:?}");
    let set = |tid: &str| ops::media::track_set(&ctx_of(&u.p), &json!({ "room_id": r.id, "join_id": jid(&r.id), "track_id": tid, "duplex": "half" }));
    let v0 = r.version().seq;
    let f = set(&ids[0]);
    assert_eq!(r.version().seq, v0, "C-sym-RULE-PUB-SET-PROC-3② a refused switch raises no TRACK_EVENT — seq stays");
    assert_eq!(code(&f), Some(1006), "C-sym-RULE-PUB-SET-PROC-3① a VP8 video cannot rest into an H264 room's slot: {f:?}");
    assert_eq!(f.as_ref().err().and_then(|f| f.details.clone()).unwrap_or_default()["codec"], json!("H264"), "C-sym-RULE-PUB-SET-PROC-3① details name the room codec");
    let vp8 = sfu().pubs.get(&u.p.user).and_then(|c| c.find(&ids[0])).expect("stand check — the VP8 track is still there");
    assert_eq!(vp8.duplex(), Duplex::Full, "C-sym-RULE-PUB-SET-PROC-3② nothing changes — the VP8 video stays full-duplex");
    assert!(set(&ids[1]).is_ok(), "C-sym-RULE-PUB-SET-PROC-3③ control — the H264 video of the room codec rests");
}

#[test]
fn a_refused_again_item_leaves_no_new_publication() {
    let _g = serial();
    let r = room(&tag("atom"));
    let u = subscriber(&tag("atom-u"));
    enter(&u.p, &r);
    oxsfud::aff::set_pub_room(&u.p, Some(&r.id));
    let sim = add(&u.p, &r.id, json!([{ "kind": "video", "ssrc": 0, "mid": "1", "pt": 96, "codec": "H264", "fmtp": H264, "simulcast": true }]));
    assert!(sim.is_ok(), "stand check — a simulcast publish: {sim:?}");
    let before = active(&u.p.user);
    let v0 = r.version().seq;
    let res = add(
        &u.p,
        &r.id,
        json!([{ "kind": "audio", "ssrc": 0x5151, "mid": "2", "pt": 111 }, { "kind": "video", "ssrc": 0x5152, "mid": "1", "pt": 96, "codec": "H264", "fmtp": H264, "duplex": "half" }]),
    );
    assert_eq!(code(&res), Some(3006), "정:IMPL-PUB-ADD 같은 mid 의 시뮬캐스트 발행을 다른 duplex 로 다시 낸 항목은 전환과 같이 3006: {res:?}");
    assert_eq!(active(&u.p.user), before, "연:RULE-PUB-PUBLISH-PROC 전체 거절 — 앞 항목(mid 2)이 발행으로 남았다");
    assert!(sfu().pubs.get(&u.p.user).map(|x| x.streams()).unwrap_or_default().iter().all(|s| s.mid != "2"), "연:RULE-PUB-PUBLISH-PROC 거절된 요청의 새 항목은 어디에도 없다");
    assert_eq!(r.version().seq, v0, "연:RULE-PUB-PUBLISH-PROC 거절된 요청은 TRACK_EVENT 를 내지 않는다");
}

#[test]
fn track_set_refusals_come_in_model_order() {
    let _g = serial();
    let r = room(&tag("tset"));
    let u = subscriber(&tag("tset-u"));
    enter(&u.p, &r);
    oxsfud::aff::set_pub_room(&u.p, Some(&r.id));
    let (st, _) = published(&u.p, &r.id, Kind::Audio, Duplex::Full);
    list(&st, true);
    let set = |b: Value| ops::media::track_set(&ctx_of(&u.p), &b);
    let both = set(json!({ "room_id": r.id, "join_id": jid(&r.id), "track_id": st.track_id, "duplex": "half", "muted": true }));
    assert_eq!(code(&both), Some(1007), "CP-OP-TRACK-SET① 연:RULE-PUB-SET-EXCLUSIVE muted 와 duplex 둘 다: {both:?}");
    let none = set(json!({ "room_id": r.id, "join_id": jid(&r.id), "track_id": st.track_id }));
    assert_eq!(code(&none), Some(1007), "연:RULE-PUB-SET-EXCLUSIVE 축 없음: {none:?}");
    let noop = set(json!({ "room_id": r.id, "join_id": jid(&r.id), "track_id": st.track_id, "duplex": "full" }));
    assert_eq!(noop.as_ref().ok().map(|v| v["noop"].clone()), Some(json!(true)), "연:PUB.S.set_noop 발행 방에서 같은 값: {noop:?}");
    oxsfud::aff::set_pub_room(&u.p, None);
    let off = set(json!({ "room_id": r.id, "join_id": jid(&r.id), "track_id": st.track_id, "duplex": "full" }));
    assert_eq!(code(&off), Some(3011), "연:PUB.S.set_3011 은 연:PUB.S.set_noop 보다 먼저다(발행 방이 아니면 같은 값이어도 3011): {off:?}");
    let (audio_mid, video_mid) = (format!("{}1", st.mid), format!("{}2", st.mid));
    let full_add = add(&u.p, &r.id, json!([{ "kind": "audio", "ssrc": 21, "mid": audio_mid, "pt": 111 }]));
    assert_eq!(code(&full_add), Some(3011), "연:PUB.S.add_3011 전이중 발행은 발행 방에서만: {full_add:?}");
    oxsfud::aff::set_pub_room(&u.p, Some(&r.id));
    let sim = add(&u.p, &r.id, json!([{ "kind": "video", "ssrc": 0, "mid": video_mid, "pt": 96, "codec": "H264", "fmtp": H264, "simulcast": true }]));
    let sim_id = sim.as_ref().ok().and_then(|v| v["tracks"][0]["track_id"].as_str().map(str::to_string)).expect("stand check — a simulcast publish");
    let rest = set(json!({ "room_id": r.id, "join_id": jid(&r.id), "track_id": sim_id, "duplex": "half" }));
    assert_eq!(code(&rest), Some(3006), "CP-OP-TRACK-SET② 연:PUB.op.TRACK_SET 시뮬캐스트 트랙은 무전 전환 불가: {rest:?}");
}

#[test]
fn a_track_named_through_another_joined_room_is_refused_and_nothing_changes() {
    let _g = serial();
    let (a, b) = (room(&tag("nr-a")), room(&tag("nr-b")));
    let v = subscriber(&tag("nr-v"));
    enter(&v.p, &a);
    let p = subscriber(&tag("nr-p"));
    enter(&p.p, &a);
    enter(&p.p, &b);
    oxsfud::aff::set_pub_room(&p.p, Some(&a.id));
    let (sv, _) = published(&p.p, &a.id, Kind::Video, Duplex::Full);
    list(&sv, true);
    ops::media::resync_room(&a.id);
    assert!(holds(&v.t, &sv.track_id, &a.id), "stand check — the subscriber in A carries the video");
    let (va, vb) = (a.version().seq, b.version().seq);
    let c = ctx_of(&p.p);
    let half = ops::media::track_set(&c, &json!({ "room_id": b.id, "join_id": jid(&b.id), "track_id": sv.track_id, "duplex": "half" }));
    let mute = ops::media::track_set(&c, &json!({ "room_id": b.id, "join_id": jid(&b.id), "track_id": sv.track_id, "muted": true }));
    let gone = ops::media::publish(&c, &json!({ "action": "remove", "room_id": b.id, "join_id": jid(&b.id), "track_ids": [sv.track_id] }));
    for (what, res) in [("TRACK_SET{duplex}", &half), ("TRACK_SET{muted}", &mute), ("remove", &gone)] {
        assert_eq!(code(res), Some(3002), "연:PUB.S.set_3002 · 연:PUB.S.rx_3002 {what} — 트랙의 방(A)이 아닌 방(B)으로 지목하면 3002: {res:?}");
    }
    assert_eq!((a.version().seq, b.version().seq), (va, vb), "연:RULE-PUB-SET-PROC 거절은 아무것도 바꾸지 않는다 — 통지 없음");
    assert!(
        sv.duplex() == Duplex::Full && !sv.muted.load(Ordering::Acquire) && active(&p.p.user) == 1 && holds(&v.t, &sv.track_id, &a.id),
        "연:RULE-PUB-SET-PROC 거절은 아무것도 바꾸지 않는다 — 트랙 · 구독 줄 그대로"
    );
    let right = ops::media::track_set(&c, &json!({ "room_id": a.id, "join_id": jid(&a.id), "track_id": sv.track_id, "duplex": "half" }));
    assert!(right.is_ok() && a.version().seq > va && !holds(&v.t, &sv.track_id, &a.id), "연:RULE-PUB-SET-PROC 트랙의 방으로 지목하면 그 방 전원에게 알리고 줄을 비운다(대조): {right:?}");
}

#[test]
fn a_half_track_is_named_through_the_pub_room_or_the_room_it_was_published_in() {
    let _g = serial();
    let (a, b) = (room(&tag("hn-a")), room(&tag("hn-b")));
    let p = subscriber(&tag("hn-p"));
    enter(&p.p, &a);
    enter(&p.p, &b);
    oxsfud::aff::set_pub_room(&p.p, Some(&a.id));
    let (h, _) = published(&p.p, &b.id, Kind::Audio, Duplex::Half);
    let c = ctx_of(&p.p);
    let via_pub = ops::media::track_set(&c, &json!({ "room_id": a.id, "join_id": jid(&a.id), "track_id": h.track_id, "duplex": "half" }));
    assert!(via_pub.is_ok(), "연:RULE-PUB-REMOVE-FORM 반이중은 흐르는 발행 방으로 지목한다: {via_pub:?}");
    let via_list = ops::media::track_set(&c, &json!({ "room_id": b.id, "join_id": jid(&b.id), "track_id": h.track_id, "duplex": "half" }));
    assert!(via_list.is_ok(), "연:RULE-PUB-REMOVE-FORM 반이중을 발행한 방으로도 지목한다: {via_list:?}");
    ops::media::move_pub(&p.p, None, None).expect("stand check — pub_deselect");
    let other = ops::media::publish(&c, &json!({ "action": "remove", "room_id": a.id, "join_id": jid(&a.id), "track_ids": [h.track_id] }));
    assert_eq!(code(&other), Some(3002), "연:RULE-PUB-REMOVE-FORM 발언 방을 비운 뒤 다른 방으로는 지목하지 못한다: {other:?}");
    let own = ops::media::publish(&c, &json!({ "action": "remove", "room_id": b.id, "join_id": jid(&b.id), "track_ids": [h.track_id] }));
    assert!(own.is_ok() && active(&p.p.user) == 0, "연:RULE-PUB-REMOVE-FORM 발언 방을 비워도 발행한 방으로 지목한다: {own:?}");
}
