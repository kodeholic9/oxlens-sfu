// author: kodeholic (powered by Claude)
// spec: v1.16 · 정:IMPL-FWD-AUDIO-RED · 정책:media.audio_red_bare · 연:RULE-LINK-EGRESS-REWRITE · 정:IMPL-SUB-SUBSCRIBER-TABLE · 연:PUB.type.PublishTrack · model: claude-opus-5-5
//! 1층 동작 — 음성 RED: 연결 표의 red PT(신고 · 정책 · 1pc 번호표 · 2pc 씨앗 · 첫 입장 값) · 받는 줄은 RED 그대로(블록 PT 를 그 연결 opus PT 로) · 못 받는 줄은 주 블록만 + 빠진 앞 패킷 복구 · 출처 시작 ts 앞 블록은 어느 줄로도 안 감 · 복구된 seq 의 늦은 원본은 RED 줄만 · 줄 출처 전환 바닥 · 발행 칸 대조(context 202612/20261215a).

mod support;

use std::collections::HashMap;
use std::net::UdpSocket;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use oxsfud::fwd::{DownRow, apply_row_cmd, on_rtp};
use oxsfud::link::{Role, Transport};
use oxsfud::r#pub::{PubStream, PubTrack, StreamInit};
use oxsfud::sub::{RED_PT_2PC, Table};
use oxsfud::trk::CodecId;
use oxsig::msg::{Duplex, JoinCodec, Kind, PcMode, PublishTrack};

use support::*;

const RED: u8 = 63;
const F: u8 = 0xf8;

fn red_body(blocks: &[(u16, &[u8])], primary: &[u8], pt: u8) -> Vec<u8> {
    let mut v = Vec::new();
    for (off, d) in blocks {
        v.extend_from_slice(&[0x80 | pt, (off >> 6) as u8, (((off & 0x3f) as u8) << 2) | ((d.len() >> 8) as u8 & 3), d.len() as u8]);
    }
    v.push(pt);
    for (_, d) in blocks {
        v.extend_from_slice(d);
    }
    v.extend_from_slice(primary);
    v
}

fn rtp(pt: u8, seq: u16, ts: u32, ssrc: u32, body: &[u8]) -> bytes::Bytes {
    let mut d = vec![0x80, pt];
    d.extend_from_slice(&seq.to_be_bytes());
    d.extend_from_slice(&ts.to_be_bytes());
    d.extend_from_slice(&ssrc.to_be_bytes());
    d.extend_from_slice(body);
    bytes::Bytes::from(d)
}

struct Rig {
    tr: Arc<Transport>,
    st: Arc<PubStream>,
    takes: (Arc<DownRow>, UdpSocket),
    strips: (Arc<DownRow>, UdpSocket),
}

fn row(user: &str, ssrc: u32, opus: u8, red: Option<u8>) -> (Arc<DownRow>, UdpSocket) {
    let sock = UdpSocket::bind("127.0.0.1:0").expect("bind");
    sock.set_read_timeout(Some(Duration::from_millis(300))).expect("timeout");
    let conn = Transport::new(sfu().next_id(), user, &format!("ses-{user}"), Role::Subscribe, 0, false);
    sending_to(&conn, sock.local_addr().expect("addr"));
    let row = DownRow::create(conn, "0".into(), Kind::Audio, false, ssrc, None, Arc::new(AtomicU64::new(1)));
    row.set_codecs(&[(CodecId::Opus, opus, None)]);
    row.set_red_pt(red);
    row.since.store(1, Ordering::Release);
    apply_row_cmd(&row, 1, Some(oxsfud::sim::Start::Aim));
    (Arc::new(row), sock)
}

fn rig(tag: &str) -> Rig {
    media_up();
    let room = format!("red-room-{tag}");
    let tr = Transport::new(sfu().next_id(), &format!("red-pub-{tag}"), &format!("ses-red-pub-{tag}"), Role::Publish, 0, false);
    let ssrc = 0x5100_0000 + tag.len() as u32;
    let st = PubStream::new(StreamInit {
        track_id: format!("t-red-{tag}"),
        user: format!("red-pub-{tag}"),
        session: format!("ses-red-pub-{tag}"),
        kind: Kind::Audio,
        mid: "0".into(),
        pt: 111,
        rtx_pt: None,
        red_pt: Some(RED),
        codec: Some("opus".into()),
        fmtp: None,
        source: None,
        simulcast: false,
        duplex: Duplex::Full,
        room: room.clone(),
        ssrc,
        rtx_ssrc: None,
    });
    tr.pub_room.store(Some(Arc::new(room)));
    let t = PubTrack::new(st.clone(), ssrc, None, None, &tr);
    tr.ingress.store(Arc::new(HashMap::from([(ssrc, t)])));
    let takes = row(&format!("red-sub-r-{tag}"), 0x6100_0001, 111, Some(RED));
    let strips = row(&format!("red-sub-s-{tag}"), 0x6100_0002, 109, None);
    st.rows.store(Arc::new(vec![takes.0.clone(), strips.0.clone()]));
    Rig { tr, st, takes, strips }
}

impl Rig {
    fn send(&self, pt: u8, seq: u16, ts: u32, body: &[u8]) {
        let w = media_up().workers[0].clone();
        on_rtp(&w, &self.tr, rtp(pt, seq, ts, self.st.ssrc, body), common::clock::mono_us());
    }
}

fn drain(sock: &UdpSocket) -> Vec<(u8, u16, u32, Vec<u8>)> {
    let mut rx = srtp_ctx();
    let mut out = Vec::new();
    let mut buf = [0u8; 2048];
    while let Ok(n) = sock.recv(&mut buf) {
        let plain = rx.decrypt_rtp(&buf[..n]).expect("decrypt");
        let r = oxsfud::fwd::parse_rtp(&plain).expect("rtp");
        out.push((r.pt, r.seq, r.ts, plain[r.hlen..].to_vec()));
        sock.set_read_timeout(Some(Duration::from_millis(60))).expect("timeout");
    }
    sock.set_read_timeout(Some(Duration::from_millis(300))).expect("timeout");
    out
}

fn n(name: &str) -> u64 {
    oxsfud::ops::DROP_NAMES.iter().position(|x| *x == name).map(|i| sfu().drops[i].load(Ordering::Relaxed)).unwrap_or(0)
}

#[test]
fn red_row_passes_blocks_strip_row_gets_primary_and_recovered_gap() {
    let _g = serial();
    let r = rig("pass");
    let t0 = 48_000u32;
    let p = |i: u8| vec![F, i, i, i];
    r.send(RED, 100, t0, &red_body(&[(960, &p(99))], &p(100), 111));
    r.send(RED, 101, t0 + 960, &red_body(&[(960, &p(100))], &p(101), 111));
    r.send(RED, 103, t0 + 2880, &red_body(&[(960, &p(102))], &p(103), 111));
    r.send(RED, 102, t0 + 1920, &red_body(&[(960, &p(101))], &p(102), 111));
    let a = drain(&r.takes.1);
    let b = drain(&r.strips.1);
    assert_eq!(
        a.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(),
        vec![(111, 100), (RED, 101), (RED, 103), (RED, 102)],
        "정:IMPL-FWD-AUDIO-RED the RED row: the first packet's block is before the source start (cut → primary only · opus PT) · later RED packets keep RED · the late original of a recovered seq still reaches the RED row {a:?}"
    );
    assert_eq!(a[0].3, p(100), "the cut packet carries only its primary block");
    assert_eq!(a[1].3, red_body(&[(960, &p(100))], &p(101), 111), "block PT rewritten to the connection's opus PT (111 here) · offset · length unchanged");
    assert_eq!(
        b.iter().map(|x| (x.0, x.1, x.2)).collect::<Vec<_>>(),
        vec![(109, 100, t0), (109, 101, t0 + 960), (109, 102, t0 + 1920), (109, 103, t0 + 2880)],
        "S-sym-IMPL-FWD-AUDIO-RED-2①② S-sym-IMPL-FWD-AUDIO-RED-5 정:IMPL-FWD-AUDIO-RED the strip row: primary only with its own opus PT (109) · seq 102 rebuilt from 103's block ahead of 103 · the late original 102 is not sent again {b:?}"
    );
    assert_eq!(b[2].3, p(102), "the recovered packet carries the redundant block bytes");
    assert_eq!(b[3].3, p(103), "strip row primary payload");
}

#[test]
fn red_row_with_a_different_opus_pt_rewrites_block_pt() {
    let _g = serial();
    let r = rig("pt109x");
    r.takes.0.set_codecs(&[(CodecId::Opus, 109, None)]);
    let p = |i: u8| vec![F, i];
    r.send(RED, 10, 9_600, &red_body(&[], &p(10), 111));
    r.send(RED, 11, 10_560, &red_body(&[(960, &p(10))], &p(11), 111));
    let a = drain(&r.takes.1);
    assert_eq!(a.last().map(|x| x.3.clone()), Some(red_body(&[(960, &p(10))], &p(11), 109)), "S-sym-IMPL-FWD-AUDIO-RED-4 연:RULE-LINK-EGRESS-REWRITE RED block PT = that connection's opus PT (1pc may differ per connection) {a:?}");
    assert_eq!(a.last().map(|x| x.0), Some(RED));
    drain(&r.strips.1);
}

#[test]
fn closed_gate_reanchors_start_so_blocks_of_dropped_frames_never_leak() {
    let _g = serial();
    let r = rig("gate");
    let p = |i: u8| vec![F, i, 7];
    r.send(RED, 200, 96_000, &red_body(&[], &p(0), 111));
    r.send(RED, 201, 96_960, &red_body(&[(960, &p(0))], &p(1), 111));
    let other = Arc::new("elsewhere".to_string());
    let home = r.tr.pub_room.load_full();
    r.tr.pub_room.store(Some(other));
    r.send(RED, 202, 97_920, &red_body(&[(960, &p(1))], &p(2), 111));
    r.tr.pub_room.store(home);
    r.send(RED, 203, 98_880, &red_body(&[(960, &p(2))], &p(3), 111));
    let a = drain(&r.takes.1);
    let b = drain(&r.strips.1);
    assert_eq!(a.last().map(|x| (x.0, x.3.clone())), Some((111, p(3))), "S-sym-IMPL-FWD-AUDIO-RED-1① 정:IMPL-FWD-AUDIO-RED the frame dropped while the publish room gate was closed must not ride the next packet's block {a:?}");
    assert_eq!(b.iter().map(|x| x.1).collect::<Vec<_>>(), vec![200, 201, 203], "no recovered packet for the dropped frame {b:?}");
}

#[test]
fn dtx_gap_block_is_not_rebuilt_as_the_previous_seq() {
    let _g = serial();
    let r = rig("dtx");
    let p = |i: u8| vec![F, i];
    r.send(RED, 300, 200_000, &red_body(&[], &p(0), 111));
    r.send(RED, 302, 200_000 + 20 * 960, &red_body(&[(5_000, &p(1))], &p(2), 111));
    let b = drain(&r.strips.1);
    assert_eq!(b.iter().map(|x| x.1).collect::<Vec<_>>(), vec![300, 302], "S-sym-IMPL-FWD-AUDIO-RED-2④ 정:IMPL-FWD-AUDIO-RED a block not continuous in time with the next block is not rebuilt (seq unknown) {b:?}");
    drain(&r.takes.1);
}

#[test]
fn opus_pt_packet_on_a_red_track_passes_and_invalid_red_is_counted() {
    let _g = serial();
    let r = rig("mixed");
    let p = |i: u8| vec![F, i];
    r.send(111, 400, 300_000, &p(0));
    let x0 = n("red_invalid");
    r.send(RED, 401, 300_960, &red_body(&[(960, &p(0))], &p(1), 109));
    assert_eq!(n("red_invalid"), x0 + 1, "정:RULE-OPS-DROPS red_invalid — block PT ≠ the track's pt");
    let a = drain(&r.takes.1);
    let b = drain(&r.strips.1);
    assert_eq!(a.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(), vec![(111, 400)], "an opus-PT packet of a RED track goes out as opus {a:?}");
    assert_eq!(b.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(), vec![(109, 400)]);
}

#[test]
fn row_floor_drops_blocks_before_the_end_previous_source_covers() {
    let _g = serial();
    let conn = Transport::new(sfu().next_id(), "red-floor", "ses-red-floor", Role::Subscribe, 0, false);
    let row = DownRow::create(conn, "0".into(), Kind::Audio, false, 1, None, Arc::new(AtomicU64::new(1)));
    row.set_codecs(&[(CodecId::Opus, 111, None)]);
    row.set_red_pt(Some(RED));
    let body = red_body(&[(1920, &[F, 1]), (960, &[F, 2])], &[F, 3], 111);
    let mut d = vec![0x80, RED, 0, 5, 0, 0, 0x27, 0x10, 0, 0, 0, 1];
    d.extend_from_slice(&body);
    let parsed = oxsfud::fwd::red::parse(&body, 111).expect("red");
    let st = stream("red-floor-pub", "red-floor-room", Kind::Audio);
    let ptr = Transport::new(sfu().next_id(), "red-floor-pub", "ses-red-floor-pub", Role::Publish, 0, false);
    let track = PubTrack::new(st.clone(), st.ssrc, None, None, &ptr);
    let pkt = oxsfud::fwd::Pkt { data: bytes::Bytes::from(d), hlen: 12, ts: 10_000, body: oxsfud::fwd::red::Body::Red(parsed), track: Some(track), ..publisher_rtp() };
    let mapped = oxsfud::fwd::core::Mapped { seq: 9, ts: 10_000, switched: false, pid: None, tl0: None };
    row.red_floor.store((1u64 << 32) | (10_000 - 1920 + 1), Ordering::Relaxed);
    let mut out = Vec::new();
    oxsfud::fwd::egress_rtp(&row, &pkt, &mapped, 0, &mut out);
    assert_eq!(out[1] & 0x7f, RED);
    assert_eq!(&out[out.len() - 9..], &red_body(&[(960, &[F, 2])], &[F, 3], 111)[..], "S-sym-IMPL-FWD-AUDIO-RED-7 정:IMPL-FWD-AUDIO-RED a block before the floor (the end the previous source covers) is dropped · a block at or after it stays");
    row.red_floor.store((1u64 << 32) | (10_000 - 960 + 1), Ordering::Relaxed);
    oxsfud::fwd::egress_rtp(&row, &pkt, &mapped, 0, &mut out);
    assert_eq!(out[1] & 0x7f, 111, "all blocks under the floor → primary only with opus PT");
    assert_eq!(&out[out.len() - 2..], &[F, 3]);
}

#[test]
fn row_switch_inside_the_previous_frame_drops_the_overlapping_block() {
    let _g = serial();
    let r = rig("floorgap");
    let p = |i: u8| vec![F, i, 3];
    let last_ts = 70_000u32;
    r.send(RED, 700, 900_000, &red_body(&[], &p(0), 111));
    drain(&r.takes.1);
    if let Ok(mut rw) = r.takes.0.rw.lock() {
        rw.src = Some(0xdead_beef);
        rw.last = Some(oxsfud::fwd::core::Last { seq: 40, ts: last_ts, at_ms: common::clock::steady_ms().saturating_sub(31), covers: 960 });
    }
    r.send(RED, 701, 900_960, &red_body(&[(960, &p(0))], &p(1), 111));
    let a = drain(&r.takes.1);
    assert_eq!(a.len(), 1, "{a:?}");
    let gap = a[0].2.wrapping_sub(last_ts);
    assert!((1_440..1_900).contains(&gap), "stand check — the row switched about 31 ms (≈1,500 ticks) after the previous source's last packet · its block lands {} ticks after that packet {a:?}", gap.wrapping_sub(960));
    assert_eq!(
        (a[0].0, a[0].3.clone()),
        (111, p(1)),
        "S-sym-IMPL-FWD-AUDIO-RED-7 정:IMPL-FWD-AUDIO-RED the switch packet's block lands inside the previous source's last frame (before last ts + covers) — dropped, not overlapped {a:?}"
    );
    drain(&r.strips.1);
}

#[test]
fn pt_mismatch_knows_the_red_pt() {
    use oxsfud::r#pub::pt_mismatch;
    assert!(!pt_mismatch(111, Some(RED), RED), "S-sym-IMPL-FWD-AUDIO-RED-6 a RED track's first packet on red_pt is not a mismatch");
    assert!(!pt_mismatch(111, Some(RED), 111));
    assert!(pt_mismatch(111, None, RED), "red_pt not declared → the red PT is a mismatch");
    assert!(pt_mismatch(111, Some(RED), 109), "정:IMPL-PUB-ACCEPT any other PT is surfaced");
}

#[test]
fn table_red_pt_comes_from_report_tags_and_first_join() {
    let _g = serial();
    let tr = || Transport::new(sfu().next_id(), "red-tab", "ses-red-tab", Role::Subscribe, 0, false);
    let opus = JoinCodec { kind: Kind::Audio, pt: 111, name: "opus".into(), fmtp: Some("minptime=10;useinbandfec=1".into()), rtx_pt: None };
    let red = |f: &str| JoinCodec { kind: Kind::Audio, pt: 63, name: "red".into(), fmtp: Some(f.into()), rtx_pt: None };
    let audio = |t: &Arc<Table>| t.snapshot("e").codecs.audio.clone();

    let t = Table::new(tr(), PcMode::Two, 40);
    assert!(t.mark_seeded(true).is_none());
    assert_eq!(audio(&t)[0].red_pt, Some(RED_PT_2PC), "연:SUB.type.MlineTable 2pc report + policy → red_pt seed 63");
    assert_eq!(t.mark_seeded(false).as_deref(), Some("audio_red:true>false"), "a later join's different report is ignored and reported");
    assert_eq!(audio(&t)[0].red_pt, Some(RED_PT_2PC));

    let t = Table::new(tr(), PcMode::Two, 40);
    t.mark_seeded(false);
    assert_eq!(audio(&t)[0].red_pt, None, "no report → no red_pt");

    let t = Table::new(tr(), PcMode::One, 40);
    t.seed(&[opus.clone(), red("111/111")], &[], true);
    assert_eq!(audio(&t)[0].red_pt, Some(63), "1pc report + a red tag pointing only at that opus PT → its PT");
    let t = Table::new(tr(), PcMode::One, 40);
    t.seed(&[opus.clone(), red("111/111")], &[], false);
    assert_eq!(audio(&t)[0].red_pt, None, "연:RULE-ROOM-JOIN-NUMBER-TAGS a red tag alone is not a report (old SDKs carry it)");
    let t = Table::new(tr(), PcMode::One, 40);
    t.seed(&[opus.clone(), red("111/109")], &[], true);
    assert_eq!(audio(&t)[0].red_pt, None, "a red tag not pointing only at the opus PT → no RED (no PT made up)");
    let t = Table::new(tr(), PcMode::One, 40);
    t.seed(&[opus], &[], true);
    assert_eq!(audio(&t)[0].red_pt, None, "report without a red tag → no RED");
    assert!(oxsfud::ops::red_policy(), "PL-KEY-MEDIA-AUDIO-RED① the default policy has RED on (D3)");
    let t = Table::new(tr(), PcMode::One, 40);
    t.seed(&[opus3(), red("111/111/111")], &[], true);
    assert_eq!(audio(&t)[0].red_pt, Some(63), "연:RULE-LINK-SDP-PUB-MLINE a red tag of three tokens all pointing at the opus PT is RED (libwebrtc CheckRedParameters 2..32)");
}

fn opus3() -> JoinCodec {
    JoinCodec { kind: Kind::Audio, pt: 111, name: "opus".into(), fmtp: Some("minptime=10".into()), rtx_pt: None }
}

#[test]
fn red_fmtp_tokens_follow_libwebrtc() {
    use oxsfud::sub::red_fmtp_points_at as at;
    assert!(at("111/111", 111));
    assert!(at(" 111/111/111 ", 111), "three tokens · surrounding blanks trimmed");
    assert!(at(&vec!["111"; 32].join("/"), 111), "32 tokens is the upper bound");
    assert!(!at(&vec!["111"; 33].join("/"), 111), "33 tokens → no RED");
    assert!(!at("111", 111), "one token → no RED");
    assert!(!at("111/109", 111), "a token pointing at another PT → no RED");
    assert!(!at("111//111", 111), "an empty token → no RED");
}

#[test]
fn publish_item_red_pt_shape() {
    let item = |kind: Kind, pt: u8, red: Option<u8>| PublishTrack {
        kind,
        ssrc: 5,
        mid: "0".into(),
        codec: if kind == Kind::Video { Some("VP8".into()) } else { None },
        fmtp: None,
        pt,
        rtx_pt: None,
        red_pt: red,
        rtx_ssrc: None,
        source: None,
        duplex: None,
        simulcast: None,
    };
    assert_eq!(oxsfud::trk::item_shape(&item(Kind::Audio, 111, Some(63))), None);
    assert_eq!(oxsfud::trk::item_shape(&item(Kind::Video, 96, Some(63))), Some("red_pt"), "연:PUB.type.PublishTrack red_pt on video → 1003");
    assert_eq!(oxsfud::trk::item_shape(&item(Kind::Audio, 111, Some(111))), Some("red_pt"), "red_pt = pt → 1003");
}

#[test]
fn ptt_episode_start_cuts_pre_grant_frames_on_every_row() {
    let _g = serial();
    media_up();
    let rm = room("red-ptt-room");
    let user = "red-ptt-pub";
    let tr = Transport::new(sfu().next_id(), user, "ses-red-ptt-pub", Role::Publish, 0, false);
    let ssrc = 0x5200_0001;
    let st = PubStream::new(StreamInit {
        track_id: "t-red-ptt".into(),
        user: user.into(),
        session: "ses-red-ptt-pub".into(),
        kind: Kind::Audio,
        mid: "0".into(),
        pt: 111,
        rtx_pt: None,
        red_pt: Some(RED),
        codec: Some("opus".into()),
        fmtp: None,
        source: None,
        simulcast: false,
        duplex: Duplex::Half,
        room: rm.id.clone(),
        ssrc,
        rtx_ssrc: None,
    });
    tr.pub_room.store(Some(Arc::new(rm.id.clone())));
    let t = PubTrack::new(st.clone(), ssrc, None, None, &tr);
    tr.ingress.store(Arc::new(HashMap::from([(ssrc, t)])));
    let takes = row("red-ptt-r", 0x6200_0001, 111, Some(RED));
    let strips = row("red-ptt-s", 0x6200_0002, 111, None);
    let fan = oxsfud::ops::slot_of(&rm.id, Kind::Audio).expect("stand check — the room has an audio slot");
    fan.rows.store(Arc::new(vec![takes.0.clone(), strips.0.clone()]));
    let w = media_up().workers[0].clone();
    let send = |seq: u16, ts: u32, body: Vec<u8>| on_rtp(&w, &tr, rtp(RED, seq, ts, ssrc, &body), common::clock::mono_us());
    let p = |i: u8| vec![F, i, 0x55];
    let x = 500_000u32;
    send(500, x, red_body(&[], &p(0), 111));
    fan.bind(Some(Arc::new(user.to_string())), 1);
    send(501, x + 960, red_body(&[(960, &p(0))], &p(1), 111));
    send(502, x + 1920, red_body(&[(1920, &p(0)), (960, &p(1))], &p(2), 111));
    fan.release();
    send(503, x + 2880, red_body(&[(960, &p(2))], &p(3), 111));
    fan.bind(Some(Arc::new(user.to_string())), 2);
    send(504, x + 3840, red_body(&[(960, &p(3))], &p(4), 111));
    let a = drain(&takes.1);
    let b = drain(&strips.1);
    let seen = |v: &[(u8, u16, u32, Vec<u8>)]| v.iter().flat_map(|x| x.3.windows(2).filter(|w| w[0] == F).map(|w| w[1]).collect::<Vec<_>>()).collect::<Vec<u8>>();
    assert!(!seen(&a).contains(&0) && !seen(&a).contains(&3), "S-sym-IMPL-FWD-AUDIO-RED-1② S-sym-IMPL-FWD-AUDIO-RED-3 정:IMPL-FWD-AUDIO-RED pre-grant frames (0 before the first grant · 3 between release and re-grant) never reach the RED row {a:?}");
    assert!(!seen(&b).contains(&0) && !seen(&b).contains(&3), "nor the strip row as a recovered packet {b:?}");
    assert_eq!(a.iter().map(|x| x.0).collect::<Vec<_>>(), vec![111, RED, 111], "first packet of each episode: blocks cut → opus PT · second packet keeps its in-episode block {a:?}");
    assert_eq!(a[1].3, red_body(&[(960, &p(1))], &p(2), 111), "distance-2 block (frame 0) cut · distance-1 block (frame 1) kept");
}

fn pad_rtp(seq: u16, ts: u32, ssrc: u32) -> bytes::Bytes {
    let mut pad = vec![0xa0, RED];
    pad.extend_from_slice(&seq.to_be_bytes());
    pad.extend_from_slice(&ts.to_be_bytes());
    pad.extend_from_slice(&ssrc.to_be_bytes());
    pad.extend_from_slice(&[0u8; 199]);
    pad.push(200);
    bytes::Bytes::from(pad)
}

#[test]
fn padding_only_probe_is_terminated_and_does_not_cut_the_next_block() {
    let _g = serial();
    let r = rig("padding");
    let w = media_up().workers[0].clone();
    let p = |i: u8| vec![F, i, 9];
    r.send(RED, 600, 400_000, &red_body(&[], &p(0), 111));
    let (x0, y0) = (n("red_invalid"), n("red_padding"));
    on_rtp(&w, &r.tr, pad_rtp(601, 400_000, r.st.ssrc), common::clock::mono_us());
    assert_eq!(n("red_invalid"), x0, "S-sym-IMPL-FWD-AUDIO-RED-1④ a padding-only packet (bandwidth probe) is not a broken RED packet");
    assert_eq!(n("red_padding"), y0 + 1, "정:RULE-OPS-DROPS red_padding — the probe is terminated at the server");
    r.send(RED, 602, 400_960, &red_body(&[(960, &p(0))], &p(2), 111));
    let a = drain(&r.takes.1);
    let b = drain(&r.strips.1);
    assert_eq!(a.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(), vec![(111, 600), (RED, 601)], "S-sym-IMPL-FWD-AUDIO-RED-1④ S-sym-IMPL-FWD-AUDIO-RED-12 the probe does not go down and does not re-anchor — the next packet keeps its block · its seq is folded over the probe (no hole) {a:?}");
    assert_eq!(a[1].3, red_body(&[(960, &p(0))], &p(2), 111));
    assert_eq!(b.iter().map(|x| x.1).collect::<Vec<_>>(), vec![600, 601], "{b:?}");
}

#[test]
fn recovery_label_never_collides_with_a_forwarded_packet_when_probes_interleave() {
    let _g = serial();
    let r = rig("padmix");
    let w = media_up().workers[0].clone();
    let p = |i: u8| vec![F, i, 4];
    let t = 500_000u32;
    r.send(RED, 800, t, &red_body(&[], &p(0), 111));
    on_rtp(&w, &r.tr, pad_rtp(801, t, r.st.ssrc), common::clock::mono_us());
    on_rtp(&w, &r.tr, pad_rtp(803, t + 960, r.st.ssrc), common::clock::mono_us());
    r.send(RED, 804, t + 1920, &red_body(&[(960, &p(2))], &p(4), 111));
    let b = drain(&r.strips.1);
    assert_eq!(
        b.iter().map(|x| (x.1, x.2, x.3.clone())).collect::<Vec<_>>(),
        vec![(800, t, p(0)), (801, t + 960, p(2)), (802, t + 1920, p(4))],
        "S-sym-IMPL-FWD-AUDIO-RED-2① S-sym-IMPL-FWD-AUDIO-RED-12 media 802 was lost between two probes — the probes fold out of the track (801 · 803 gone) so the lost frame is rebuilt under its own folded seq 801 and the next goes out as 802 — no hole, no probe seq as a label {b:?}"
    );
    let seqs: Vec<u16> = b.iter().map(|x| x.1).collect();
    let mut uniq = seqs.clone();
    uniq.dedup();
    assert_eq!(seqs, uniq, "S-sym-IMPL-FWD-AUDIO-RED-5 no seq goes down twice on the strip row");
    drain(&r.takes.1);
}

#[test]
fn moving_to_another_room_with_the_same_episode_number_reanchors() {
    let _g = serial();
    media_up();
    let rx = room("red-mv-x");
    let ry = room("red-mv-y");
    let user = "red-mv-pub";
    let tr = Transport::new(sfu().next_id(), user, "ses-red-mv-pub", Role::Publish, 0, false);
    let ssrc = 0x5300_0001;
    let st = PubStream::new(StreamInit {
        track_id: "t-red-mv".into(),
        user: user.into(),
        session: "ses-red-mv-pub".into(),
        kind: Kind::Audio,
        mid: "0".into(),
        pt: 111,
        rtx_pt: None,
        red_pt: Some(RED),
        codec: Some("opus".into()),
        fmtp: None,
        source: None,
        simulcast: false,
        duplex: Duplex::Half,
        room: rx.id.clone(),
        ssrc,
        rtx_ssrc: None,
    });
    tr.pub_room.store(Some(Arc::new(rx.id.clone())));
    let t = PubTrack::new(st.clone(), ssrc, None, None, &tr);
    tr.ingress.store(Arc::new(HashMap::from([(ssrc, t)])));
    let fx = oxsfud::ops::slot_of(&rx.id, Kind::Audio).expect("stand check — slot x");
    let fy = oxsfud::ops::slot_of(&ry.id, Kind::Audio).expect("stand check — slot y");
    let (xr, xs) = row("red-mv-rx", 0x6300_0001, 111, Some(RED));
    let (yr, ys) = row("red-mv-ry", 0x6300_0002, 111, Some(RED));
    fx.rows.store(Arc::new(vec![xr]));
    fy.rows.store(Arc::new(vec![yr]));
    let w = media_up().workers[0].clone();
    let send = |seq: u16, ts: u32, body: Vec<u8>| on_rtp(&w, &tr, rtp(RED, seq, ts, ssrc, &body), common::clock::mono_us());
    let p = |i: u8| vec![F, i, 0x66];
    let ex = fx.bind(Some(Arc::new(user.to_string())), 1);
    let ey = fy.bind(Some(Arc::new(user.to_string())), 1);
    assert_eq!(ex, ey, "stand check — two fresh slots give the same episode number");
    let x = 700_000u32;
    send(900, x, red_body(&[], &p(0), 111));
    send(901, x + TS_HALF, red_body(&[(960, &p(0))], &p(1), 111));
    tr.pub_room.store(Some(Arc::new(ry.id.clone())));
    send(902, x + TS_HALF + 960, red_body(&[(960, &p(1))], &p(2), 111));
    let a = drain(&ys);
    assert_eq!(a.iter().map(|y| (y.0, y.3.clone())).collect::<Vec<_>>(), vec![(111, p(2))], "S-sym-IMPL-FWD-AUDIO-RED-11 moving the publish room to another slot with the same episode number re-anchors — the frame spoken in room x never rides room y's first packet {a:?}");
    drain(&xs);
}

const TS_HALF: u32 = 1 << 15;

#[test]
fn an_all_cut_red_packet_follows_the_bare_policy() {
    use common::policy::MediaAudioredbare::{Opus, Red as Bare};
    use oxsfud::fwd::red::{sends_red, write_red};
    assert!(!sends_red(true, false, Opus), "PL-KEY-MEDIA-AUDIO-RED-BARE① opus: a RED row gets the primary block alone as opus");
    assert!(sends_red(true, false, Bare), "PL-KEY-MEDIA-AUDIO-RED-BARE② red: a RED row gets RED with no redundant block");
    assert!(!sends_red(false, false, Bare), "PL-KEY-MEDIA-AUDIO-RED-BARE② a row that cannot take RED gets opus either way");
    assert!(sends_red(true, true, Opus) && sends_red(true, true, Bare), "PL-KEY-MEDIA-AUDIO-RED-BARE③ blocks left means RED either way");
    let p = red_body(&[], &[F, 1, 2], 111);
    let mut out = Vec::new();
    write_red(&mut out, &p, std::iter::empty::<oxsfud::fwd::red::Block>(), 1, 109);
    assert_eq!(out, [109, F, 1, 2], "PL-KEY-MEDIA-AUDIO-RED-BARE② RED with no redundant block is the one-byte header and the primary block (RFC 2198 §3)");
}
