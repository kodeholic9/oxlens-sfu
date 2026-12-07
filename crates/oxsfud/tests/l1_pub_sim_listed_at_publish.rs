// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-TRK-FROM-PUB · 정:IMPL-PUB-ADD · model: claude-opus-5-5
//! 1층 제어 층 — 시뮬캐스트 전이중 트랙도 발행 때 목록에 오르고 방의 다른 사람에게 구독 줄이 선다: 첫 RTP 전에 받을 곳이 있고, 첫 RTP 는 층(물리)만 붙인다(context 202612/20261207a 4번).

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use oxsfud::fwd::Rtp;
use oxsfud::link::{ExtIds, Transport};
use oxsfud::r#pub::learn;
use oxsig::msg::Kind;
use serde_json::json;

use support::*;

const MID: u8 = 9;
const RID: u8 = 10;

fn first_rtp(tr: &Arc<Transport>, ssrc: u32, mid: &str, rid: &str) -> Option<Arc<oxsfud::r#pub::PubTrack>> {
    let mut ext = vec![(MID << 4) | (mid.len() as u8 - 1)];
    ext.extend_from_slice(mid.as_bytes());
    ext.push((RID << 4) | (rid.len() as u8 - 1));
    ext.extend_from_slice(rid.as_bytes());
    while !ext.len().is_multiple_of(4) {
        ext.push(0);
    }
    let mut raw = vec![0x90, 96, 0, 1, 0, 0, 0, 0];
    raw.extend_from_slice(&ssrc.to_be_bytes());
    raw.extend_from_slice(&[0xbe, 0xde]);
    raw.extend_from_slice(&((ext.len() / 4) as u16).to_be_bytes());
    let hlen = raw.len() + ext.len();
    raw.extend_from_slice(&ext);
    raw.extend_from_slice(&[0u8; 20]);
    let rtp = Rtp { raw: &raw, pt: 96, marker: false, seq: 1, ts: 0, ssrc, hlen, ext: Some((0xbede, &raw[16..hlen])) };
    learn(tr, &rtp)
}

#[test]
fn a_simulcast_track_has_rows_waiting_before_its_first_rtp() {
    let _g = serial();
    let r = room(&tag("sla"));
    let u = subscriber(&tag("sla-u"));
    let v = subscriber(&tag("sla-v"));
    enter(&u.p, &r);
    enter(&v.p, &r);
    oxsfud::aff::set_pub_room(&u.p, Some(&r.id));
    let tr = u.p.publish.clone();
    tr.ext_ids.store(Arc::new(ExtIds { mid: MID, rid: RID, ..ExtIds::default() }));
    let body = json!({ "room_id": r.id, "join_id": format!("j-{}", r.id), "rid_extmap_id": RID, "mid_extmap_id": MID, "tracks": [{ "kind": "video", "ssrc": 0, "mid": "1", "pt": 96, "codec": "H264", "fmtp": "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f", "simulcast": true, "duplex": "full" }] });
    let res = oxsfud::ops::media::publish(&ctx_of(&u.p), &body);
    assert!(res.is_ok(), "stand check — the simulcast publish is accepted: {res:?}");
    let st = sfu().tracks.lock().ok().and_then(|g| g.values().find(|s| s.user == u.p.user && s.simulcast).cloned()).expect("stand check — the simulcast track is registered");
    assert!(st.physical().is_empty(), "stand check — no RTP yet, so no physical");
    assert!(st.listed.load(Ordering::Acquire), "S-sym-IMPL-TRK-FROM-PUB-2① a full-duplex simulcast track is listed at publish, not at its first RTP");
    assert!(holds(&v.t, &st.track_id, &r.id), "S-sym-IMPL-TRK-FROM-PUB-2② the other member already has a row for it before any RTP");
    let row = row_of(&v.t, Kind::Video, &st.track_id);
    assert!(st.rows.load().iter().any(|x| Arc::ptr_eq(x, &row)), "S-sym-IMPL-TRK-FROM-PUB-2② that row hangs on the stream, where the ingress looks for receivers");
    let t = first_rtp(&tr, 0x6c6c_0001, "1", "l").expect("S-sym-IMPL-TRK-FROM-PUB-2③ the first RTP attaches the layer");
    assert!(Arc::ptr_eq(&t.stream, &st), "S-sym-IMPL-TRK-FROM-PUB-2③ the layer hangs under the listed track");
    assert!(Arc::ptr_eq(&row_of(&v.t, Kind::Video, &st.track_id), &row), "S-sym-IMPL-TRK-FROM-PUB-2③ the first RTP only attaches the layer — the waiting row stays the same row");
    let lines = product_lines();
    let late: Vec<String> = lines.iter().filter(|l| l.text.contains("simulcast_first_rtp") || (l.file == "pub/mod.rs" && l.func == "learn" && (l.text.contains("announce") || l.text.contains("listed")))).map(at).collect();
    assert!(late.is_empty(), "S-sym-IMPL-TRK-FROM-PUB-2③ learning a layer announces nothing: {late:?}");
}
