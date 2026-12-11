// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:RULE-PUB-RID-TO-SPATIAL · 정:IMPL-PUB-ACCEPT · model: claude-opus-5-5
//! 1층 제어 층 — 연결이 rid 로 배운 SSRC 묶음(mid · 층 · 원본/repair)은 발행을 지워도 남는다: 쉬는 트랜시버를 되쓴 시뮬캐스트 새 발행은 같은 SSRC 로 rid · mid 없이 와도 같은 mid 의 새 트랙에 붙고(브라우저는 RTCP 수신 보고 뒤 두 확장을 싣지 않는다), 묶인 적 없는 SSRC 는 여전히 버린다.

mod support;

use std::sync::Arc;

use oxsfud::fwd::Rtp;
use oxsfud::link::{ExtIds, Transport};
use oxsfud::r#pub::{PubStream, PubTrack, learn};
use serde_json::json;

use support::*;

const MID: u8 = 9;
const RID: u8 = 10;
const RRID: u8 = 11;

fn rtp(tr: &Arc<Transport>, ssrc: u32, exts: &[(u8, &str)]) -> Option<Arc<PubTrack>> {
    let mut ext = Vec::new();
    for (id, v) in exts {
        ext.push((id << 4) | (v.len() as u8 - 1));
        ext.extend_from_slice(v.as_bytes());
    }
    while !ext.len().is_multiple_of(4) {
        ext.push(0);
    }
    let mut raw = vec![if ext.is_empty() { 0x80 } else { 0x90 }, 96, 0, 1, 0, 0, 0, 0];
    raw.extend_from_slice(&ssrc.to_be_bytes());
    let hlen = if ext.is_empty() {
        raw.len()
    } else {
        raw.extend_from_slice(&[0xbe, 0xde]);
        raw.extend_from_slice(&((ext.len() / 4) as u16).to_be_bytes());
        raw.len() + ext.len()
    };
    raw.extend_from_slice(&ext);
    raw.extend_from_slice(&[0u8; 20]);
    let ext_view = if ext.is_empty() { None } else { Some((0xbede, &raw[16..hlen])) };
    let rtp = Rtp { raw: &raw, pt: 96, marker: false, seq: 1, ts: 0, ssrc, hlen, ext: ext_view };
    learn(tr, &rtp)
}

fn publish_sim(u: &Sub, room: &str) -> Arc<PubStream> {
    let body = json!({ "room_id": room, "join_id": format!("j-{room}"), "rid_extmap_id": RID, "mid_extmap_id": MID, "repair_rid_extmap_id": RRID, "tracks": [{ "kind": "video", "ssrc": 0, "mid": "1", "pt": 96, "rtx_pt": 97, "codec": "H264", "fmtp": "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f", "simulcast": true, "duplex": "full" }] });
    let res = oxsfud::ops::media::publish(&ctx_of(&u.p), &body);
    assert!(res.is_ok(), "stand check — the simulcast publish is accepted: {res:?}");
    sfu().tracks.lock().ok().and_then(|g| g.values().find(|s| s.user == u.p.user && s.simulcast).cloned()).expect("stand check — the simulcast track is registered")
}

fn unpublish(u: &Sub, room: &str, st: &PubStream) {
    let body = json!({ "action": "remove", "room_id": room, "join_id": format!("j-{room}"), "track_ids": [st.track_id] });
    let res = oxsfud::ops::media::publish(&ctx_of(&u.p), &body);
    assert!(res.is_ok(), "stand check — the remove is accepted: {res:?}");
}

#[test]
fn a_reused_simulcast_sender_binds_without_rid_to_the_new_publish_on_the_same_mid() {
    let _g = serial();
    let r = room(&tag("prr"));
    let u = subscriber(&tag("prr-u"));
    enter(&u.p, &r);
    oxsfud::aff::set_pub_room(&u.p, Some(&r.id));
    let tr = u.p.publish.clone();
    tr.ext_ids.store(Arc::new(ExtIds { mid: MID, rid: RID, repair_rid: RRID, ..ExtIds::default() }));
    let (h, l, h_rtx, stranger) = (0x7a7a_0003u32, 0x7a7a_0001u32, 0x7a7a_0103u32, 0x7a7a_0999u32);

    let first = publish_sim(&u, &r.id);
    let th = rtp(&tr, h, &[(MID, "1"), (RID, "h")]).expect("stand check — the first publish learns h from mid + rid");
    let tl = rtp(&tr, l, &[(MID, "1"), (RID, "l")]).expect("stand check — the first publish learns l from mid + rid");
    assert!(rtp(&tr, h_rtx, &[(MID, "1"), (RRID, "h")]).is_some(), "stand check — the first publish learns the h repair SSRC from repaired-rid");
    assert!(Arc::ptr_eq(&th.stream, &first) && Arc::ptr_eq(&tl.stream, &first), "stand check — both layers hang under the first track");

    unpublish(&u, &r.id, &first);
    assert!(!tr.ingress.load().contains_key(&h), "stand check — removing the publish drops its SSRCs from the ingress index");
    assert!(rtp(&tr, h, &[]).is_none(), "C-sym-RULE-PUB-RID-TO-SPATIAL-1① with no publish on that mid, a bound SSRC without rid attaches to nothing");

    let second = publish_sim(&u, &r.id);
    assert!(!Arc::ptr_eq(&first, &second) && second.mid == first.mid, "stand check — the same mid again is a new track");
    assert!(rtp(&tr, stranger, &[]).is_none(), "C-sym-RULE-PUB-RID-TO-SPATIAL-1② an SSRC never bound on this connection still needs rid — it attaches to nothing");
    let nh = rtp(&tr, h, &[]).expect("C-sym-RULE-PUB-RID-TO-SPATIAL-1③ the reused sender's h SSRC arrives with neither rid nor mid and binds to the new publish");
    let nl = rtp(&tr, l, &[]).expect("C-sym-RULE-PUB-RID-TO-SPATIAL-1③ the reused sender's l SSRC binds the same way");
    assert!(Arc::ptr_eq(&nh.stream, &second) && Arc::ptr_eq(&nl.stream, &second), "C-sym-RULE-PUB-RID-TO-SPATIAL-1③ both layers hang under the new track, not the removed one");
    assert_eq!((nh.rid, nl.rid), (Some(oxsfud::fwd::LAYER_TOP), Some(0)), "C-sym-RULE-PUB-RID-TO-SPATIAL-1③ each SSRC keeps the layer it was bound to");
    assert!(tr.ingress.load().contains_key(&h) && tr.ingress.load().contains_key(&l), "C-sym-RULE-PUB-RID-TO-SPATIAL-1③ the rebound SSRCs are indexed — later packets take the fast path");
    let rx = rtp(&tr, h_rtx, &[]).expect("C-sym-RULE-PUB-RID-TO-SPATIAL-1③ the repair SSRC without repaired-rid binds to the new h");
    assert!(Arc::ptr_eq(&rx, &nh) && nh.is_rtx(h_rtx), "C-sym-RULE-PUB-RID-TO-SPATIAL-1③ the repair SSRC is the new h's RTX");
    assert_eq!(second.physical().len(), 2, "S-sym-IMPL-PUB-ADD-2 the rebind makes one physical per layer — no orphan, no duplicate");
}

#[test]
fn a_new_ssrc_on_a_learned_layer_rebinds_that_layer() {
    let _g = serial();
    let r = room(&tag("prn"));
    let u = subscriber(&tag("prn-u"));
    enter(&u.p, &r);
    oxsfud::aff::set_pub_room(&u.p, Some(&r.id));
    let tr = u.p.publish.clone();
    tr.ext_ids.store(Arc::new(ExtIds { mid: MID, rid: RID, repair_rid: RRID, ..ExtIds::default() }));
    let (old, new, low) = (0x7a7a_0001u32, 0x7a7a_0002u32, 0x7a7a_0005u32);
    let st = publish_sim(&u, &r.id);
    let t1 = rtp(&tr, old, &[(MID, "1"), (RID, "h")]).expect("stand check — the first ssrc learns layer h");
    let tl = rtp(&tr, low, &[(MID, "1"), (RID, "l")]).expect("stand check — layer l");
    let t2 = rtp(&tr, new, &[(MID, "1"), (RID, "h")]).expect("정:IMPL-PUB-ACCEPT a new ssrc on layer h is accepted");
    assert!(!Arc::ptr_eq(&t1, &t2) && t2.ssrc == new && t2.rid == t1.rid && Arc::ptr_eq(&t2.stream, &st), "정:IMPL-PUB-ACCEPT 「새 SSRC 가 같은 칸을 배우면 바꾼다」 — layer h is rebound to the new ssrc");
    assert!(!t2.is_rtx(new), "정:IMPL-PUB-ACCEPT the new ssrc is the layer's original — not read as RTX (its first two payload bytes would be stripped)");
    let ing = tr.ingress.load();
    assert!(ing.get(&new).is_some_and(|t| Arc::ptr_eq(t, &t2)) && !ing.contains_key(&old), "정:IMPL-PUB-ACCEPT the ingress index moves to the new ssrc");
    let layers: Vec<(u32, Option<u8>)> = st.physical().iter().map(|t| (t.ssrc, t.rid)).collect();
    assert!(layers.len() == 2 && layers.contains(&(new, t1.rid)) && layers.contains(&(low, tl.rid)), "정:IMPL-PUB-ACCEPT one physical per layer — the other layer is untouched: {layers:x?}");
    let bound: Vec<u32> = tr.bound.lock().expect("bound").iter().filter(|b| b.mid == "1" && !b.repair).map(|b| b.ssrc).collect();
    assert!(bound.contains(&new) && !bound.contains(&old), "연:RULE-PUB-RID-TO-SPATIAL the binding (mid · layer · original) holds one ssrc: {bound:x?}");
    assert!(rtp(&tr, new, &[]).is_some_and(|t| Arc::ptr_eq(&t, &t2)), "stand check — later packets of the new ssrc land on the rebound layer");
}
