// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-FWD-MEDIA-WORKERS · 정:RULE-CONC-PERF-AXES · model: claude-opus-5-5
//! 1층 할당 — 같은 워커의 줄 k 개로 보내는 패킷은 데워진 뒤 할당 0 · 쥔 DD 구조로 읽는 프레임은 할당 0(맹검 U5-13 · 7회차 A-4 되풀이 — 수리 M8 의 게이트 밖 측정을 게이트 안으로 · context 202612/20261210c E8).

#[path = "../../oxsfud/tests/support/mod.rs"]
mod support;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Once};

use allocgate::{Counting, measure};
use bytes::Bytes;
use oxsfud::fwd::rt::{self, StartCfg};
use oxsfud::fwd::{DownRow, apply_row_cmd, on_rtp};
use oxsfud::link::{PathKey, Role, Transport};
use oxsfud::r#pub::PubTrack;
use oxsig::msg::{Duplex, Kind};

use support::*;

#[global_allocator]
static A: Counting = Counting;

static MEDIA: Once = Once::new();

fn media() -> &'static Arc<rt::Media> {
    MEDIA.call_once(|| {
        let at = "127.0.0.1:0".parse().expect("addr");
        rt::start(StartCfg { bind: at, advertised: at, tcp_port: None, workers: 1, queue_limit: rt::DEFAULT_QUEUE_PACKETS }).expect("media");
    });
    rt::media().expect("media")
}

fn fanout_allocs(k: usize) -> Vec<u64> {
    let m = media();
    let w = m.workers[0].clone();
    let room = tag("fa-room");
    let user = tag("fa-pub");
    let pub_tr = Transport::new(sfu().next_id(), &user, "ses-fa", Role::Publish, 0, false);
    pub_tr.ready.store(true, Ordering::Release);
    pub_tr.pub_room.store(Some(Arc::new(room.clone())));
    let st = stream_as(&user, &room, Kind::Audio, Duplex::Full);
    let t = PubTrack::new(st.clone(), st.ssrc, None, None, &pub_tr);
    pub_tr.ingress.store(Arc::new(HashMap::from([(t.ssrc, t.clone())])));
    let rows: Vec<Arc<DownRow>> = (0..k)
        .map(|i| {
            let conn = Transport::new(sfu().next_id(), &format!("fa-sub-{i}"), "ses-fa-sub", Role::Subscribe, 0, false);
            conn.ready.store(true, Ordering::Release);
            let key = PathKey::Udp("127.0.0.1:9".parse().expect("addr"));
            conn.touch_pair(key, common::clock::steady_ms());
            conn.set_path(key);
            let row = Arc::new(DownRow::create(conn, "0".into(), Kind::Audio, false, 5_000 + i as u32, None, Arc::new(AtomicU64::new(1))));
            row.since.store(1, Ordering::Release);
            apply_row_cmd(&row, 1, true);
            row
        })
        .collect();
    st.rows.store(Arc::new(rows.clone()));
    let mut out = Vec::new();
    for n in 0..8u16 {
        let mut d = vec![0x80, 111];
        d.extend_from_slice(&(100 + n).to_be_bytes());
        d.extend_from_slice(&(960 * n as u32).to_be_bytes());
        d.extend_from_slice(&st.ssrc.to_be_bytes());
        d.extend_from_slice(&[0x78, 1, 2, 3, 4, 5, 6, 7]);
        let plain = Bytes::from(d);
        let shared = plain.clone();
        drop(plain);
        let (_, count, _) = measure(|| on_rtp(&w, &pub_tr, shared.clone(), common::clock::mono_us()));
        out.push(count);
    }
    let built: u64 = rows.iter().map(|r| r.conn.twcc_seq.load(Ordering::Acquire) as u64).sum();
    assert_eq!(built, 8 * k as u64, "stand check — every packet was built for every row (twcc numbers taken)");
    out
}

#[test]
fn fanout_to_rows_on_the_same_worker_allocates_nothing_after_warmup() {
    let _g = serial();
    sfu();
    let one = fanout_allocs(1);
    let eight = fanout_allocs(8);
    assert_eq!(&one[3..], &[0, 0, 0, 0, 0], "정:RULE-FWD-MEDIA-WORKERS k=1 steady packets allocate nothing: {one:?}");
    assert_eq!(&eight[3..], &[0, 0, 0, 0, 0], "정:RULE-FWD-MEDIA-WORKERS k=8 steady packets allocate nothing: {eight:?}");
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0)).collect()
}

#[test]
fn a_dd_frame_on_a_held_structure_allocates_nothing() {
    let (_, held) = oxsfud::sim::dd::dd_read(&hex("c5fffa80a214eaa860414d1410208426"), None);
    let held = held.expect("structure");
    let frame_raw = hex("c8fffb");
    let ((frame, _), count, _) = measure(|| oxsfud::sim::dd::dd_read(&frame_raw, Some(&held)));
    assert!(frame.is_some(), "stand check — the frame reads against the held structure");
    assert_eq!(count, 0, "정:RULE-CONC-PERF-AXES a DD frame read against the held structure allocates nothing");
}
