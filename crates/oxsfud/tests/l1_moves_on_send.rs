// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-RTCP-TERMINATE · 정:RULE-RTCP-NACK-DOWN · 정:IMPL-SIM-SWITCH · model: claude-opus-5-5
//! 1층 동작 — 보낸 것만 센다: PLI 스로틀은 PLI 가 실제로 나간 차례에만 오르고 못 나간 요청은 미룬 채 남는다 · 줄의 키프레임 기다림은 그 줄로 키프레임이 실제로 나갔을 때 풀린다 · in-band demote 가 청한 PLI 도 재요청 시각을 찍어 ④ 재요청이 곧바로 겹치지 않는다(context 202612/20261210c 수리 M8 — U5-6 · U5-22).

mod support;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Once};
use std::time::Duration;

use oxsfud::fwd::rt::{self, StartCfg};
use oxsfud::fwd::{DownRow, LAYER_TOP, apply_row_cmd, send_down};
use oxsfud::link::{PathKey, Role, Transport};
use oxsfud::r#pub::PubTrack;
use oxsfud::rtcp::{PLI_HERE, PLI_INFRA, PLI_RETRY, request_pli};
use oxsfud::sim::{LayerState, admit, layer_state};
use oxsig::msg::Kind;

use support::*;

static MEDIA: Once = Once::new();

fn media() -> &'static Arc<rt::Media> {
    MEDIA.call_once(|| {
        let at = "127.0.0.1:0".parse().expect("addr");
        rt::start(StartCfg { bind: at, advertised: at, tcp_port: None, workers: 1, queue_limit: rt::DEFAULT_QUEUE_PACKETS }).expect("media");
    });
    rt::media().expect("stand check — the media layer is up")
}

fn srtp() -> webrtc_srtp::context::Context {
    let profile = webrtc_srtp::protection_profile::ProtectionProfile::Aes128CmHmacSha1_80;
    webrtc_srtp::context::Context::new(&[7u8; 16], &[9u8; 14], profile, None, None).expect("srtp context")
}

fn live_path(tr: &Transport) {
    let key = PathKey::Udp("127.0.0.1:9".parse().expect("addr"));
    tr.touch_pair(key, common::clock::steady_ms());
    tr.set_path(key);
}

#[test]
fn a_pli_that_did_not_go_out_leaves_the_throttle_and_stays_asked() {
    let _g = serial();
    sfu();
    let m = media();
    let tr = Transport::new(sfu().next_id(), "mos-pub", "ses-mos-pub", Role::Publish, 0, false);
    tr.ready.store(true, Ordering::Release);
    let st = stream("mos-pub", "mos-room", Kind::Video);
    let t = PubTrack::new(st.clone(), st.ssrc, st.rtx_ssrc, None, &tr);
    tr.ingress.store(Arc::new(HashMap::from([(t.ssrc, t.clone())])));
    m.workers[0].transports.lock().expect("transports").push(Arc::downgrade(&tr));
    request_pli(&t, PLI_INFRA);
    std::thread::sleep(Duration::from_millis(120));
    let (last, sent) = t.pli.lock().map(|p| (p.last_ms, p.sent)).expect("pli");
    assert_eq!(
        (last, sent),
        (0, 0),
        "정:IMPL-RTCP-TERMINATE 「스로틀은 보낼 때만 오른다」 — the publisher transport has no path, the PLI did not go out, so the throttle window must not close"
    );
    live_path(&tr);
    tr.srtp_tx.lock().expect("srtp").replace(srtp());
    assert!(
        wait_until(|| t.pli.lock().map(|p| p.sent == 1 && p.last_ms > 0).unwrap_or(false)),
        "정:IMPL-RTCP-TERMINATE the request was held, not dropped — once the path is up it goes out by itself (no new request was made)"
    );
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(t.pli.lock().map(|p| p.sent).expect("pli"), 1, "stand check — one request goes out once");
}

#[test]
fn the_keyframe_wait_is_released_only_by_a_keyframe_that_went_out() {
    let _g = serial();
    sfu();
    let m = media();
    let w = m.workers[0].clone();
    let conn = Transport::new(sfu().next_id(), "mos-sub", "ses-mos-sub", Role::Subscribe, 0, false);
    conn.ready.store(true, Ordering::Release);
    live_path(&conn);
    let row = DownRow::create(conn.clone(), "1".into(), Kind::Video, false, 4_242, None, Arc::new(AtomicU64::new(1)));
    row.since.store(1, Ordering::Release);
    apply_row_cmd(&row, 1, Some(oxsfud::sim::Start::Aim));
    row.nack.lock().expect("nack").on_key_request(1);
    let mut key = publisher_rtp();
    key.keyframe = true;
    send_down(&w, &row, &key);
    assert_eq!(row.sent.load(Ordering::Acquire), 0, "stand check — no SRTP context, nothing went out");
    assert!(
        row.nack.lock().expect("nack").key_asked_at().is_some(),
        "정:RULE-RTCP-NACK-DOWN ③ⓐ 「그 줄로 다음 키프레임이 나갈 때까지」 — a keyframe that was not sent does not clear the ask"
    );
    conn.srtp_tx.lock().expect("srtp").replace(srtp());
    key.seq = 2;
    send_down(&w, &row, &key);
    assert_eq!(row.sent.load(Ordering::Acquire), 1, "stand check — with a context the keyframe goes out");
    assert!(row.nack.lock().expect("nack").key_asked_at().is_none(), "정:RULE-RTCP-NACK-DOWN the keyframe that went out clears the ask (positive control)");
}

#[test]
fn an_in_band_demote_pli_starts_the_retry_wait() {
    let _g = serial();
    sfu();
    let tr = Transport::new(sfu().next_id(), "mos-sim", "ses-mos-sim", Role::Publish, 0, false);
    let st = stream("mos-sim", "mos-room", Kind::Video);
    let layers: Vec<Arc<PubTrack>> = (0..=LAYER_TOP).map(|rid| PubTrack::new(st.clone(), 0x2000_0000 + rid as u32, None, Some(rid), &tr)).collect();
    st.tracks.lock().expect("tracks").extend(layers.iter().cloned());
    let now = 50_000u64;
    st.layer_at[LAYER_TOP as usize].store(now - 1_500, Ordering::Release);
    let conn = Transport::new(sfu().next_id(), "mos-sim-sub", "ses-mos-sim-sub", Role::Subscribe, 0, false);
    let row = DownRow::create(conn, "1".into(), Kind::Video, false, 4_343, None, Arc::new(AtomicU64::new(1)));
    row.since.store(1, Ordering::Release);
    apply_row_cmd(&row, 1, Some(oxsfud::sim::Start::Aim));
    row.lstate.store(LayerState { layer: LAYER_TOP, target: LAYER_TOP, since: 0, start: oxsfud::sim::Start::Aim }.pack(), Ordering::Release);
    let m = &layers[1];
    assert!(!admit(&row, m, false, now), "stand check — m is not relayed before its keyframe");
    assert_eq!(layer_state(&row).target, 1, "stand check — h lags 1s+ and m comes: in-band demote to m");
    assert_ne!(m.pli_want.load(Ordering::Acquire) & PLI_HERE, 0, "stand check — the demote asks m for a keyframe");
    assert_eq!(row.pending_pli_at.load(Ordering::Acquire), now, "정:IMPL-SIM-SWITCH the in-band demote request starts the ④ wait like the adopt request does");
    m.pli_want.store(0, Ordering::Release);
    st.layer_at[1].store(now + 20, Ordering::Release);
    admit(&row, m, false, now + 20);
    assert_eq!(layer_state(&row).target, 1, "stand check — still waiting for m's keyframe");
    assert_eq!(
        m.pli_want.load(Ordering::Acquire) & PLI_RETRY,
        0,
        "정:IMPL-SIM-SWITCH 「④ 는 기다린 뒤다」 — the next m packet 20ms later does not retry right behind the demote request"
    );
}
