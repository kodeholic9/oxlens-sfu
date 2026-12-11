// author: kodeholic (powered by Claude)
// spec: v1.12 · 정:IMPL-RTCP-TERMINATE · 연:RULE-LINK-EGRESS-REWRITE · model: claude-opus-5-5
//! 1층 동작 — 다운링크 twcc 일련번호는 서버가 찍는다: 하향 패킷을 짓는 `egress_rtp` 가 구독 전송로 계수기에서 한 칸씩 떼어 헤더 확장을 다시 짓고, 발행자 패킷의 헤더(확장 영역과 그 twcc 번호 포함)는 옮겨 싣지 않는다 — 본문만 싣는다(context 202611/20261124b 서버 규칙 갈래 · 202612/20261210c U5-24 소스 글자 대신 동작).

mod support;

use std::sync::atomic::Ordering;

use oxsig::msg::{Duplex, Kind};

use support::*;

#[test]
fn the_downlink_twcc_number_is_the_servers_own() {
    let _g = serial();
    let r = room(&tag("tws"));
    let publisher = subscriber(&tag("tws-pub"));
    let sub = subscriber(&tag("tws-sub"));
    enter(&publisher.p, &r);
    enter(&sub.p, &r);
    let (v, _) = published(&publisher.p, &r.id, Kind::Audio, Duplex::Full);
    list(&v, true);
    oxsfud::ops::media::announce_add(&v);
    let row = row_of(&sub.t, Kind::Audio, &v.track_id);
    let id = row.ext.load().twcc.expect("stand check — the row stamps transport-cc");
    row.conn.twcc_seq.store(0x1233, Ordering::Release);
    let (n1, out1) = egress_of(&row);
    let (n2, out2) = egress_of(&row);
    assert_eq!((n1, n2, row.conn.twcc_seq.load(Ordering::Acquire)), (0x1233, 0x1234, 0x1235), "S-sym-IMPL-RTCP-TERMINATE-5② each downlink packet takes the next number of the subscriber transport counter");
    assert_eq!(rtp_ext(&out1, id), Some(n1.to_be_bytes().to_vec()), "S-sym-IMPL-RTCP-TERMINATE-5② the twcc extension carries the number taken from the counter");
    assert_eq!(rtp_ext(&out2, id), Some(n2.to_be_bytes().to_vec()), "S-sym-IMPL-RTCP-TERMINATE-5② the next packet carries the next number");
    let carried: Vec<u8> = (1..15).filter(|i| rtp_ext(&out1, *i).as_deref() == Some(&PUB_TWCC.to_be_bytes()[..])).collect();
    assert!(carried.is_empty(), "S-sym-IMPL-RTCP-TERMINATE-5② the publisher's twcc number is in no downlink extension: {carried:?}");
    assert_eq!(rtp_body(&out1), PUB_PAYLOAD, "S-sym-IMPL-RTCP-TERMINATE-5② only the publisher's payload is carried — its header and extension area are not");
    assert_eq!(u32::from_be_bytes([out1[8], out1[9], out1[10], out1[11]]), row.ssrc, "stand check — the header is the row's own");
}
