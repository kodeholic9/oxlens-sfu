// author: kodeholic (powered by Claude)
// spec: v1.16 · 정:RULE-RTCP-NACK-DOWN · 정:IMPL-RTCP-TERMINATE · model: claude-opus-5-6
//! 1층 동작 — 구독자가 키프레임을 청한 줄의 재전송은 올 키프레임이 있을 때만 멈춘다: 요청이 닿은 때와 발행 워커가 넘기는 때 사이 · 키프레임이 닿은 때와 그 줄로 나가는 때 사이 · 앞 키프레임 뒤에 닿아 스로틀 창에 막힌 요청 · 넘겼으나 답이 없는 요청에서 줄이 끝없이 막히지 않고 · 창에 막힌 옛 청함은 남의 까닭으로 넘어간 PLI 에 줄을 멈추지 않는다(context 202612/20261223c).

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use common::clock::steady_ms;
use oxsfud::fwd::{DownRow, send_down};
use oxsfud::ops::DROP_NAMES;
use oxsfud::rtcp::{on_nack, on_rtcp};

use support::*;

fn n(name: &str) -> u64 {
    DROP_NAMES.iter().position(|x| *x == name).map(|i| sfu().drops[i].load(Ordering::Relaxed)).unwrap_or(0)
}

struct Stand {
    sp: SimPub,
    v: Sub,
    row: Arc<DownRow>,
}

impl Stand {
    fn new(name: &str) -> Stand {
        let r = room(&tag(name));
        let sp = sim_publisher(&r, &format!("{name}-pub"));
        let (v, row) = sim_viewer(&r, &sp.st, &format!("{name}-sub"));
        sending(&v.p.subscribe);
        let s = Stand { sp, v, row };
        s.down(true);
        assert_eq!(s.row.sent.load(Ordering::Acquire), 1, "stand check — the row received its first keyframe");
        s
    }

    fn down(&self, key: bool) -> u16 {
        let w = media_up().workers[0].clone();
        let plain = ingest(&self.sp, 2, 0, key, 400);
        send_down(&w, &self.row, &pkt_of(&self.sp.layers[2], &plain));
        self.last_out()
    }

    fn last_out(&self) -> u16 {
        self.row.rw.lock().expect("rw").last.expect("stand check — something went down this row").seq
    }

    fn ask(&self) {
        let s = self.row.ssrc.to_be_bytes();
        on_rtcp(&media_up().workers[0].clone(), &self.v.p.subscribe, &[0x81, 206, 0, 2, 0, 0, 0, 1, s[0], s[1], s[2], s[3]]);
    }

    fn nack_fresh(&self) -> (u64, u64) {
        let seq = self.down(false);
        let (sent, held) = (self.v.p.subscribe.tx.retransmitted.load(Ordering::Relaxed), n("rtx_wait_key"));
        on_nack(&media_up().workers[0].clone(), &self.row, &[seq]);
        (self.v.p.subscribe.tx.retransmitted.load(Ordering::Relaxed) - sent, n("rtx_wait_key") - held)
    }

    fn passed(&self, at: u64, key_at: u64) {
        let h = &self.sp.layers[2];
        h.pli.lock().expect("pli").last_ms = at;
        h.last_keyframe_ms.store(key_at, Ordering::Release);
    }
}

const SENT: (u64, u64) = (1, 0);
const HELD: (u64, u64) = (0, 1);

#[test]
fn a_row_that_asked_holds_only_while_a_keyframe_is_due() {
    let _g = serial();
    let s = Stand::new("rh-w");
    assert_eq!(s.nack_fresh(), SENT, "stand check — a NACK on a row that never asked is answered");
    let now = steady_ms();
    s.passed(0, now.saturating_sub(5_000));
    s.ask();
    assert_eq!(
        s.nack_fresh(),
        SENT,
        "S-sym-RULE-RTCP-NACK-DOWN-7① the request arrived but the publisher's worker has not passed it yet — no keyframe is due, the NACK is answered"
    );
    let now = steady_ms();
    s.passed(now, now.saturating_sub(5_000));
    assert_eq!(s.nack_fresh(), HELD, "S-sym-RULE-RTCP-NACK-DOWN-7③ the request was passed and its keyframe has not come — the row holds");
    s.passed(now, now + 1);
    assert_eq!(
        s.nack_fresh(),
        SENT,
        "S-sym-RULE-RTCP-NACK-DOWN-7① the keyframe reached the server but has not gone down this row yet — the hold ends, nothing is stuck between the two"
    );
    s.passed(steady_ms().saturating_sub(1_001), 1);
    assert_eq!(s.nack_fresh(), SENT, "S-sym-RULE-RTCP-NACK-DOWN-7② a passed request nobody answers holds no longer than the throttle window");
}

#[test]
fn a_request_that_crossed_the_keyframe_does_not_stop_retransmission() {
    let _g = serial();
    let s = Stand::new("rh-x");
    sending(&s.sp.p.p.publish);
    media_up().workers[0].transports.lock().expect("transports").push(Arc::downgrade(&s.sp.p.p.publish));
    let h = &s.sp.layers[2];
    h.pli.lock().expect("pli").last_ms = 0;
    s.ask();
    assert!(wait_until(|| h.pli.lock().map(|p| p.last_ms > 0).unwrap_or(false)), "stand check — the publisher's worker passed the first request");
    assert_eq!(s.nack_fresh(), HELD, "S-sym-RULE-RTCP-NACK-DOWN-7③ the keyframe is on its way — the row holds (control)");
    std::thread::sleep(Duration::from_millis(5));
    s.down(true);
    assert_eq!(s.nack_fresh(), SENT, "stand check — the keyframe went down this row and ended the hold");
    let t0 = n("pli_throttled");
    s.ask();
    assert!(wait_until(|| n("pli_throttled") > t0), "stand check — the second request crossed the keyframe and was refused inside the throttle window");
    for i in 0..3 {
        assert_eq!(s.nack_fresh(), SENT, "S-sym-RULE-RTCP-NACK-DOWN-7① NACK {i} after a request that crossed the keyframe is answered — no keyframe is due");
    }
}

#[test]
fn an_old_ask_does_not_hold_when_a_request_passes_for_someone_else() {
    let _g = serial();
    let s = Stand::new("rh-o");
    let now = steady_ms();
    s.passed(now.saturating_sub(100), now.saturating_sub(50));
    s.ask();
    assert_eq!(s.nack_fresh(), SENT, "stand check — the request crossed the keyframe, no keyframe is due, the row recovers by retransmission");
    std::thread::sleep(Duration::from_millis(1_010));
    let now = steady_ms();
    s.passed(now, now.saturating_sub(5_000));
    for i in 0..3 {
        assert_eq!(
            s.nack_fresh(),
            SENT,
            "S-sym-RULE-RTCP-NACK-DOWN-8① NACK {i} — a request passed for someone else after this row's ask went older than the throttle window, the row does not hold"
        );
    }
    s.ask();
    s.passed(now, now.saturating_sub(5_000));
    assert_eq!(s.nack_fresh(), HELD, "S-sym-RULE-RTCP-NACK-DOWN-8② the row asks again while that keyframe is due — it holds (control)");
}
