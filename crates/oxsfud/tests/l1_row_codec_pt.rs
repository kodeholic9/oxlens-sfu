// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-FWD-SOURCE-SWITCH · 연:RULE-LINK-EGRESS-REWRITE · 정:RULE-RTCP-NACK-DOWN · 연:SUB.type.MlineTable · model: claude-opus-5-5
//! 1층 동작 — 한 줄이 연결의 영상 코덱을 모두 들고 나가는 PT 는 패킷마다 출처 트랙의 코덱으로 고른다: VP8 출처 → 그 연결의 VP8 PT · H264 출처 → H264 PT(같은 줄 · 같은 다운링크 SSRC) · RTX PT 도 코덱마다이고 없는 코덱은 0 · 패딩은 RTX PT 가 있는 첫 코덱의 것(context 202612/20261214b 안 B).

mod support;

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use oxsfud::fwd::DownRow;
use oxsfud::link::{Role, Transport};
use oxsfud::r#pub::{PubStream, PubTrack, StreamInit};
use oxsfud::trk::CodecId;
use oxsig::msg::{Duplex, Kind};

use support::*;

fn video(user: &str, codec: &str, pt: u8, ssrc: u32) -> (Arc<PubStream>, Arc<PubTrack>) {
    let st = PubStream::new(StreamInit {
        track_id: format!("t-{user}-{codec}"),
        user: user.into(),
        session: format!("ses-{user}"),
        kind: Kind::Video,
        mid: "1".into(),
        pt,
        rtx_pt: None,
        red_pt: None,
        codec: Some(codec.into()),
        fmtp: None,
        source: None,
        simulcast: false,
        duplex: Duplex::Full,
        room: "r".into(),
        ssrc,
        rtx_ssrc: None,
    });
    let tr = Transport::new(sfu().next_id(), user, &format!("ses-{user}"), Role::Publish, 0, false);
    let t = PubTrack::new(st.clone(), ssrc, None, None, &tr);
    (st, t)
}

#[test]
fn one_row_writes_each_source_codecs_own_pt() {
    let _g = serial();
    let conn = Transport::new(sfu().next_id(), "row-pt-sub", "ses-row-pt-sub", Role::Subscribe, 0, false);
    let row = DownRow::create(conn, "34".into(), Kind::Video, false, 7_777, Some(7_778), Arc::new(AtomicU64::new(1)));
    row.set_codecs(&[(CodecId::Vp8, 96, Some(97)), (CodecId::H264, 102, None)]);
    let (vp8, vp8_t) = video("row-pt-a", "VP8", 120, 9_001);
    let (h264, h264_t) = video("row-pt-b", "H264", 121, 9_003);
    let (_, a) = egress_from(&row, Some(vp8_t));
    let (_, b) = egress_from(&row, Some(h264_t));
    assert_eq!(a[1] & 0x7f, 96, "연:RULE-LINK-EGRESS-REWRITE a VP8 source on the row goes out with the connection's VP8 PT (not the publisher's 120)");
    assert_eq!(b[1] & 0x7f, 102, "연:RULE-LINK-EGRESS-REWRITE an H264 source on the same row goes out with the connection's H264 PT");
    assert_eq!(a[8..12], b[8..12], "stand check — the same downlink SSRC carries both");
    assert_eq!(row.rtx_pt_of(vp8.codec_id), 97, "정:RULE-RTCP-NACK-DOWN the VP8 source's retransmission uses VP8's RTX PT");
    assert_eq!(row.rtx_pt_of(h264.codec_id), 0, "정:RULE-RTCP-NACK-DOWN a codec without an RTX PT has none — no retransmission");
    assert_eq!(row.pad_rtx_pt(), 97, "정:sim padding uses the first codec with an RTX PT");
}
