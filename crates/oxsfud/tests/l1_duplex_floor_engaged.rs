// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:RULE-PUB-SET-PROC · 연:RULE-PUB-SET-FAIL · 연:PUB.op.TRACK_SET · 연:PUB.op.PUBLISH_TRACKS · 정:IMPL-PUB-TRACK-SET · 정:IMPL-PUB-ADD · 정:IMPL-FLR-LOCK · model: claude-opus-5-6
//! 1층 발행 길목 — 발언권을 쥐었거나(회수 중 포함) 차례를 기다리는 사람의 반이중 → 전이중 전환은 3023 이고 아무것도 바뀌지 않는다(`TRACK_SET` · 같은 mid 를 다시 낸 `PUBLISH_TRACKS` · 마이크 · 카메라). 놓으면 된다. 이미 전이중이면 `noop` 이 먼저다. 판정과 교체는 방의 발언권 락 한 구간이라 그 사이 허가가 끼지 않는다.

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use common::envelope::CallKind;
use oxsfud::flr::core::{G, Msg, Mt, Step};
use oxsfud::ops;
use oxsfud::ops::floor::{self, Entry, RtpSeen};
use oxsfud::r#pub::PubStream;
use oxsfud::room::Room;
use oxsig::msg::{Duplex, Kind};
use serde_json::{Value, json};

use support::*;

const FLOOR_ENGAGED: u16 = 3023;

type Res = Result<Value, oxsig::Failure>;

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

struct Stand {
    r: Arc<Room>,
    a: Sub,
    o: Sub,
    mic: Arc<PubStream>,
    cam: Arc<PubStream>,
}

fn stand(name: &str) -> Stand {
    let r = create(&tag(name));
    let (a, o) = (subscriber(&tag(&format!("{name}-a"))), subscriber(&tag(&format!("{name}-o"))));
    for s in [&a, &o] {
        enter(&s.p, &r);
        let u = s.p.user.clone();
        floor::run(&r, Entry::of("ws_join", &u), |f, _| Some(f.ws_join(&u, true)));
        oxsfud::aff::set_pub_room(&s.p, Some(&r.id));
        floor::run(&r, Entry::of("ws_pub_select", &u), |f, _| Some(f.ws_pub_select(&u)));
    }
    let (mic, _) = published(&a.p, &r.id, Kind::Audio, Duplex::Half);
    let (cam, _) = published(&a.p, &r.id, Kind::Video, Duplex::Half);
    Stand { r, a, o, mic, cam }
}

impl Stand {
    fn me(&self) -> &str {
        &self.a.p.user
    }

    fn speak(&self) {
        rx(&self.r, self.me(), Mt::Request, 0);
        assert_eq!(self.r.floor.lock().expect("floor").holder().as_deref(), Some(self.me()), "stand check — a holds the floor");
        let g = self.r.exec.clock.lock().expect("clock").grant_no.expect("stand check — granted");
        floor::on_rtp(&self.r.id, self.me(), true, RtpSeen::Passed(g));
    }

    fn wait_turn(&self) {
        rx(&self.r, &self.o.p.user, Mt::Request, 0);
        rx(&self.r, self.me(), Mt::Request, 0);
        let f = self.r.floor.lock().expect("floor");
        assert_eq!(f.queue.iter().map(|w| w.u.as_str()).collect::<Vec<_>>(), vec![self.me()], "stand check — a waits behind o");
    }

    fn set(&self, st: &PubStream, d: &str) -> Res {
        let body = json!({ "room_id": self.r.id, "join_id": format!("j-{}", self.r.id), "track_id": st.track_id, "duplex": d });
        drive(async { ops::media::track_set(&ctx_of(&self.a.p), &body) })
    }

    fn add_again(&self, sts: &[&PubStream], d: &str) -> Res {
        let tracks: Vec<Value> = sts
            .iter()
            .map(|st| match st.kind {
                Kind::Audio => json!({ "kind": "audio", "ssrc": st.ssrc, "mid": st.mid, "pt": st.pt, "codec": "opus", "duplex": d }),
                Kind::Video => json!({ "kind": "video", "ssrc": st.ssrc, "mid": st.mid, "pt": st.pt, "codec": st.codec, "fmtp": st.fmtp, "duplex": d }),
            })
            .collect();
        let body = json!({ "room_id": self.r.id, "join_id": format!("j-{}", self.r.id), "mid_extmap_id": 9, "tracks": tracks });
        drive(async { ops::media::publish(&ctx_of(&self.a.p), &body) })
    }

    fn all(&self) -> String {
        let f = self.r.floor.lock().expect("floor");
        let floor = format!("{:?} speaker {:?} revoking {:?} queue {:?} seq {} timers {:?}", f.g, f.speaker, f.revoking, f.queue, f.seq, self.r.exec.clock.lock().expect("clock").timers);
        let grant = self.r.exec.clock.lock().expect("clock").grant_no;
        let tracks: Vec<String> = [&self.mic, &self.cam]
            .iter()
            .map(|t| format!("{:?} room {} listed {} muted {}", t.duplex(), t.room.load(), t.listed.load(Ordering::Acquire), t.muted.load(Ordering::Acquire)))
            .collect();
        let rows = self.o.t.snapshot("l1").mlines.into_iter().map(|m| format!("{}={:?}", m.mid, m.track_id)).collect::<Vec<_>>();
        let ext = self.a.p.publish.ext_ids.load().mid;
        format!("{floor} grant {grant:?} tracks {tracks:?} rows {rows:?} version {:?} mid ext {ext}", self.r.version())
    }
}

fn code(r: &Res) -> Option<u16> {
    r.as_ref().err().map(|f| f.code)
}

fn refused(s: &Stand, when: &str) {
    for (st, what) in [(&s.mic, "the mic"), (&s.cam, "the camera")] {
        let before = s.all();
        let set = s.set(st, "full");
        assert_eq!(code(&set), Some(FLOOR_ENGAGED), "SV-CODE-3023 연:RULE-PUB-SET-PROC TRACK_SET full of {what} while {when} is refused with 3023: {set:?}");
        assert_eq!(set.as_ref().err().map(|f| (f.name.as_str(), f.permanent)), Some(("FLOOR_ENGAGED", false)), "연:RULE-PUB-SET-FAIL the refusal says it can be done later");
        assert_eq!(s.all(), before, "연:RULE-PUB-SET-PROC the refused TRACK_SET of {what} while {when} changes nothing");
        let again = s.add_again(&[st], "full");
        assert_eq!(code(&again), Some(FLOOR_ENGAGED), "연:RULE-PUB-PUBLISH-PROC the same switch through PUBLISH_TRACKS of {what} while {when} is refused with 3023: {again:?}");
        assert_eq!(s.all(), before, "연:RULE-PUB-PUBLISH-PROC the refused PUBLISH_TRACKS of {what} while {when} changes nothing");
    }
    let before = s.all();
    let both = s.add_again(&[&s.mic, &s.cam], "full");
    assert_eq!(code(&both), Some(FLOOR_ENGAGED), "연:RULE-PUB-PUBLISH-PROC the whole request is refused while {when}: {both:?}");
    assert_eq!(s.all(), before, "연:RULE-PUB-PUBLISH-PROC neither item changed while {when}");
}

#[test]
fn a_speaker_cannot_turn_a_half_track_full() {
    let _g = serial();
    let s = stand("eng-talk");
    s.speak();
    refused(&s, "speaking");
}

#[test]
fn a_waiter_cannot_turn_a_half_track_full_and_keeps_the_turn() {
    let _g = serial();
    let s = stand("eng-wait");
    s.wait_turn();
    refused(&s, "waiting for a turn");
    rx(&s.r, &s.o.p.user, Mt::Release, 0);
    assert_eq!(s.r.floor.lock().expect("floor").holder().as_deref(), Some(s.me()), "연:RULE-PUB-SET-PROC the turn is kept — a is granted when o releases");
}

#[test]
fn a_speaker_being_revoked_cannot_turn_a_half_track_full() {
    let _g = serial();
    let s = stand("eng-revoke");
    s.speak();
    floor::run(&s.r, Entry::of("t2", ""), |f, _| Some(f.t2()));
    assert_eq!(s.r.floor.lock().expect("floor").g, G::Prevoke, "stand check — revoking a");
    refused(&s, "being revoked");
}

#[test]
fn after_the_release_the_same_switch_is_done() {
    let _g = serial();
    for (n, by_set) in [("eng-after-set", true), ("eng-after-add", false)] {
        let s = stand(n);
        s.speak();
        rx(&s.r, s.me(), Mt::Release, 0);
        for st in [&s.mic, &s.cam] {
            let res = if by_set { s.set(st, "full") } else { s.add_again(&[st], "full") };
            assert!(res.is_ok(), "연:RULE-PUB-SET-PROC after the release the switch is accepted: {res:?}");
            assert_eq!((st.duplex(), st.listed.load(Ordering::Acquire), st.room.load().as_str().to_string()), (Duplex::Full, true, s.r.id.clone()), "연:RULE-PUB-SET-PROC the track is full and listed");
        }
    }
}

#[test]
fn someone_elses_floor_does_not_block_the_switch() {
    let _g = serial();
    let s = stand("eng-other");
    rx(&s.r, &s.o.p.user, Mt::Request, 0);
    assert!(s.set(&s.mic, "full").is_ok(), "연:RULE-PUB-SET-PROC only the caller's own floor counts");
    assert_eq!(s.r.floor.lock().expect("floor").holder().as_deref(), Some(s.o.p.user.as_str()), "연:RULE-PUB-SET-PROC the other speaker keeps the floor");
}

#[test]
fn what_does_not_turn_half_into_full_is_not_refused_while_speaking() {
    let _g = serial();
    let s = stand("eng-noop");
    assert!(s.set(&s.cam, "full").is_ok(), "stand check — the camera is full before speaking");
    s.speak();
    let noop = s.set(&s.cam, "full").expect("연:PUB.S.set_noop an already full track answers noop while its owner speaks");
    assert_eq!(noop["noop"], json!(true), "연:PUB.S.set_noop noop comes before 3023");
    assert!(s.add_again(&[&s.cam], "full").is_ok(), "연:RULE-TRN-IDEMPOTENT a republished track that is already full is answered while its owner speaks — a rebuild does not lose the track");
    assert!(s.add_again(&[&s.mic], "half").is_ok(), "연:RULE-TRN-IDEMPOTENT a republished half mic is answered while its owner speaks");
    assert!(s.set(&s.cam, "half").is_ok(), "연:RULE-PUB-SET-PROC full to half is not refused while speaking");
    assert_eq!(s.r.floor.lock().expect("floor").holder().as_deref(), Some(s.me()), "stand check — the floor is untouched by all of these");
}

#[test]
fn a_grant_that_lands_first_refuses_the_switch_that_was_already_on_its_way() {
    let _g = serial();
    let s = stand("eng-race-grant");
    let me = s.me().to_string();
    let (ctx, body) = (ctx_of(&s.a.p), json!({ "room_id": s.r.id, "join_id": format!("j-{}", s.r.id), "track_id": s.mic.track_id, "duplex": "full" }));
    let mut f = s.r.floor.lock().expect("floor");
    let t = std::thread::spawn(move || ops::media::track_set(&ctx, &body));
    std::thread::sleep(Duration::from_millis(100));
    assert!(!t.is_finished(), "정:IMPL-PUB-TRACK-SET the switch is judged inside the room's floor lock");
    f.server_rx(&me, &Msg::new(Mt::Request, None, 0, 0), true, 30);
    drop(f);
    let res = t.join().expect("thread");
    assert_eq!(code(&res), Some(FLOOR_ENGAGED), "S-sym-IMPL-PUB-TRACK-SET-3① 정:IMPL-PUB-TRACK-SET the grant came first — the switch is refused: {res:?}");
    assert_eq!((s.mic.duplex(), s.r.floor.lock().expect("floor").holder()), (Duplex::Half, Some(me)), "정:IMPL-PUB-TRACK-SET the grant stands and the track stays half");
}

#[test]
fn a_request_that_lands_after_the_switch_reads_the_switched_track() {
    let _g = serial();
    let s = stand("eng-race-turn");
    let me = s.me().to_string();
    s.cam.set_duplex(Duplex::Full);
    let m = oxsig::floor::encode(&oxsig::floor::request(&s.r.id, None)).expect("mbcp");
    let frame = oxsig::dc::encode(oxsig::dc::SVC_FLOOR, &m).expect("frame");
    let tr = s.a.p.publish.clone();
    let f = s.r.floor.lock().expect("floor");
    let t = std::thread::spawn(move || floor::dc_in(&tr, &frame));
    std::thread::sleep(Duration::from_millis(100));
    s.mic.set_duplex(Duplex::Full);
    drop(f);
    t.join().expect("thread");
    let f = s.r.floor.lock().expect("floor");
    assert_eq!((f.g, f.holder()), (G::Idle, None), "S-sym-IMPL-PUB-TRACK-SET-3② 정:IMPL-FLR-LOCK whether {me} has a half track is read inside the floor lock — a request handled after the switch is not granted");
}
