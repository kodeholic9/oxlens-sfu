// author: kodeholic (powered by Claude)
// spec: v1.13 · 정:IMPL-FLR-RTP-OBSERVE · 연:RULE-FLR-TIMERS · 연:RULE-FLR-MSG-REQUEST · 연:DEV-FLR-DENY-255 · 정:IMPL-AFF-PUB-ROOM · 정:IMPL-PUB-REMOVE · 연:DEV-FLR-PUB-AWAY · 정:RULE-FLR-SNAPSHOT · model: claude-opus-5-5
//! 1층 발언권 집행 — RTP 사건은 그 패킷을 받아들인 허가에 귀속해 판정 로직에 넣는다(끝난 허가의 사건 · 쥔 사람의 막힌 사건은 넣지 않는다) · 다시 거는 걸음은 만료 시각을 새로 잡는다 · 없는 방의 요청은 DENY(255) · 발행 방 떼기 · 반이중 트랙 지우기는 통지 없는 반환(회수 중이면 아무것도 안 한다) · 조회 `start` = 발언 기록 `start` · 첫 허가 번호는 0(context 202612/20261210c U4-1 · U4-2 · U4-3 · U4-4 · U4-5 · U4-10 · U4-14).

mod support;

use std::sync::Arc;
use std::time::Duration;

use common::envelope::CallKind;
use oxsfud::flr::core::{G, Msg, Mt, Step};
use oxsfud::ops;
use oxsfud::ops::floor::{self, Entry, RtpFeed, RtpSeen, rtp_feed};
use oxsfud::room::Room;
use oxsig::msg::{Duplex, Kind};
use serde_json::json;

use support::*;

fn create(id: &str) -> Arc<Room> {
    let mut e = envelope(CallKind::CreateRoom, None, None);
    e.body = json!({ "room_id": id, "name": id });
    assert!(drive(ops::rooms::create(&e)).is_ok(), "stand check — create {id}");
    sfu().rooms.get(id).expect("stand check — the created room is in the room set")
}

fn rx(r: &Arc<Room>, u: &str, t: Mt, p: u32) -> Step {
    let m = Msg::new(t, None, p, 0);
    floor::run(r, Entry::of("server_rx", u), |f, t2| Some(f.server_rx(u, &m, true, t2)))
}

fn join(r: &Arc<Room>, u: &str) {
    floor::run(r, Entry::of("ws_join", u), |f, _| Some(f.ws_join(u, true)));
    floor::run(r, Entry::of("ws_pub_select", u), |f, _| Some(f.ws_pub_select(u)));
}

fn grant_no(r: &Room) -> Option<u64> {
    r.exec.clock.lock().expect("clock").grant_no
}

fn part(r: &Room, u: &str) -> &'static str {
    r.floor.lock().expect("floor").part_name(u)
}

fn timer(r: &Room, name: &'static str, u: Option<&str>) -> Option<u64> {
    r.exec.clock.lock().expect("clock").timers.get(&(name, u.map(str::to_string))).copied()
}

#[test]
fn the_rtp_event_feed_is_one_pure_decision_over_the_admitting_grant() {
    assert_eq!(rtp_feed(RtpSeen::Passed(3), Some(3), true), RtpFeed::Feed, "정:IMPL-FLR-RTP-OBSERVE the holder's packet under the current grant is speech");
    assert_eq!(rtp_feed(RtpSeen::Passed(0), Some(0), true), RtpFeed::Feed, "정:IMPL-FLR-RTP-OBSERVE grant 0 is a grant like any other");
    assert_eq!(rtp_feed(RtpSeen::Passed(3), Some(3), false), RtpFeed::EndedGrant, "정:IMPL-FLR-RTP-OBSERVE S-sym-IMPL-FLR-RTP-OBSERVE-6① a packet admitted under a grant the sender no longer holds (released) is not a send after release");
    assert_eq!(rtp_feed(RtpSeen::Passed(3), Some(4), true), RtpFeed::EndedGrant, "정:IMPL-FLR-RTP-OBSERVE S-sym-IMPL-FLR-RTP-OBSERVE-6② the previous grant's packet does not feed the holder's new grant");
    assert_eq!(rtp_feed(RtpSeen::Blocked, Some(4), true), RtpFeed::HolderBlocked, "정:IMPL-FLR-RTP-OBSERVE S-sym-IMPL-FLR-RTP-OBSERVE-6③ the holder's gate-blocked packet is neither speech nor a send without permission");
    assert_eq!(rtp_feed(RtpSeen::Blocked, Some(4), false), RtpFeed::Feed, "정:IMPL-FLR-RTP-OBSERVE a gate-blocked packet of someone without permission is told to the floor (revoke · drop)");
    assert_eq!(rtp_feed(RtpSeen::Blocked, None, false), RtpFeed::Feed, "정:IMPL-FLR-RTP-OBSERVE before any grant the blocked packet is still told");
}

#[test]
fn an_rtp_event_of_the_ended_grant_after_the_release_does_not_revoke_the_releaser() {
    let _g = serial();
    let r = create(&tag("feed-a"));
    let (a, b) = (tag("feed-a-a"), tag("feed-a-b"));
    join(&r, &a);
    join(&r, &b);
    rx(&r, &a, Mt::Request, 0);
    let g1 = grant_no(&r).expect("stand check — granted");
    floor::on_rtp(&r.id, &a, true, RtpSeen::Passed(g1));
    rx(&r, &a, Mt::Release, 0);
    assert_eq!(r.floor.lock().expect("floor").g, G::Idle, "stand check — released");
    floor::on_rtp(&r.id, &a, false, RtpSeen::Passed(g1));
    assert_eq!(part(&r, &a), "NP_IDLE", "정:IMPL-FLR-RTP-OBSERVE S-sym-IMPL-FLR-RTP-OBSERVE-6① a gate-passed packet of the ended grant handled after the release is not a send after release — no revoke (3)");
    let s = rx(&r, &a, Mt::Request, 0);
    assert!(s.labels.contains(&"FLR.S.G.IDLE.req_grant"), "정:IMPL-FLR-RTP-OBSERVE S-sym-IMPL-FLR-RTP-OBSERVE-6① the next request is granted, not dropped by a revoke in progress: {:?}", s.labels);
    rx(&r, &b, Mt::Request, 0);
    rx(&r, &a, Mt::Release, 0);
    floor::on_rtp(&r.id, &a, false, RtpSeen::Passed(g1 + 1));
    assert_eq!(part(&r, &a), "NP_TAKEN", "정:IMPL-FLR-RTP-OBSERVE S-sym-IMPL-FLR-RTP-OBSERVE-6① after a succession the previous speaker's late packet event does not revoke them either");
}

#[test]
fn an_rtp_event_of_the_previous_grant_does_not_start_t2_of_the_holders_new_grant() {
    let _g = serial();
    let r = create(&tag("feed-b"));
    let (a, b) = (tag("feed-b-a"), tag("feed-b-b"));
    join(&r, &a);
    join(&r, &b);
    rx(&r, &a, Mt::Request, 0);
    let g1 = grant_no(&r).expect("stand check — granted");
    floor::on_rtp(&r.id, &a, true, RtpSeen::Passed(g1));
    rx(&r, &a, Mt::Release, 0);
    rx(&r, &a, Mt::Request, 0);
    assert_eq!(grant_no(&r), Some(g1 + 1), "stand check — re-granted");
    floor::on_rtp(&r.id, &a, false, RtpSeen::Passed(g1));
    let (first, seen) = { let f = r.floor.lock().expect("floor"); (f.first_rtp, f.rtp_seen) };
    assert!(!first && !seen, "정:IMPL-FLR-RTP-OBSERVE S-sym-IMPL-FLR-RTP-OBSERVE-6② the previous grant's packet is not the first RTP of the new grant");
    assert_eq!(timer(&r, "T2", None), None, "정:IMPL-FLR-RTP-OBSERVE S-sym-IMPL-FLR-RTP-OBSERVE-6② T2 of the new grant does not start before the holder speaks under it");
    floor::on_rtp(&r.id, &a, true, RtpSeen::Passed(g1 + 1));
    assert!(timer(&r, "T2", None).is_some(), "stand check — the holder's own packet under the new grant starts T2");
}

#[test]
fn the_holders_gate_blocked_rtp_is_not_the_first_rtp() {
    let _g = serial();
    let r = create(&tag("feed-c"));
    let (a, b) = (tag("feed-c-a"), tag("feed-c-b"));
    join(&r, &a);
    join(&r, &b);
    rx(&r, &a, Mt::Request, 0);
    rx(&r, &b, Mt::Request, 0);
    rx(&r, &a, Mt::Release, 0);
    let armed = r.floor.lock().expect("floor").armed_server();
    assert!(armed.contains(&"T20"), "stand check — b is the succession speaker with T20 armed: {armed:?}");
    floor::on_rtp(&r.id, &b, false, RtpSeen::Blocked);
    let (first, armed) = { let f = r.floor.lock().expect("floor"); (f.first_rtp, f.armed_server()) };
    assert!(!first, "정:IMPL-FLR-RTP-OBSERVE S-sym-IMPL-FLR-RTP-OBSERVE-6③ the holder's packet blocked at the gate (slot not bound yet) is not the first RTP");
    assert!(armed.contains(&"T20") && !armed.contains(&"T2"), "정:IMPL-FLR-RTP-OBSERVE S-sym-IMPL-FLR-RTP-OBSERVE-6③ T20 keeps resending GRANTED and T2 does not run: {armed:?}");
    assert_eq!(timer(&r, "T2", None), None, "정:IMPL-FLR-RTP-OBSERVE S-sym-IMPL-FLR-RTP-OBSERVE-6③ no T2 on the clock");
}

#[test]
fn a_new_taken_restarts_t21_from_when_it_was_sent() {
    let _g = serial();
    let r = create(&tag("t21r"));
    let (a, b, c) = (tag("t21r-a"), tag("t21r-b"), tag("t21r-c"));
    for u in [&a, &b, &c] {
        join(&r, u);
    }
    rx(&r, &a, Mt::Request, 0);
    rx(&r, &c, Mt::Request, 0);
    let first = timer(&r, "T21", Some(&b)).expect("stand check — T21(b) armed for the first TAKEN");
    std::thread::sleep(Duration::from_millis(300));
    let now = floor::now_ms();
    let s = rx(&r, &a, Mt::Release, 0);
    assert!(s.labels.contains(&"FLR.S.P.NP_TAKEN.a_TAKEN"), "stand check — b is told the new TAKEN: {:?}", s.labels);
    let next = timer(&r, "T21", Some(&b)).expect("T21(b) still armed");
    assert!(next >= now + floor::T21_MS && next > first, "연:RULE-FLR-TIMERS S-sym-IMPL-FLR-RTP-OBSERVE-7① the new TAKEN restarts T21 — the next retransmission is T21 after it was sent ({first} → {next} · sent at {now})");
}

#[test]
fn a_succession_after_a_succession_restarts_t20() {
    let _g = serial();
    let r = create(&tag("t20r"));
    let (a, b, c) = (tag("t20r-a"), tag("t20r-b"), tag("t20r-c"));
    for u in [&a, &b, &c] {
        join(&r, u);
    }
    rx(&r, &a, Mt::Request, 0);
    rx(&r, &b, Mt::Request, 0);
    rx(&r, &c, Mt::Request, 0);
    rx(&r, &a, Mt::Release, 0);
    let first = timer(&r, "T20", None).expect("stand check — T20 armed for b's succession");
    std::thread::sleep(Duration::from_millis(300));
    let now = floor::now_ms();
    rx(&r, &b, Mt::Release, 0);
    assert_eq!(r.floor.lock().expect("floor").speaker.as_deref(), Some(c.as_str()), "stand check — c succeeds b");
    let next = timer(&r, "T20", None).expect("T20 armed for c");
    assert!(next >= now + floor::T20_MS && next > first, "연:RULE-FLR-TIMERS S-sym-IMPL-FLR-RTP-OBSERVE-7② the second succession restarts T20 from its GRANTED ({first} → {next} · succession at {now})");
}

#[test]
fn a_request_for_a_room_the_server_does_not_have_is_denied_255() {
    let _g = serial();
    let a = subscriber(&tag("noroom-a"));
    let tr = a.p.publish.clone();
    let mut out = tr.dc_rx.lock().expect("dc_rx").take().expect("stand check — the DC queue is ours");
    tr.dc_open.store(true, std::sync::atomic::Ordering::Release);
    let room = tag("noroom-gone");
    let n0 = ops::drops_json()["dc_no_room"].as_u64().unwrap_or(0);
    let m = oxsig::floor::encode(&oxsig::floor::request(&room, None)).expect("mbcp");
    floor::dc_in(&tr, &oxsig::dc::encode(oxsig::dc::SVC_FLOOR, &m).expect("frame"));
    let frame = out.try_recv().expect("연:RULE-FLR-MSG-REQUEST a REQUEST naming a room is answered — the room is not there");
    let fr = oxsig::dc::decode(&frame).expect("dc frame");
    let d = oxsig::floor::decode(fr.payload).expect("mbcp");
    assert_eq!(d.msg_type, oxsig::floor::DENY, "연:RULE-FLR-MSG-REQUEST · 연:DEV-FLR-DENY-255 the answer is DENY");
    assert_eq!(d.cause(), Some(oxsig::floor::deny::OTHER_REASON), "연:DEV-FLR-DENY-255 cause 255");
    assert_eq!(d.room().as_deref(), Some(room.as_str()), "연:RULE-FLR-MSG-REQUEST the DENY carries the room it answers");
    assert_eq!(ops::drops_json()["dc_no_room"].as_u64().unwrap_or(0), n0, "연:RULE-FLR-MSG-REQUEST an answered REQUEST is not counted as dropped");
    let m = oxsig::floor::encode(&oxsig::floor::release(&room)).expect("mbcp");
    floor::dc_in(&tr, &oxsig::dc::encode(oxsig::dc::SVC_FLOOR, &m).expect("frame"));
    assert!(out.try_recv().is_err(), "연:DEV-FLR-DENY-255 other frames for a room that is not there are dropped without an answer");
    assert_eq!(ops::drops_json()["dc_no_room"].as_u64().unwrap_or(0), n0 + 1, "stand check — the dropped frame is counted");
}

fn speaker_in(r: &Arc<Room>, a: &Sub, o: &Sub) {
    enter(&a.p, r);
    enter(&o.p, r);
    for u in [&a.p.user, &o.p.user] {
        floor::run(r, Entry::of("ws_join", u), |f, _| Some(f.ws_join(u, true)));
    }
    oxsfud::aff::set_pub_room(&a.p, Some(&r.id));
    let u = a.p.user.clone();
    floor::run(r, Entry::of("ws_pub_select", &u), |f, _| Some(f.ws_pub_select(&u)));
    rx(r, &u, Mt::Request, 0);
    assert_eq!(r.floor.lock().expect("floor").holder().as_deref(), Some(u.as_str()), "stand check — a holds the floor");
}

#[test]
fn leaving_the_publish_room_while_speaking_is_the_no_notice_return() {
    let _g = serial();
    let r = create(&tag("away-t"));
    let (a, o) = (subscriber(&tag("away-t-a")), subscriber(&tag("away-t-o")));
    speaker_in(&r, &a, &o);
    let res = ops::media::affiliation(&ctx_of(&a.p), &json!({ "pub_deselect": r.id, "pub_deselect_join_id": format!("j-{}", r.id) }));
    assert!(res.is_ok(), "stand check — pub_deselect answered: {res:?}");
    let f = r.floor.lock().expect("floor");
    assert_eq!(f.g, G::Idle, "정:IMPL-AFF-PUB-ROOM the speaker's floor is returned");
    assert!(!f.parts[&a.p.user].released, "정:IMPL-AFF-PUB-ROOM · 연:FLR.S.G.TAKEN.client_release the return is not a synthesized RELEASE — no after-release mark (no ACK for a RELEASE never sent)");
    assert!(!f.parts[&a.p.user].pub_room, "정:IMPL-AFF-PUB-ROOM the room is no longer the publish room");
}

#[test]
fn leaving_the_publish_room_while_revoked_does_nothing_either_way() {
    let _g = serial();
    let (r1, r2, r3) = (create(&tag("away-r1")), create(&tag("away-r2")), create(&tag("away-r3")));
    let (a, o) = (subscriber(&tag("away-r-a")), subscriber(&tag("away-r-o")));
    speaker_in(&r1, &a, &o);
    enter(&a.p, &r2);
    enter(&a.p, &r3);
    let ua = a.p.user.clone();
    let g = grant_no(&r1).expect("stand check — granted");
    floor::on_rtp(&r1.id, &ua, true, RtpSeen::Passed(g));
    floor::run(&r1, Entry::of("t2", ""), |f, _| Some(f.t2()));
    assert_eq!(r1.floor.lock().expect("floor").g, G::Prevoke, "stand check — revoking a");
    let res = ops::media::affiliation(&ctx_of(&a.p), &json!({ "pub_deselect": r1.id, "pub_deselect_join_id": format!("j-{}", r1.id) }));
    assert!(res.is_ok(), "stand check — pub_deselect answered: {res:?}");
    assert_eq!(r1.floor.lock().expect("floor").g, G::Prevoke, "정:IMPL-AFF-PUB-ROOM · 연:FLR.S.G.PREVOKE.client_release a revoking speaker leaving the publish room does nothing — T3 · T1 close the grace");
    enter(&o.p, &r2);
    floor::run(&r2, Entry::of("ws_join", &ua), |f, _| Some(f.ws_join(&ua, true)));
    let uo = o.p.user.clone();
    floor::run(&r2, Entry::of("ws_join", &uo), |f, _| Some(f.ws_join(&uo, true)));
    oxsfud::aff::set_pub_room(&a.p, Some(&r2.id));
    floor::run(&r2, Entry::of("ws_pub_select", &ua), |f, _| Some(f.ws_pub_select(&ua)));
    rx(&r2, &ua, Mt::Request, 0);
    let g = grant_no(&r2).expect("stand check — granted in r2");
    floor::on_rtp(&r2.id, &ua, true, RtpSeen::Passed(g));
    floor::run(&r2, Entry::of("t2", ""), |f, _| Some(f.t2()));
    let res = ops::media::affiliation(&ctx_of(&a.p), &json!({ "pub_select": r3.id, "pub_select_join_id": format!("j-{}", r3.id) }));
    assert!(res.is_ok(), "stand check — pub_select answered: {res:?}");
    assert_eq!(r2.floor.lock().expect("floor").g, G::Prevoke, "정:IMPL-AFF-PUB-ROOM picking another publish room while revoked is the same step as leaving — nothing");
}

#[test]
fn removing_the_speakers_half_track_is_the_no_notice_return() {
    let _g = serial();
    let r = create(&tag("half-gone"));
    let (a, o) = (subscriber(&tag("half-gone-a")), subscriber(&tag("half-gone-o")));
    let (st, _t) = published(&a.p, &r.id, Kind::Audio, Duplex::Half);
    speaker_in(&r, &a, &o);
    ops::media::remove_streams(&a.p, &[st]);
    let f = r.floor.lock().expect("floor");
    assert_eq!(f.g, G::Idle, "정:IMPL-PUB-REMOVE 1 the speaker's floor is returned first");
    assert!(!f.parts[&a.p.user].released, "정:IMPL-PUB-REMOVE 1 · 연:FLR.S.ws.half_away the return is the no-notice return — no after-release mark");
    assert!(f.parts[&a.p.user].pub_room, "연:FLR.S.ws.half_away the publish room stays");
}

#[test]
fn the_floor_start_in_the_snapshot_is_the_talk_records_start_and_the_first_grant_is_zero() {
    let _g = serial();
    let r = create(&tag("snap-start"));
    let (a, b) = (tag("snap-start-a"), tag("snap-start-b"));
    join(&r, &a);
    join(&r, &b);
    assert_eq!(grant_no(&r), None, "정:IMPL-FLR-LOCK no grant yet is marked apart, not by a number");
    rx(&r, &a, Mt::Request, 0);
    assert_eq!(grant_no(&r), Some(0), "정:IMPL-FLR-LOCK the first grant is number 0 (vectors g from 0)");
    let talk = r.exec.clock.lock().expect("clock").talk.clone().expect("stand check — a talk record opened at the grant");
    let first = floor::detail(&r).start;
    std::thread::sleep(Duration::from_millis(30));
    let again = floor::detail(&r).start;
    assert_eq!(first, Some(talk.start), "정:RULE-FLR-SNAPSHOT the snapshot start is the talk record's start (one value — the grant's UTC)");
    assert_eq!(again, first, "정:RULE-FLR-SNAPSHOT the snapshot start does not change from query to query");
    rx(&r, &a, Mt::Release, 0);
    rx(&r, &b, Mt::Request, 0);
    assert_eq!(grant_no(&r), Some(1), "정:IMPL-FLR-LOCK each grant adds one");
}
