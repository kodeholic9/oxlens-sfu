// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-RTCP-TERMINATE · 정책:media · model: claude-opus-5-5
//! 1층 — 서버가 짓는 업링크 RTCP 의 주기와 대기(정책 키 넷 · context 202612/20261219a P2-1): Ingress RR · REMB 는 정책 주기마다 · 받은 RTP 가 없는 칸을 정책 칸 수만큼 센 스트림은 블록 · REMB 에서 빠지고 · 모두 빠진 연결엔 정책 간격마다 블록 없는 RR. 기본값은 RR · REMB 1,000ms · 대기 8 칸(libwebrtc 수신 쪽 8 초 · 20261221 결재) · 빈 RR 5,000ms.

mod support;

use std::sync::Arc;

use oxsfud::link::{Role, Transport};
use oxsfud::r#pub::PubTrack;
use oxsfud::rtcp::core::{RecvStats, UpKnobs, remb_ssrcs, stream_idle};
use oxsfud::rtcp::{UpOut, up_knobs, uplink_rtcp};
use oxsig::msg::Kind;

use support::*;

const REMB: Option<u64> = Some(5_000_000);

fn knobs(rr_ms: u64, remb_ms: u64, idle_periods: u16, idle_rr_ms: u64) -> UpKnobs {
    UpKnobs { rr_ms, remb_ms, idle_periods, idle_rr_ms }
}

fn rig(user: &str, n: usize) -> (Arc<Transport>, Vec<Arc<PubTrack>>) {
    let tr = Transport::new(sfu().next_id(), user, &format!("ses-{user}"), Role::Publish, 0, false);
    let ts = (0..n)
        .map(|_| {
            let st = stream(user, "idle-room", Kind::Audio);
            PubTrack::new(st.clone(), st.ssrc, None, None, &tr)
        })
        .collect();
    (tr, ts)
}

fn feed(t: &PubTrack, at_ms: u64) {
    let mut r = t.recv.lock().expect("recv");
    let base = r.packets as u16;
    for i in 0..3u16 {
        r.update(base.wrapping_add(i).wrapping_add(100), 960 * (base as u32 + i as u32), at_ms, 80);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Pkt {
    Rr(u32),
    Empty,
    Remb(Vec<u32>),
}

fn read(out: &UpOut) -> Vec<Pkt> {
    out.packets
        .iter()
        .map(|b| match (b[0] & 0x1f, b[1]) {
            (1, 201) => Pkt::Rr(u32::from_be_bytes([b[8], b[9], b[10], b[11]])),
            (0, 201) => Pkt::Empty,
            (15, 206) => Pkt::Remb(b[20..].chunks(4).map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]])).collect()),
            other => panic!("unexpected RTCP {other:?}"),
        })
        .collect()
}

#[test]
fn the_rr_and_remb_periods_are_the_policy_values() {
    let _g = serial();
    sfu();
    assert_eq!(up_knobs(&common::policy::Policy::default().media), knobs(1_000, 1_000, 8, 5_000), "PL-KEY-MEDIA-RTCP-RR-MS PL-KEY-MEDIA-RTCP-REMB-MS PL-KEY-MEDIA-RTCP-IDLE-PERIODS PL-KEY-MEDIA-RTCP-IDLE-RR-MS the defaults — 1,000ms each, idle after eight quiet periods (libwebrtc 8s), an empty RR every 5,000ms");
    let p = common::policy::Policy::parse("[media]\nrtcp_rr_ms = 500\nrtcp_remb_ms = 2000\nrtcp_idle_periods = 3\nrtcp_idle_rr_ms = 7000\n").expect("policy");
    assert_eq!(up_knobs(&p.media), knobs(500, 2_000, 3, 7_000), "PL-KEY-MEDIA-RTCP-RR-MS PL-KEY-MEDIA-RTCP-REMB-MS PL-KEY-MEDIA-RTCP-IDLE-PERIODS PL-KEY-MEDIA-RTCP-IDLE-RR-MS each key reaches its own knob");
    let (tr, ts) = rig("idle-period", 1);
    let s = ts[0].ssrc;
    feed(&ts[0], 9_900);
    let k = knobs(500, 2_000, 0, 5_000);
    let step = |now| read(&uplink_rtcp(&tr, &ts, &k, REMB, now));
    assert_eq!(step(10_000), vec![Pkt::Rr(s), Pkt::Remb(vec![s])], "stand check — the first tick sends both");
    assert_eq!(step(10_499), vec![], "PL-KEY-MEDIA-RTCP-RR-MS nothing inside the 500ms RR period");
    assert_eq!(step(10_500), vec![Pkt::Rr(s)], "PL-KEY-MEDIA-RTCP-RR-MS the RR comes on the 500ms policy period, not the old 1,000ms");
    assert_eq!(step(11_000), vec![Pkt::Rr(s)], "PL-KEY-MEDIA-RTCP-REMB-MS no REMB inside the 2,000ms REMB period");
    assert_eq!(step(11_500), vec![Pkt::Rr(s)], "PL-KEY-MEDIA-RTCP-REMB-MS still inside the REMB period");
    assert_eq!(step(12_000), vec![Pkt::Rr(s), Pkt::Remb(vec![s])], "PL-KEY-MEDIA-RTCP-REMB-MS the REMB comes on the 2,000ms policy period");
    let (tr, ts) = rig("idle-default", 1);
    let s = ts[0].ssrc;
    feed(&ts[0], 19_900);
    let k = up_knobs(&common::policy::Policy::default().media);
    let step = |now| read(&uplink_rtcp(&tr, &ts, &k, REMB, now));
    assert_eq!(step(20_000), vec![Pkt::Rr(s), Pkt::Remb(vec![s])], "PL-KEY-MEDIA-RTCP-RR-MS default — first tick");
    assert_eq!(step(20_999), vec![], "PL-KEY-MEDIA-RTCP-RR-MS default — nothing inside 1,000ms");
    feed(&ts[0], 20_900);
    assert_eq!(step(21_000), vec![Pkt::Rr(s), Pkt::Remb(vec![s])], "PL-KEY-MEDIA-RTCP-RR-MS PL-KEY-MEDIA-RTCP-REMB-MS default — RR and REMB every 1,000ms while the stream flows");
    for t in (22_000..=28_000).step_by(1_000) {
        assert_eq!(step(t), vec![Pkt::Rr(s), Pkt::Remb(vec![s])], "PL-KEY-MEDIA-RTCP-IDLE-PERIODS default 8 — up to seven quiet periods the block and the REMB stay ({t})");
    }
    assert_eq!(step(29_000), vec![], "PL-KEY-MEDIA-RTCP-IDLE-PERIODS default 8 — the eighth quiet period leaves the block and the REMB");
}

#[test]
fn quiet_periods_count_rr_periods_without_a_packet() {
    let mut r = RecvStats::new(48_000);
    assert_eq!(r.close_period(), 1, "PL-KEY-MEDIA-RTCP-IDLE-PERIODS a period with no packet counts one");
    r.update(100, 0, 0, 80);
    assert_eq!(r.close_period(), 0, "PL-KEY-MEDIA-RTCP-IDLE-PERIODS one packet in the period resets the count");
    assert_eq!((r.close_period(), r.close_period()), (1, 2), "PL-KEY-MEDIA-RTCP-IDLE-PERIODS consecutive quiet periods add up");
    assert_eq!(r.quiet_periods(), 2, "PL-KEY-MEDIA-RTCP-IDLE-PERIODS the count is read between periods without moving it");
    assert!(!stream_idle(0, 1_000), "PL-KEY-MEDIA-RTCP-IDLE-PERIODS 0 never counts a stream idle");
    assert!(!stream_idle(3, 2), "PL-KEY-MEDIA-RTCP-IDLE-PERIODS fewer quiet periods than the policy is still flowing");
    assert!(stream_idle(3, 3), "PL-KEY-MEDIA-RTCP-IDLE-PERIODS the policy count of quiet periods is idle");
    assert_eq!(remb_ssrcs(1, &[(7, 0), (8, 1)]), vec![7], "S-sym-IMPL-RTCP-TERMINATE-16② an idle stream leaves the REMB list");
    assert_eq!(remb_ssrcs(0, &[(7, 0), (8, 9)]), vec![7, 8], "S-sym-IMPL-RTCP-TERMINATE-16① no idle split keeps every stream");
}

#[test]
fn a_quiet_stream_leaves_rr_and_remb_only_when_the_policy_counts_it() {
    let _g = serial();
    sfu();
    let (tr, ts) = rig("idle-one", 2);
    let (a, b) = (ts[0].ssrc, ts[1].ssrc);
    let k = knobs(1_000, 1_000, 1, 0);
    let step = |now| {
        let out = uplink_rtcp(&tr, &ts, &k, REMB, now);
        (read(&out), out.idle)
    };
    feed(&ts[0], 900);
    feed(&ts[1], 900);
    assert_eq!(step(1_000), (vec![Pkt::Rr(a), Pkt::Rr(b), Pkt::Remb(vec![a, b])], None), "stand check — both streams flowed");
    feed(&ts[0], 1_900);
    assert_eq!(step(2_000), (vec![Pkt::Rr(a), Pkt::Remb(vec![a])], None), "S-sym-IMPL-RTCP-TERMINATE-16② the quiet stream has no RR block and is not in the REMB");
    assert_eq!(step(3_000), (vec![], Some(true)), "S-sym-IMPL-RTCP-TERMINATE-16② every stream idle — no block, no REMB, the connection turns idle");
    feed(&ts[1], 3_900);
    assert_eq!(step(4_000), (vec![Pkt::Rr(b), Pkt::Remb(vec![b])], Some(false)), "S-sym-IMPL-RTCP-TERMINATE-16③ one packet brings the stream back on the next period");

    let (tr, ts) = rig("idle-off", 2);
    let (a, b) = (ts[0].ssrc, ts[1].ssrc);
    let k = knobs(1_000, 1_000, 0, 0);
    feed(&ts[0], 900);
    feed(&ts[1], 900);
    for now in [1_000, 2_000, 3_000] {
        let out = uplink_rtcp(&tr, &ts, &k, REMB, now);
        assert_eq!((read(&out), out.idle), (vec![Pkt::Rr(a), Pkt::Rr(b), Pkt::Remb(vec![a, b])], None), "S-sym-IMPL-RTCP-TERMINATE-16① PL-KEY-MEDIA-RTCP-IDLE-PERIODS 0 — quiet streams keep their blocks and REMB (old behaviour) at {now}");
    }

    let (tr, ts) = rig("idle-three", 1);
    let a = ts[0].ssrc;
    let k = knobs(1_000, 1_000, 3, 0);
    feed(&ts[0], 900);
    let got: Vec<Vec<Pkt>> = [1_000, 2_000, 3_000, 4_000].iter().map(|now| read(&uplink_rtcp(&tr, &ts, &k, None, *now))).collect();
    assert_eq!(got, vec![vec![Pkt::Rr(a)], vec![Pkt::Rr(a)], vec![Pkt::Rr(a)], vec![]], "PL-KEY-MEDIA-RTCP-IDLE-PERIODS 3 — two quiet periods still carry the block, the third does not");
}

#[test]
fn an_idle_connection_gets_an_empty_rr_on_the_policy_interval() {
    let _g = serial();
    sfu();
    let (tr, ts) = rig("idle-rr", 1);
    let a = ts[0].ssrc;
    let k = knobs(1_000, 1_000, 1, 5_000);
    let step = |now| read(&uplink_rtcp(&tr, &ts, &k, None, now));
    feed(&ts[0], 900);
    assert_eq!(step(1_000), vec![Pkt::Rr(a)], "stand check — flowing");
    feed(&ts[0], 1_900);
    assert_eq!(step(2_000), vec![Pkt::Rr(a)], "stand check — still flowing");
    for now in [3_000, 4_000, 5_000, 6_000, 6_999] {
        assert_eq!(step(now), vec![], "PL-KEY-MEDIA-RTCP-IDLE-RR-MS nothing before the interval after the last block RR ({now})");
    }
    let out = uplink_rtcp(&tr, &ts, &k, None, 7_000);
    assert_eq!(read(&out), vec![Pkt::Empty], "PL-KEY-MEDIA-RTCP-IDLE-RR-MS the empty RR comes 5,000ms after the last block RR");
    assert_eq!(out.packets[0], vec![0x80, 201, 0, 1, 0, 0, 0, 1], "PL-KEY-MEDIA-RTCP-IDLE-RR-MS RC 0 · PT 201 · length 1 · sender SSRC 1");
    for now in [8_000, 9_000, 10_000, 11_000] {
        assert_eq!(step(now), vec![], "PL-KEY-MEDIA-RTCP-IDLE-RR-MS none inside the interval ({now})");
    }
    assert_eq!(step(12_000), vec![Pkt::Empty], "PL-KEY-MEDIA-RTCP-IDLE-RR-MS then every 5,000ms");
    feed(&ts[0], 12_500);
    assert_eq!(step(13_000), vec![Pkt::Rr(a)], "PL-KEY-MEDIA-RTCP-IDLE-RR-MS flowing again — blocks, no empty RR");

    let (tr, ts) = rig("idle-rr-never", 1);
    let k = knobs(1_000, 1_000, 1, 5_000);
    let step = |now| read(&uplink_rtcp(&tr, &ts, &k, None, now));
    assert_eq!(step(1_000), vec![], "PL-KEY-MEDIA-RTCP-IDLE-RR-MS a stream that never sent — idle from the first period");
    assert_eq!(step(5_999), vec![], "PL-KEY-MEDIA-RTCP-IDLE-RR-MS never-sent — nothing before the interval from the idle turn");
    assert_eq!(step(6_000), vec![Pkt::Empty], "PL-KEY-MEDIA-RTCP-IDLE-RR-MS never-sent — the first empty RR is one interval after turning idle");

    let (tr, ts) = rig("idle-rr-silent", 1);
    let k = knobs(1_000, 1_000, 1, 0);
    feed(&ts[0], 900);
    let sent: usize = (1..=30).map(|i| read(&uplink_rtcp(&tr, &ts, &k, REMB, i * 1_000)).iter().filter(|p| **p == Pkt::Empty).count()).sum();
    assert_eq!(sent, 0, "PL-KEY-MEDIA-RTCP-IDLE-RR-MS 0 = silence — no empty RR in 30s of idle");

    for (name, fed, want) in [("idle-rr-default", true, (1, 4)), ("idle-rr-default-never", false, (1, 5))] {
        let (tr, ts) = rig(name, 1);
        let k = up_knobs(&common::policy::Policy::default().media);
        if fed {
            feed(&ts[0], 900);
        }
        let mut turned = 0;
        let mut empties = 0;
        for i in 1..=30 {
            let out = uplink_rtcp(&tr, &ts, &k, REMB, i * 1_000);
            turned += out.idle.is_some() as usize;
            empties += read(&out).iter().filter(|p| **p == Pkt::Empty).count();
        }
        assert_eq!((turned, empties), want, "PL-KEY-MEDIA-RTCP-IDLE-PERIODS PL-KEY-MEDIA-RTCP-IDLE-RR-MS default 8 · 5,000 — the connection turns idle once and gets an empty RR every 5,000ms after the last block RR (sent before: {fed} — fed at 0.9s: blocks to 8s · idle at 9s · empties 13 · 18 · 23 · 28s; never fed: idle at 1s · empties 6 … 26s)");
    }
}
