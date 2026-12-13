// author: kodeholic (powered by Claude)
// spec: v1.12 · 정:IMPL-PUB-ADD · 정:RULE-PUB-STATE · model: claude-opus-5-5
//! 1층 제어 층 · 동작 — 발행 상태는 Created → Intended(`PUBLISH_TRACKS` 가 받아들임) → Active(첫 RTP)로만 간다 · 트랙(논리)을 먼저 만들고 업링크 스트림(물리)을 나중에 붙여 물리마다 제 트랙이 있다(고아 물리 0)(context 202611/20261124b 서버 규칙 갈래). 차례는 발행을 도중에 세워 잰다: 시험이 전역 트랙 표 잠금을 쥔 채 발행을 띄우고, 스트림이 사람 몫 표에 보이면 그 스트림의 물리 목록 잠금을 쥔 뒤 트랙 표를 놓는다 — 물리를 붙이는 자리에서 발행이 서므로 그때 본 상태 · 수신 색인이 「물리를 붙이기 전」의 사실이다(202612/20261210c E1 (다)).

mod support;

use std::sync::Arc;

use oxsfud::r#pub::PublishState;
use serde_json::json;

use support::*;

const SSRC: u32 = 0x5a5a_0001;

#[test]
fn a_publish_goes_created_intended_active_and_leaves_no_orphan_physical() {
    let _g = serial();
    let r = room(&tag("pst"));
    let u = subscriber(&tag("pst-u"));
    enter(&u.p, &r);
    oxsfud::aff::set_pub_room(&u.p, Some(&r.id));
    let body = json!({ "room_id": r.id, "join_id": format!("j-{}", r.id), "tracks": [{ "kind": "audio", "ssrc": SSRC, "mid": "0", "pt": 111, "duplex": "full" }] });
    let s = sfu();
    let mine = s.pubs.ctx(&u.p.user);
    let table = s.tracks.lock().expect("tracks");
    let c = ctx_of(&u.p);
    let run = std::thread::spawn(move || oxsfud::ops::media::publish(&c, &body));
    let mut seen = None;
    assert!(
        wait_until(|| {
            seen = mine.streams.lock().ok().and_then(|g| g.values().find(|x| x.ssrc == SSRC).cloned());
            seen.is_some()
        }),
        "stand check — the publish made its stream and stopped at the held track table"
    );
    let st = seen.expect("stream");
    let held = st.tracks.lock().expect("physical");
    drop(table);
    let intended = wait_until(|| *st.state.lock().expect("state") == PublishState::Intended);
    let attached = u.p.publish.ingress.load().contains_key(&SSRC);
    assert!(
        intended && held.is_empty() && !attached,
        "SV-STATE-PUBLISH-STATE the logical track is made (and Intended) before its physical is attached — Intended {intended} · physical {} · in the ingress index {attached}",
        held.len()
    );
    drop(held);
    let res = run.join().expect("publish thread");
    assert!(res.is_ok(), "stand check — PUBLISH_TRACKS add accepted: {res:?}");
    assert!(sfu().pubs.get(&u.p.user).and_then(|c| c.by_ssrc(SSRC)).is_some_and(|x| Arc::ptr_eq(&x, &st)), "stand check — the stream is registered");
    assert_eq!(*st.state.lock().expect("state"), PublishState::Intended, "SV-STATE-PUBLISH-STATE accepting the publish takes the stream to Intended");
    let phys = st.physical();
    assert_eq!(phys.len(), 1, "stand check — one physical uplink stream for a plain audio publish");
    assert!(phys.iter().all(|t| Arc::ptr_eq(&t.stream, &st)), "SV-STATE-PUBLISH-STATE every physical belongs to its logical track — no orphan physical");
    oxsfud::ops::media::activate(&st);
    assert_eq!(*st.state.lock().expect("state"), PublishState::Active, "SV-STATE-PUBLISH-STATE the first RTP takes the stream to Active");
}
