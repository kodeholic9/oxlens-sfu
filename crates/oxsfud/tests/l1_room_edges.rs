// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-ROOM-JOIN · 정:RULE-GC-LEAVE-SEVEN · 정:RULE-GC-EDGES · 연:RULE-ROOM-JOIN-PROC · 연:RULE-AFF-PROC · 연:AFF.op.AFFILIATION · 연:TRK.type.TrackEntry · 연:RULE-TRK-FIELDS-BY-TYPE · 연:ROOM.http.CREATE_ROOM · 연:RULE-ROOM-MEDIA-CODECS · model: claude-opus-5-5
//! 1층 제어 층 — 방 · 소속 가장자리(context 202612/20261210c 수리 M4): 다른 세션의 입장이 정원에 걸리면 옛 세션의 방은 그대로다(축출은 정원 판정 뒤) · 명단에 없는 사람의 퇴장도 그 Peer 의 방 몫은 거둔다(퇴장은 3002 그대로) · 입장하지 않은 방의 `pub_select` 는 3002 · `pub_deselect` 는 건너뜀 · audio 개인 트랙 항목에 `simulcast` 가 없다 · 방 생성 `media_codecs` 의 빈 칸은 기본값.

mod support;

use std::sync::{Arc, Once};

use common::envelope::CallKind;
use oxsfud::fwd::rt::{self, StartCfg};
use oxsfud::ops;
use oxsfud::room::Room;
use oxsig::Code;
use oxsig::msg::{Duplex, Kind, MediaCodecs};
use serde_json::{Value, json};

use support::*;

static MEDIA: Once = Once::new();

fn media() {
    MEDIA.call_once(|| {
        let at = "127.0.0.1:0".parse().expect("addr");
        rt::start(StartCfg { bind: at, advertised: at, tcp_port: None, workers: 1, queue_limit: rt::DEFAULT_QUEUE_PACKETS }).expect("media");
    });
    assert!(rt::media().is_some(), "stand check — the media layer is up (a new session needs transports)");
}

fn create(id: &str, body: Value) -> Arc<Room> {
    let mut e = envelope(CallKind::CreateRoom, None, None);
    e.body = body;
    e.body["room_id"] = json!(id);
    e.body["name"] = json!(id);
    let res = drive(ops::rooms::create(&e));
    assert!(res.is_ok(), "stand check — create {id}: {res:?}");
    sfu().rooms.get(id).expect("stand check — the created room is in the room set")
}

fn code(r: &Result<Value, oxsig::Failure>) -> Option<u16> {
    r.as_ref().err().map(|f| f.code)
}

#[test]
fn another_session_refused_room_full_keeps_the_old_session_and_its_rooms() {
    let _g = serial();
    media();
    let a = create(&tag("je-a"), json!({}));
    let b = create(&tag("je-b"), json!({ "capacity": 1 }));
    let x = subscriber(&tag("je-x"));
    ops::rooms::join(&ctx_of(&x.p), &json!({ "room_id": b.id })).expect("stand check — x fills b");
    let s1 = subscriber(&tag("je-u"));
    let u = s1.p.user.clone();
    let c1 = ctx_of(&s1.p);
    ops::rooms::join(&c1, &json!({ "room_id": a.id })).expect("stand check — the first session joins a");
    let seq_a = a.version().seq;
    let mut c2 = ctx_of(&s1.p);
    c2.sid = format!("{}-2", c1.sid);
    c2.session = format!("{}-2", c1.session);
    let full = ops::rooms::join(&c2, &json!({ "room_id": b.id }));
    assert_eq!(code(&full), Some(Code::RoomFull.num()), "stand check — b is full for the second session: {full:?}");
    let same = sfu().peer(&u).is_some_and(|p| Arc::ptr_eq(&p, &s1.p));
    assert!(
        same && a.has(&u) && s1.p.in_room(&a.id) && a.version().seq == seq_a,
        "정:IMPL-ROOM-JOIN ② · 연:RULE-ROOM-JOIN-PROC a join refused ROOM_FULL takes nothing from the other session — its Peer · room a · a's seq stay (same peer {same} · in roster {} · in peer rooms {} · seq {seq_a}→{})",
        a.has(&u),
        s1.p.in_room(&a.id),
        a.version().seq
    );
    let c = create(&tag("je-c"), json!({}));
    let moved = ops::rooms::join(&c2, &json!({ "room_id": c.id }));
    assert!(moved.is_ok(), "positive control — the second session joins a room with space: {moved:?}");
    assert!(
        !a.has(&u) && sfu().peer(&u).is_some_and(|p| !Arc::ptr_eq(&p, &s1.p)),
        "연:RULE-ROOM-JOIN-PROC 서버 ① positive control — a join that passes the judgement takes over: the old session's Peer is evicted from every room of this server"
    );
    for (r, who) in [(&b, x.p.user.clone()), (&c, u.clone())] {
        if let Some(p) = sfu().peer(&who) {
            oxsfud::gc::leave(&p, &r.id, oxsfud::gc::Why::Leave, false);
        }
    }
}

#[test]
fn a_leave_of_a_person_missing_from_the_roster_still_takes_the_room_off_the_peer() {
    let _g = serial();
    let r = room(&tag("je-r"));
    let other = room(&tag("je-o"));
    let s = subscriber(&tag("je-g"));
    enter(&s.p, &r);
    enter(&s.p, &other);
    oxsfud::aff::set_pub_room(&s.p, Some(&r.id));
    r.remove(&s.p.user);
    let c = ctx_of(&s.p);
    let body = json!({ "room_id": r.id, "join_id": format!("j-{}", r.id) });
    let first = ops::rooms::leave(&c, &body);
    assert_eq!(code(&first), Some(Code::NotInRoom.num()), "정:RULE-GC-LEAVE-SEVEN ② nothing was taken off the roster — no false success: {first:?}");
    assert!(
        !s.p.in_room(&r.id) && oxsfud::aff::pub_room(&s.p).is_none(),
        "정:RULE-GC-LEAVE-SEVEN ② · 정:RULE-GC-EDGES the Peer's share of a room whose roster lost the person is still reaped — it can leave (in peer rooms {} · pub_room {:?})",
        s.p.in_room(&r.id),
        oxsfud::aff::pub_room(&s.p)
    );
    assert_eq!(oxsfud::aff::affiliation(&s.p).sub_rooms, vec![other.id.clone()], "정:RULE-GC-EDGES sub_rooms no longer carries the room it cannot be in");
    assert!(sfu().peer(&s.p.user).is_some(), "stand check — the Peer stays for its other room");
    oxsfud::gc::leave(&s.p, &other.id, oxsfud::gc::Why::Leave, false);
}

#[test]
fn affiliation_to_a_room_not_joined_refuses_select_and_skips_deselect() {
    let _g = serial();
    let a = room(&tag("ja-a"));
    let b = room(&tag("ja-b"));
    let s = subscriber(&tag("ja-u"));
    enter(&s.p, &a);
    oxsfud::aff::set_pub_room(&s.p, Some(&a.id));
    let c = ctx_of(&s.p);
    let sel = ops::media::affiliation(&c, &json!({ "pub_select": b.id, "pub_select_join_id": "whatever" }));
    assert_eq!(code(&sel), Some(Code::NotInRoom.num()), "연:RULE-AFF-PROC · 연:AFF.op.AFFILIATION a pub_select of a room not joined refuses the whole request with 3002: {sel:?}");
    assert_eq!(oxsfud::aff::pub_room(&s.p).as_deref(), Some(a.id.as_str()), "연:RULE-AFF-PROC the refused request changes nothing");
    let de = ops::media::affiliation(&c, &json!({ "pub_deselect": b.id, "pub_deselect_join_id": "whatever" }));
    assert_eq!(
        de.as_ref().ok().map(|v| v["pub_room"].clone()),
        Some(json!(a.id)),
        "연:RULE-AFF-PROC a pub_deselect of a room not joined is skipped — the answer's pub_room did not change: {de:?}"
    );
    oxsfud::gc::leave(&s.p, &a.id, oxsfud::gc::Why::Leave, false);
}

#[test]
fn an_audio_individual_entry_has_no_simulcast_and_a_video_one_has() {
    let _g = serial();
    let r = room(&tag("tf"));
    let s = subscriber(&tag("tf-u"));
    enter(&s.p, &r);
    let (au, _) = published(&s.p, &r.id, Kind::Audio, Duplex::Full);
    let (vi, _) = published(&s.p, &r.id, Kind::Video, Duplex::Full);
    let ae = serde_json::to_value(oxsfud::trk::entry(&au)).expect("json");
    let ve = serde_json::to_value(oxsfud::trk::entry(&vi)).expect("json");
    assert!(ae.get("simulcast").is_none(), "연:TRK.type.TrackEntry · 연:RULE-TRK-FIELDS-BY-TYPE simulcast is for an individual video only: {ae}");
    assert_eq!(ve.get("simulcast"), Some(&json!(false)), "연:TRK.type.TrackEntry positive control — an individual video carries simulcast: {ve}");
    oxsfud::gc::leave(&s.p, &r.id, oxsfud::gc::Why::Leave, false);
}

#[test]
fn an_empty_media_codec_cell_is_the_default() {
    let _g = serial();
    let want = MediaCodecs { audio: Some("opus".into()), video: Some("H264".into()) };
    for (audio, video) in [("", ""), ("", "h264"), ("opus", "")] {
        let got = oxsfud::trk::resolve_room_codecs(Some(&MediaCodecs { audio: Some(audio.into()), video: Some(video.into()) }));
        assert_eq!(got, Ok(want.clone()), "연:ROOM.http.CREATE_ROOM · 연:RULE-ROOM-MEDIA-CODECS a cell sent as an empty string is the default (audio {audio:?} · video {video:?})");
    }
    let r = create(&tag("cc"), json!({ "media_codecs": { "audio": "", "video": "" } }));
    assert_eq!(r.media_codecs, want, "연:ROOM.http.CREATE_ROOM the created room holds the defaults for empty cells");
    let refused = oxsfud::trk::resolve_room_codecs(Some(&MediaCodecs { audio: None, video: Some("vp9".into()) }));
    assert_eq!(refused, Err(Kind::Video), "연:RULE-ROOM-MEDIA-CODECS positive control — a name outside the table is still refused, not turned into the default");
}
