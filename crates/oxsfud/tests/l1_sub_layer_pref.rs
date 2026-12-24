// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:SUB.op.SUBSCRIBE_LAYER · 연:RULE-SUB-FILL · 연:RULE-SUB-LAYER-BY-TRACK-ID · 연:RULE-SUB-EGRESS-ACKED · 연:RULE-SUB-TGATE · 연:R-SUB-READY-PER-ROOM · 정:IMPL-SUB-TABLE · 정:IMPL-SUB-READY-GATE · 정:IMPL-PUB-RID-SPATIAL · 정:IMPL-SIM-SWITCH · 정:RULE-SIM-TICK · model: claude-opus-5-5
//! 1층 구독 — `priority` 기본 128 · 층 상한 · 우선순위는 트랙을 따라간다(줄에 남지 않는다 · 줄 밖 트랙에 준 값은 실릴 때 든다) · 배분 무게 = 그 줄 트랙의 우선순위 · 줄 재배정 리셋은 자동 공간 상한과 「배분받음」을 처음으로 · 한 차례에 비우고 다시 실은 줄은 줄 명령 하나 · T-gate 시한은 확인된 차례까지 올려 줄을 연다(audio 포함) · `READY` 하나가 그 연결의 게이트를 다 푼다.

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use oxsfud::fwd::{LAYER_TOP, row_gate};
use oxsfud::ops;
use oxsfud::r#pub::{PubStream, PubTrack, StreamInit};
use oxsfud::sub::{PRIORITY_DEFAULT, T_GATE_MS};
use oxsig::msg::{Duplex, Kind};
use serde_json::json;

use support::*;

fn jid(r: &str) -> String {
    format!("j-{r}")
}

fn sim_stream(p: &oxsfud::link::Peer, room: &str, n: u32) -> Arc<PubStream> {
    let s = sfu();
    let st = PubStream::new(StreamInit {
        track_id: tag("sim"),
        user: p.user.clone(),
        session: p.session.clone(),
        kind: Kind::Video,
        mid: n.to_string(),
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
    let t = PubTrack::new(st.clone(), 0x0b08_0000 + n, None, Some(0), &p.publish);
    st.tracks.lock().expect("tracks").push(t);
    st.listed.store(true, Ordering::Release);
    st
}

fn layer(v: &Sub, room: &str, target: serde_json::Value) {
    let res = ops::media::subscribe_layer(&ctx_of(&v.p), &json!({ "room_id": room, "join_id": jid(room), "targets": [target] }));
    assert!(res.is_ok(), "stand check — SUBSCRIBE_LAYER accepted: {res:?}");
}

fn twenty_six(name: &str, r: &oxsfud::room::Room, v: &Sub) -> Vec<Arc<PubStream>> {
    let mut out = Vec::new();
    for i in 0..26 {
        let p = subscriber(&tag(&format!("{name}-p{i}")));
        enter(&p.p, r);
        let (st, _) = published(&p.p, &r.id, Kind::Video, Duplex::Full);
        list(&st, true);
        out.push(st);
        ops::media::resync_peer(&v.p, false);
    }
    out
}

#[test]
fn an_untouched_track_ranks_at_128_above_one_lowered_to_1() {
    let _g = serial();
    let r = room(&tag("pr"));
    let v = subscriber(&tag("pr-v"));
    enter(&v.p, &r);
    let all = twenty_six("pr", &r, &v);
    let held: Vec<&Arc<PubStream>> = all.iter().filter(|s| holds(&v.t, &s.track_id, &r.id)).collect();
    assert_eq!(held.len(), 25, "stand check — video cap 25");
    let waiting = all.iter().find(|s| !holds(&v.t, &s.track_id, &r.id)).cloned().expect("stand check — one waits");
    assert_eq!(v.t.pref(&waiting.track_id), (PRIORITY_DEFAULT, false), "연:SUB.op.SUBSCRIBE_LAYER priority 기본 128 — 안 정한 트랙");
    let x = held[0].clone();
    layer(&v, &r.id, json!({ "track_id": x.track_id, "priority": 1 }));
    assert!(
        !holds(&v.t, &x.track_id, &r.id) && holds(&v.t, &waiting.track_id, &r.id),
        "연:RULE-SUB-FILL video 는 priority 높은 것부터 — 1 로 낮춘 트랙이 밀리고 기본값(128) 트랙이 실린다"
    );
}

#[test]
fn layer_caps_and_priority_follow_the_track_not_the_row() {
    let _g = serial();
    let r = room(&tag("cap"));
    let v = subscriber(&tag("cap-v"));
    enter(&v.p, &r);
    let p = subscriber(&tag("cap-p"));
    enter(&p.p, &r);
    let x = sim_stream(&p.p, &r.id, 1);
    ops::media::resync_peer(&v.p, false);
    let row = row_of(&v.t, Kind::Video, &x.track_id);
    assert_eq!((row.cap.load(Ordering::Acquire), oxsfud::sim::weight(&row)), (LAYER_TOP, PRIORITY_DEFAULT), "정:IMPL-PUB-RID-SPATIAL 처음은 상한 없음 · 정:RULE-SIM-TICK 무게 = 우선순위 기본 128");
    layer(&v, &r.id, json!({ "track_id": x.track_id, "spatial": 0, "temporal": 0, "priority": 7 }));
    assert_eq!((row.cap.load(Ordering::Acquire), row.t_cap.load(Ordering::Acquire), oxsfud::sim::weight(&row)), (0, 0, 7), "stand check — the loaded track's row takes its caps and weight");
    ops::media::remove_streams(&p.p, std::slice::from_ref(&x));
    let q = subscriber(&tag("cap-q"));
    enter(&q.p, &r);
    let y = sim_stream(&q.p, &r.id, 2);
    let z_owner = subscriber(&tag("cap-z"));
    enter(&z_owner.p, &r);
    let z = sim_stream(&z_owner.p, &r.id, 3);
    layer(&v, &r.id, json!({ "track_id": z.track_id, "spatial": 1, "priority": 9 }));
    ops::media::resync_peer(&v.p, false);
    let ry = row_of(&v.t, Kind::Video, &y.track_id);
    assert!(Arc::ptr_eq(&ry, &row), "stand check — the untouched track Y takes X's freed row");
    assert_eq!(
        (ry.cap.load(Ordering::Acquire), ry.t_cap.load(Ordering::Acquire), oxsfud::sim::weight(&ry)),
        (LAYER_TOP, oxsfud::sim::temporal::TL_NONE, PRIORITY_DEFAULT),
        "연:RULE-SUB-LAYER-BY-TRACK-ID 대상은 track_id — X 에 준 상한 · 무게가 그 줄의 다음 트랙에 남았다"
    );
    let rz = row_of(&v.t, Kind::Video, &z.track_id);
    assert_eq!((rz.cap.load(Ordering::Acquire), oxsfud::sim::weight(&rz)), (1, 9), "연:RULE-SUB-LAYER-BY-TRACK-ID 줄 밖에 있을 때 준 상한 · 우선순위가 실릴 때 든다");
}

#[test]
fn a_reassigned_row_starts_its_layer_allocation_afresh() {
    let _g = serial();
    let r = room(&tag("rs"));
    let v = subscriber(&tag("rs-v"));
    enter(&v.p, &r);
    let p = subscriber(&tag("rs-p"));
    enter(&p.p, &r);
    let x = sim_stream(&p.p, &r.id, 1);
    ops::media::resync_peer(&v.p, false);
    let row = row_of(&v.t, Kind::Video, &x.track_id);
    let key = Arc::as_ptr(&row) as usize;
    row.auto_cap.store(oxsfud::fwd::LAYER_PAUSE, Ordering::Release);
    {
        let mut s = v.t.conn.rtc.sim.lock().expect("sim");
        s.allocated.insert(key, true);
        s.priced = vec![1, 2, 3];
    }
    let next = row.applied.load(Ordering::Acquire) + 1;
    assert!(oxsfud::fwd::apply_row_cmd(&row, next, Some(oxsfud::sim::Start::Aim)), "stand check — a reassign row command applies");
    let s = v.t.conn.rtc.sim.lock().expect("sim");
    assert_eq!(row.auto_cap.load(Ordering::Acquire), LAYER_TOP, "정:IMPL-SIM-SWITCH 재배정 리셋은 자동 공간 상한을 맨 위로(앞 출처의 멈춤 · l 이 새 출처에 남지 않게)");
    assert!(!s.allocated.contains_key(&key) && s.priced.is_empty(), "정:RULE-SIM-TICK 재배정된 줄은 배분받은 적 없는 줄 · 꼴이 바뀐 것으로 다시 배분한다");
}

#[test]
fn a_row_emptied_and_reloaded_in_one_turn_is_one_row_command() {
    let _g = serial();
    let r = room(&tag("one"));
    let v = subscriber(&tag("one-v"));
    enter(&v.p, &r);
    let all = twenty_six("one", &r, &v);
    let waiting = all.iter().find(|s| !holds(&v.t, &s.track_id, &r.id)).cloned().expect("stand check — one waits");
    let victim = all.iter().find(|s| holds(&v.t, &s.track_id, &r.id)).cloned().expect("stand check");
    let row = row_of(&v.t, Kind::Video, &victim.track_id);
    row.rw.lock().expect("rw").src = Some(777);
    for s in all.iter().filter(|s| s.track_id != victim.track_id) {
        v.t.set_pref(&s.track_id, Some(200), None);
    }
    let out = ops::media::resync_peer(&v.p, false);
    let on_row: Vec<_> = out.changes.iter().filter(|c| Arc::ptr_eq(&c.down, &row)).collect();
    assert!(holds(&v.t, &waiting.track_id, &r.id) && Arc::ptr_eq(&row_of(&v.t, Kind::Video, &waiting.track_id), &row), "stand check — the waiting track takes the victim's row");
    assert_eq!(on_row.len(), 1, "정:IMPL-SUB-TABLE 줄 명령(줄 · 세대) — 한 차례의 한 줄은 명령 하나");
    assert_eq!(row.rw.lock().expect("rw").src, None, "정:IMPL-SUB-TABLE 새 트랙을 실은 명령의 초기화가 적용된다 — 재기록기 출처가 옛 트랙 것으로 남았다");
}

#[test]
fn t_gate_timeout_confirms_the_turn_so_audio_and_video_flow() {
    let _g = serial();
    let r = room(&tag("tg"));
    let v = subscriber(&tag("tg-v"));
    enter(&v.p, &r);
    let p = subscriber(&tag("tg-p"));
    enter(&p.p, &r);
    let (sv, _) = published(&p.p, &r.id, Kind::Video, Duplex::Full);
    let (sa, _) = published(&p.p, &r.id, Kind::Audio, Duplex::Full);
    list(&sv, true);
    list(&sa, true);
    ops::media::resync_peer(&v.p, false);
    let (rv, ra) = (row_of(&v.t, Kind::Video, &sv.track_id), row_of(&v.t, Kind::Audio, &sa.track_id));
    assert_eq!((row_gate(&sv, &rv), row_gate(&sa, &ra)), (Some("row_gate"), Some("row_gate")), "stand check — before READY both rows are shut");
    let oxsfud::sub::GateRelease { released, became } = v.t.gate_timeouts(common::clock::steady_ms() + T_GATE_MS + 1);
    assert_eq!(released.len(), 1, "정:IMPL-SUB-READY-GATE 시한 해제는 한 번 관측된다");
    assert_eq!(
        (row_gate(&sv, &rv), row_gate(&sa, &ra)),
        (None, None),
        "연:RULE-SUB-TGATE 「READY 가 사라졌을 때 그 서버가 스스로 푼다」 · 정:IMPL-SUB-READY-GATE 「시한 뒤 패킷은 흐른다」 — audio 까지 줄이 닫혀 있다"
    );
    assert!(
        [&sv.track_id, &sa.track_id].iter().all(|t| became.iter().any(|(x, _)| x == *t)),
        "정:RULE-SUB-STATE 시한이 확인한 줄은 Active 다: {became:?}"
    );
}

#[test]
fn t_gate_stands_in_for_a_lost_ready_of_any_row_and_any_turn() {
    let _g = serial();
    let r = room(&tag("tr"));
    let v = subscriber(&tag("tr-v"));
    enter(&v.p, &r);
    let p = subscriber(&tag("tr-p"));
    enter(&p.p, &r);
    let (sa, _) = published(&p.p, &r.id, Kind::Audio, Duplex::Full);
    list(&sa, true);
    ops::media::resync_peer(&v.p, false);
    let ra = row_of(&v.t, Kind::Audio, &sa.track_id);
    assert_eq!(row_gate(&sa, &ra), Some("row_gate"), "stand check — before READY the row is shut");
    assert!(v.t.gate_timeouts(common::clock::steady_ms() + T_GATE_MS / 2).released.is_empty(), "연:RULE-SUB-TGATE not before T-gate");
    assert_eq!(row_gate(&sa, &ra), Some("row_gate"), "연:RULE-SUB-EGRESS-ACKED shut until READY or T-gate");
    let first = v.t.gate_timeouts(common::clock::steady_ms() + T_GATE_MS + 1);
    assert_eq!(row_gate(&sa, &ra), None, "CP-TIMER-T-GATE④ 연:RULE-SUB-EGRESS-ACKED 「시한은 사라진 READY 를 대신한다」 — 음성만 있는 방에서도 줄이 열린다");
    assert_eq!(first.released.iter().map(|(x, _)| x.clone()).collect::<Vec<_>>(), vec![r.id.clone()], "정:IMPL-SUB-READY-GATE 시한 해제는 방마다 한 번 관측된다");
    assert!(v.t.gate_timeouts(common::clock::steady_ms() + 2 * T_GATE_MS).released.is_empty(), "정:IMPL-SUB-READY-GATE 한 번만");

    let (sb, _) = published(&p.p, &r.id, Kind::Video, Duplex::Full);
    list(&sb, true);
    ops::media::resync_peer(&v.p, false);
    v.t.ready(&r.id, v.t.arev(), common::clock::steady_ms());
    let (sc, _) = published(&p.p, &r.id, Kind::Video, Duplex::Full);
    list(&sc, true);
    ops::media::resync_peer(&v.p, false);
    let rc = row_of(&v.t, Kind::Video, &sc.track_id);
    assert_eq!(row_gate(&sc, &rc), Some("row_gate"), "stand check — the row added after the first READY waits for its own READY");
    let later = v.t.gate_timeouts(common::clock::steady_ms() + T_GATE_MS + 1);
    assert_eq!(row_gate(&sc, &rc), None, "CP-TIMER-T-GATE④ 연:RULE-SUB-EGRESS-ACKED 「시한은 사라진 READY 를 대신한다」 — 첫 READY 뒤에 붙은 트랙의 줄도 열린다");
    assert!(later.became.iter().any(|(t, _)| *t == sc.track_id), "정:RULE-SUB-STATE 시한이 확인한 줄은 Active 다");
}

#[test]
fn one_ready_opens_every_gate_of_that_connection() {
    let _g = serial();
    let (a, b) = (room(&tag("rd-a")), room(&tag("rd-b")));
    let v = subscriber(&tag("rd-v"));
    enter(&v.p, &a);
    enter(&v.p, &b);
    let (pa, pb) = (subscriber(&tag("rd-pa")), subscriber(&tag("rd-pb")));
    enter(&pa.p, &a);
    enter(&pb.p, &b);
    let (sa, _) = published(&pa.p, &a.id, Kind::Video, Duplex::Full);
    let (sb, _) = published(&pb.p, &b.id, Kind::Video, Duplex::Full);
    list(&sa, true);
    list(&sb, true);
    ops::media::resync_peer(&v.p, false);
    let arev = v.t.arev();
    let res = ops::media::ready(&ctx_of(&v.p), &json!({ "room_id": a.id, "join_id": jid(&a.id), "arev": arev }));
    assert!(res.is_ok(), "stand check — READY for room A: {res:?}");
    let (ra, rb) = (row_of(&v.t, Kind::Video, &sa.track_id), row_of(&v.t, Kind::Video, &sb.track_id));
    assert_eq!(row_gate(&sa, &ra), None, "stand check — room A flows");
    assert_eq!(row_gate(&sb, &rb), None, "연:R-SUB-READY-PER-ROOM 막아 둔 것을 푼다 = 그 서버의 내 것 전부 — 한 번이면 족하다");
    assert_eq!(v.t.ready_at(&b.id), None, "연:R-SUB-READY-PER-ROOM 정체 판정 시작(그 방 몫)은 room_id 의 방에만");
}
