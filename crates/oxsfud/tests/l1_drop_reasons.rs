// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-OPS-DROPS · 정:RULE-OPS-OBSERVE · 정:IMPL-FWD-SOURCE-SWITCH · 정:IMPL-FWD-ROOM · 정:RULE-RTCP-NACK-DOWN · 정:IMPL-RTCP-TERMINATE · 정:IMPL-AUX-DC-SEND · 정:RULE-LINK-TRANSPORT · 정:IMPL-SUB-TABLE · model: claude-opus-5-5
//! 1층 동작 — 조용한 drop 금지: 못 나간 다운링크 패킷 · 뺀 번호의 되풀이 · 발행 방 밖 트랙 · RTX 없는 줄의 NACK · 출처 없는 줄의 PLI · 못 낸 DC 통지 · 서버가 받지 않는 MBCP 종류를 사유별로 센다 · 끝난 쌍 · 사라진 트랙의 선호 · 떠난 방의 미룬 READY 는 표에 남지 않는다(context 202612/20261210c 수리 M2 — U5-15 · U1-14 · U4-13 · U3-22).

mod support;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Once};

use oxsfud::fwd::rt::{self, StartCfg};
use oxsfud::fwd::{DownRow, apply_row_cmd, pub_gate, send_down};
use oxsfud::gc::Why;
use oxsfud::link::{PathKey, Role, Transport};
use oxsig::floor as mbcp;
use oxsig::msg::{Duplex, Kind};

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

fn n(name: &str) -> u64 {
    oxsfud::ops::DROP_NAMES.iter().position(|x| *x == name).map(|i| sfu().drops[i].load(Ordering::Relaxed)).unwrap_or(0)
}

fn audio_row(user: &str, ssrc: u32) -> (Arc<Transport>, DownRow) {
    let conn = Transport::new(sfu().next_id(), user, &format!("ses-{user}"), Role::Subscribe, 0, false);
    let row = DownRow::create(conn.clone(), "0".into(), Kind::Audio, false, ssrc, None, Arc::new(AtomicU64::new(1)));
    row.since.store(1, Ordering::Release);
    apply_row_cmd(&row, 1, Some(oxsfud::sim::Start::Aim));
    (conn, row)
}

#[test]
#[should_panic(expected = "DROP_NAMES")]
fn a_drop_name_outside_the_table_does_not_pass_silently() {
    sfu();
    oxsfud::ops::drop_count("no_such_drop_name");
}

#[test]
fn a_downlink_packet_without_a_way_out_is_counted() {
    let _g = serial();
    sfu();
    let w = media().workers[0].clone();
    let (conn, row) = audio_row("drw-a", 5_151);
    let pkt = publisher_rtp();
    let u0 = n("egress_unready");
    send_down(&w, &row, &pkt);
    assert_eq!(n("egress_unready"), u0 + 1, "정:RULE-OPS-DROPS 조용한 drop 금지 — the subscriber transport is not ready yet (no DTLS keys)");
    conn.ready.store(true, Ordering::Release);
    send_down(&w, &row, &pkt);
    assert_eq!(n("egress_unready"), u0 + 2, "정:RULE-OPS-DROPS 조용한 drop 금지 — no nominated path to send on");
    live_path(&conn);
    send_down(&w, &row, &pkt);
    assert_eq!(n("egress_unready"), u0 + 3, "정:RULE-OPS-DROPS 조용한 drop 금지 — no SRTP context to seal with");
    assert_eq!(row.sent.load(Ordering::Acquire), 0, "stand check — nothing went out");
    conn.srtp_tx.lock().expect("srtp").replace(srtp());
    let mut p = pkt.clone();
    p.seq = 2;
    send_down(&w, &row, &p);
    assert_eq!((row.sent.load(Ordering::Acquire), n("egress_unready")), (1, u0 + 3), "positive control — with keys · path · context it goes out and nothing more is counted");
}

#[test]
fn a_retransmission_or_probe_without_a_way_out_is_counted() {
    let _g = serial();
    sfu();
    let m = media();
    let w = m.workers[0].clone();
    let (conn, row) = audio_row("drw-b", 5_454);
    let built = || oxsfud::rtcp::Built { pt: 97, seq: 1, ts: 0, ssrc: 5_455, csrc: None, marker: false, payload: &[1, 2, 3], padding: false, cluster: 0 };
    let (u0, g0) = (n("egress_unready"), n("transport_gone"));
    assert!(oxsfud::rtcp::send_built(&w, m, &row, built()).is_none(), "stand check — nothing goes out before DTLS keys");
    assert_eq!(n("egress_unready"), u0 + 1, "정:RULE-OPS-DROPS 조용한 drop 금지 — an RTX · probe packet on a subscriber transport that is not ready yet");
    conn.ready.store(true, Ordering::Release);
    assert!(oxsfud::rtcp::send_built(&w, m, &row, built()).is_none());
    assert_eq!(n("egress_unready"), u0 + 2, "정:RULE-OPS-DROPS 조용한 drop 금지 — an RTX · probe packet with no nominated path");
    live_path(&conn);
    assert!(oxsfud::rtcp::send_built(&w, m, &row, built()).is_none());
    assert_eq!(n("egress_unready"), u0 + 3, "정:RULE-OPS-DROPS 조용한 drop 금지 — an RTX · probe packet with no SRTP context to seal with");
    conn.srtp_tx.lock().expect("srtp").replace(srtp());
    assert!(oxsfud::rtcp::send_built(&w, m, &row, built()).is_some(), "positive control — with keys · path · context it goes out");
    assert_eq!(n("egress_unready"), u0 + 3, "positive control — nothing more is counted");
    conn.closed.store(true, Ordering::Release);
    assert!(oxsfud::rtcp::send_built(&w, m, &row, built()).is_none());
    assert_eq!(n("transport_gone"), g0 + 1, "정:RULE-OPS-DROPS 조용한 drop 금지 — an RTX · probe packet on a transport that was reclaimed");
}

#[test]
fn a_repeat_of_a_skipped_number_is_not_a_late_packet() {
    let _g = serial();
    sfu();
    let w = media().workers[0].clone();
    let (conn, row) = audio_row("drw-s", 5_252);
    conn.ready.store(true, Ordering::Release);
    live_path(&conn);
    conn.srtp_tx.lock().expect("srtp").replace(srtp());
    let mut p = publisher_rtp();
    p.seq = 10;
    send_down(&w, &row, &p);
    row.rw.lock().expect("rw").skip(p.src_key, 11, None);
    p.seq = 12;
    send_down(&w, &row, &p);
    assert_eq!(row.sent.load(Ordering::Acquire), 2, "stand check — 10 and 12 went out, 11 was taken out of the layer");
    let (s0, b0) = (n("skipped_seq"), n("pre_boundary"));
    p.seq = 11;
    send_down(&w, &row, &p);
    assert_eq!(
        (n("skipped_seq"), n("pre_boundary")),
        (s0 + 1, b0),
        "정:RULE-OPS-DROPS 정:IMPL-FWD-SOURCE-SWITCH 「뺀 번호 그 자체로 다시 온 패킷」 is its own reason — pre_boundary is the number before the switch boundary"
    );
    p.seq = 9;
    send_down(&w, &row, &p);
    assert_eq!((n("skipped_seq"), n("pre_boundary")), (s0 + 1, b0 + 1), "positive control — a number before the boundary is still pre_boundary");
}

#[test]
fn a_full_duplex_track_off_the_pub_room_is_not_counted_as_no_pub_room() {
    let _g = serial();
    let st = stream("drw-p", "drw-room", Kind::Audio);
    assert_eq!(pub_gate(&st, Some("drw-room")), None, "stand check — on the pub room it flows");
    assert_eq!(pub_gate(&st, None), Some("no_pub_room"), "정:RULE-OPS-DROPS no_pub_room — the publisher has no pub room");
    assert_eq!(pub_gate(&st, Some("drw-other")), Some("off_pub_room"), "정:RULE-OPS-DROPS 정:IMPL-FWD-ROOM — a pub room exists but the track's room is another one");
}

#[test]
fn a_nack_on_a_row_without_rtx_and_a_pli_on_a_row_without_a_source_are_counted() {
    let _g = serial();
    let w = media().workers[0].clone();
    let (_conn, row) = audio_row("drw-n", 5_353);
    let x0 = n("nack_no_rtx");
    oxsfud::rtcp::on_nack(&w, &row, &[1, 2]);
    assert_eq!(n("nack_no_rtx"), x0 + 1, "정:RULE-RTCP-NACK-DOWN 관문마다 사유별 계수 — the row did not negotiate RTX");
    let r = room(&tag("drw-pli"));
    let publisher = subscriber(&tag("drw-pli-pub"));
    let sub = subscriber(&tag("drw-pli-sub"));
    enter(&publisher.p, &r);
    enter(&sub.p, &r);
    let (v, _) = published(&publisher.p, &r.id, Kind::Video, Duplex::Full);
    list(&v, true);
    oxsfud::ops::media::announce_add(&v);
    let vrow = row_of(&sub.t, Kind::Video, &v.track_id);
    assert!(vrow.src_track.load().is_none(), "stand check — nothing went down this row yet, it carries no source");
    let s = vrow.ssrc.to_be_bytes();
    let pli = [0x81, 206, 0, 2, 0, 0, 0, 1, s[0], s[1], s[2], s[3]];
    let y0 = (n("pli_no_source"), n("rtcp_unresolved"));
    oxsfud::rtcp::on_rtcp(&w, &sub.p.subscribe, &pli);
    assert_eq!((n("pli_no_source"), n("rtcp_unresolved")), (y0.0 + 1, y0.1), "정:IMPL-RTCP-TERMINATE 정:RULE-OPS-DROPS — a PLI to a known row that carries no source is counted");
}

#[test]
fn a_dc_notice_that_cannot_go_out_and_a_floor_type_the_server_does_not_take_are_counted() {
    let _g = serial();
    let r = room(&tag("drw-dc"));
    let sub = subscriber(&tag("drw-dc-u"));
    enter(&sub.p, &r);
    let tr = sub.p.publish.clone();
    tr.dc_open.store(true, Ordering::Release);
    drop(tr.dc_rx.lock().expect("dc_rx").take());
    let f0 = n("dc_send_fail");
    oxsfud::aux::dc_send(&sub.p, vec![1, 2, 3]);
    assert_eq!(n("dc_send_fail"), f0 + 1, "정:IMPL-AUX-DC-SEND 「try_send 실패는 계수」 — the DC send channel is closed");
    let long = mbcp::Msg { msg_type: mbcp::TAKEN, ack: false, tlvs: vec![(mbcp::tlv::SPEAKER, vec![b'u'; 300])] };
    oxsfud::ops::floor::send(&sub.p.user, &long);
    assert_eq!(n("dc_send_fail"), f0 + 2, "정:RULE-OPS-OBSERVE — a floor notice that does not encode (value over 255 bytes) is counted, not silently skipped");
    let granted = mbcp::Msg { msg_type: mbcp::GRANTED, ack: false, tlvs: vec![(mbcp::tlv::ROOM, r.id.as_bytes().to_vec())] };
    let frame = oxsig::dc::encode(oxsig::dc::SVC_FLOOR, &mbcp::encode(&granted).expect("mbcp")).expect("dc");
    let (t0, b0) = (n("dc_floor_type"), n("dc_bad_frame"));
    oxsfud::ops::floor::dc_in(&tr, &frame);
    assert_eq!((n("dc_floor_type"), n("dc_bad_frame")), (t0 + 1, b0), "정:RULE-OPS-DROPS — a server-to-client type sent by a client is counted");
}

#[test]
fn expired_pairs_gone_tracks_and_left_rooms_leave_no_entries() {
    let _g = serial();
    let tr = Transport::new(sfu().next_id(), "drw-pair", "ses-drw-pair", Role::Both, 0, false);
    let a = PathKey::Udp("127.0.0.1:20001".parse().expect("addr"));
    let b = PathKey::Udp("127.0.0.1:20002".parse().expect("addr"));
    let c = PathKey::Udp("127.0.0.1:20003".parse().expect("addr"));
    tr.touch_pair(a, 1_000);
    tr.touch_pair(c, 1_000);
    tr.set_path(c);
    tr.touch_pair(b, 40_000);
    let keys: Vec<PathKey> = tr.pairs.lock().expect("pairs").iter().map(|p| p.key).collect();
    assert_eq!(keys, vec![c, b], "정:RULE-LINK-TRANSPORT — a UDP pair past its expiry leaves the list · the path pair stays");
    let r = room(&tag("drw-gone"));
    let publisher = subscriber(&tag("drw-gone-pub"));
    let sub = subscriber(&tag("drw-gone-sub"));
    enter(&publisher.p, &r);
    enter(&sub.p, &r);
    let (v, _) = published(&publisher.p, &r.id, Kind::Video, Duplex::Full);
    list(&v, true);
    oxsfud::ops::media::announce_add(&v);
    sub.t.set_pref(&v.track_id, Some(200), None);
    assert!(sub.t.st.lock().expect("st").prefs.contains_key(&v.track_id), "stand check — the preference is held while the track is there");
    sub.p.subscribe.ready_owed.lock().expect("owed").push(r.id.clone());
    oxsfud::gc::leave(&publisher.p, &r.id, Why::Leave, false);
    oxsfud::ops::media::resync_peer(&sub.p, false);
    assert!(!sub.t.st.lock().expect("st").prefs.contains_key(&v.track_id), "정:IMPL-SUB-TABLE — the preference of a track that is gone leaves the table");
    oxsfud::gc::leave(&sub.p, &r.id, Why::Leave, false);
    assert!(sub.p.subscribe.ready_owed.lock().expect("owed").is_empty(), "정:IMPL-SUB-TABLE — a READY owed to a room that was left leaves the list");
}
