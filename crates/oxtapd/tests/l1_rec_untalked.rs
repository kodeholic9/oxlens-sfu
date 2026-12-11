// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-REC-UNIT · 정:IMPL-CHAT-TALK · model: claude-opus-5-5
//! 1층 녹음 유닛 `talk` — 발언 id 가 없는 무전 슬롯 구간(발언 정보가 빠진 구간)도 녹음한다: 닫힌 경로에 파일로 남고 알림은 없다(이을 발언 기록이 없다) · 기동 회수도 같은 꼴(남기고 알리지 않는다) — 두 길이 같다 · 발언 id 가 있는 구간은 그대로 발언마다 하나 · 알림.

use std::path::{Path, PathBuf};

use common::talk::Report;
use oxpeer::record::{Channel, Output, Pipeline, Policy, Record};
use oxtapd::consumer::{RecConsumer, TalkFiles};
use oxtapd::{Layout, RecoverCtx, Registry, RoomCtx};
use tokio::sync::mpsc;

const TALK: &str = "81330e4c0190a1b2c3d4e5f60718293a4b5c";

fn root(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("oxtapd-l1-untalked-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d).map(|it| it.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn pkt(seq: u16, ts: u32, csrc: u32, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![0x81, 0xEF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    v[2..4].copy_from_slice(&seq.to_be_bytes());
    v[4..8].copy_from_slice(&ts.to_be_bytes());
    v.extend_from_slice(&csrc.to_be_bytes());
    v.extend_from_slice(payload);
    v
}

fn record(seq: u32, t_ms: u64, channel: Channel, data: Vec<u8>) -> Record {
    Record { sequence: seq, log_time: t_ms * 1_000_000, channel, data }
}

fn stream() -> Vec<Record> {
    let tracks = serde_json::json!({ "room": "r", "tracks": [{ "track_id": "slot-a", "kind": "audio" }], "rows": { "100": { "track_id": "slot-a", "kind": "audio", "codec": "opus", "pt": 111 } } });
    let mut recs = vec![record(1, 0, Channel::Track, tracks.to_string().into_bytes())];
    let mut seq = 0u16;
    for (src, t0, who, talk) in [(7u32, 0u64, "A", Some(TALK)), (8, 3_000, "B", None)] {
        let n = recs.len() as u32 + 1;
        let mut ev = serde_json::json!({ "room": "r", "event": "taken", "user_id": who, "sources": [src], "seq": n });
        if let Some(t) = talk {
            ev["talk"] = serde_json::json!(t);
        }
        recs.push(record(n, t0, Channel::Floor, ev.to_string().into_bytes()));
        for i in 0..60u64 {
            let t = t0 + i * 20;
            let n = recs.len() as u32 + 1;
            recs.push(record(n, t, Channel::Rtp(100), pkt(seq, (t * 48) as u32, src, &[0x78, i as u8])));
            seq = seq.wrapping_add(1);
        }
    }
    recs
}

fn feed(c: &mut dyn RecConsumer, recs: &[Record], finish: bool) {
    let mut pipe = Pipeline::new(Policy::Utterance);
    let go = |c: &mut dyn RecConsumer, outs: Vec<Output>| {
        for o in outs {
            match &o {
                Output::Frame(f) => c.frame(f).expect("frame"),
                Output::Segment(s) => c.segment(s).expect("segment"),
                Output::Orphan(_) => {}
            }
        }
    };
    for r in recs {
        c.record(r).expect("record");
        go(c, pipe.push(r));
    }
    if finish {
        go(c, pipe.finish());
        c.finish("end").expect("finish");
    }
}

fn talks(rx: &mut mpsc::UnboundedReceiver<Report>) -> Vec<String> {
    let mut v = Vec::new();
    while let Ok(r) = rx.try_recv() {
        if let Report::Rec { talk_id, .. } = r {
            v.push(talk_id);
        }
    }
    v.sort();
    v
}

#[test]
fn a_slot_segment_without_a_talk_id_is_recorded_and_kept_without_a_report() {
    let l = Layout::new(root("live"), "n1");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let c = RoomCtx { room: "r".into(), run: "100".into(), layout: l.clone(), reports: tx };
    let mut t = TalkFiles::open(&c).expect("talk");
    feed(&mut t, &stream(), true);
    let closed = names(&l.closed("rec", "r"));
    assert!(closed.contains(&format!("r-{TALK}-A.ogg")), "stand check — the talk with an id is one file: {closed:?}");
    assert!(
        closed.iter().any(|n| n.ends_with("-B.ogg") && !n.contains(TALK)),
        "정:IMPL-OPS-REC-UNIT 파일 · 녹음 원칙(끊김 없음) — 발언 id 가 없는 슬롯 구간도 녹음해 닫힌 경로에 남긴다(지우지 않는다): {closed:?}"
    );
    assert_eq!(talks(&mut rx), vec![TALK.to_string()], "정:IMPL-CHAT-TALK — 알림은 발언 id 가 있는 것만(이을 발언 기록이 없다)");
    assert!(oxtapd::files::files_under(&l.run_dir("100")).is_empty(), "nothing half-written stays");
}

#[test]
fn recovery_treats_a_slot_without_a_talk_id_the_same_way() {
    let l = Layout::new(root("crash"), "n1");
    let (tx, mut live) = mpsc::unbounded_channel();
    let c = RoomCtx { room: "r".into(), run: "100".into(), layout: l.clone(), reports: tx };
    let mut t = TalkFiles::open(&c).expect("talk");
    feed(&mut t, &stream(), false);
    drop(t);
    let (tx, mut rx) = mpsc::unbounded_channel();
    Registry::defaults().recover(&RecoverCtx { layout: l.clone(), runs: vec![l.run_dir("100")], reports: tx, reason: "crash" });
    let mut got = talks(&mut live);
    got.extend(talks(&mut rx));
    let closed = names(&l.closed("rec", "r"));
    assert!(closed.iter().any(|n| n.ends_with("-B.ogg") && !n.contains(TALK)), "정:IMPL-OPS-REC-UNIT 기동 회수 — 산 길과 같이 남긴다: {closed:?}");
    assert!(!got.contains(&String::new()) && got.iter().all(|t| t == TALK), "회수도 발언 id 없는 파일은 알리지 않는다: {got:?}");
}
