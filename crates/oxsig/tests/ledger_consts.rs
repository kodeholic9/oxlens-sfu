// author: kodeholic (powered by Claude)
// spec: v1.5 · 연:ERR.type.Failure · 연:TRN.oplist · 연:FLR.wire · 연:RULE-FLR-TIMERS · model: claude-opus-5-5
//! 1층 — wire 상수가 연동규격서 원장 행과 같다: 오류 코드 전부(번호 · 이름 · permanent · 폐기 번호) · op 전량(번호 · 이름 · 방향) — 원장은 `sync:server` 가 옮긴 `testdata/spec/protocol/out/wire.json`(원천 `protocol/out/ir.json` 의 `ws.bands` · `ws.ops`) · 발언권 메시지 번호 · 발언권 타이머 · 재전송 횟수.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use oxsig::Code;
use oxsig::code::RETIRED;
use oxsig::floor::{self, timers};
use oxsig::op::{Dir, Op};

fn spec_dir() -> PathBuf {
    if let Ok(p) = std::env::var("OXLENS_SPEC") {
        return PathBuf::from(p);
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/spec")
}

fn ledger() -> serde_json::Value {
    let dir = spec_dir();
    let copy = dir.join("protocol/out/wire.json");
    if copy.is_file() {
        return serde_json::from_str(&std::fs::read_to_string(&copy).expect("wire.json")).expect("wire.json");
    }
    let source = dir.join("protocol/out/ir.json");
    let text = std::fs::read_to_string(&source).unwrap_or_else(|e| panic!("원장 없음 {} · {}: {e} — context/spec 에서 npm run sync:server", copy.display(), source.display()));
    let ws = serde_json::from_str::<serde_json::Value>(&text).expect("ir.json")["ws"].clone();
    let err: Vec<serde_json::Value> = ws["bands"].as_array().expect("bands").iter().flat_map(|b| b["rows"].as_array().cloned().unwrap_or_default()).collect();
    serde_json::json!({ "err": err, "op": ws["ops"] })
}

fn dir_of(s: &str) -> Dir {
    match s {
        "C→S" => Dir::C2S,
        "S→C" => Dir::S2C,
        "양방향" => Dir::Both,
        other => panic!("원장 방향 {other} 을 모른다"),
    }
}

#[test]
fn error_codes_match_ledger() {
    let l = ledger();
    let rows = l["err"].as_array().expect("err");
    let live: BTreeMap<u16, (String, Option<bool>)> = rows
        .iter()
        .filter(|r| !r["retired"].as_bool().unwrap_or(false))
        .map(|r| (r["code"].as_u64().expect("code") as u16, (r["name"].as_str().expect("name").to_string(), r["permanent"].as_bool())))
        .collect();
    let ours: BTreeMap<u16, (String, Option<bool>)> = Code::ALL.iter().map(|c| (c.num(), (c.name().to_string(), c.permanent()))).collect();
    assert_eq!(ours.len(), Code::ALL.len(), "연:ERR.type.Failure — 번호 하나에 코드 하나");
    assert!(live.len() >= 50, "형상 — 원장 행을 읽었다({})", live.len());
    assert_eq!(ours, live, "연:ERR.type.Failure — oxsig 코드 표(번호 · 이름 · permanent)가 원장 행 전부와 같다 — CP-CODE-UNKNOWN-OP · CP-CODE-VERSION-MISMATCH · CP-CODE-FIELD-CONFLICT · CP-CODE-TOKEN-EXPIRED · CP-CODE-INVALID-API-KEY · CP-CODE-CLAIM-NOT-ALLOWED · CP-CODE-SESSION-REVOKED · CP-CODE-ROOM-NOT-EMPTY · CP-CODE-TRACK-NOT-FOUND · CP-CODE-TRACK-OP-UNSUPPORTED · CP-CODE-SSRC-COLLISION · CP-CODE-PRECONDITION-FAILED · CP-CODE-PEER-NOT-FOUND · CP-CODE-NOT-PUB-ROOM · CP-CODE-ROOM-FULL · CP-CODE-QUOTA-EXCEEDED · CP-CODE-LISTEN-LIMIT · CP-CODE-MID-LIMIT · CP-CODE-FLOW-TIMEOUT · CP-CODE-FLOW-OVERFLOW · CP-CODE-HEARTBEAT-TIMEOUT · CP-CODE-OVERLOADED · CP-CODE-SFU-ERROR · CP-CODE-INTERNAL-ERROR");
    let retired: BTreeSet<u16> = rows.iter().filter(|r| r["retired"].as_bool().unwrap_or(false)).map(|r| r["code"].as_u64().expect("code") as u16).collect();
    assert_eq!(RETIRED.iter().copied().collect::<BTreeSet<u16>>(), retired, "연:ERR.type.Failure — 폐기 번호가 원장의 폐기 행과 같다 — CP-CODE-2007 · CP-CODE-3003 · CP-CODE-3007");
}

#[test]
fn retired_numbers_stay_empty() {
    for n in RETIRED {
        assert!(Code::ALL.iter().all(|c| c.num() != *n), "{n} — 폐기 번호는 비워 둔다(CP-CODE-2007 · CP-CODE-3003 · CP-CODE-3007)");
    }
}

#[test]
fn retired_floor_tlv_ids_stay_empty() {
    use floor::tlv;
    let live = [tlv::PRIORITY, tlv::DURATION, tlv::CAUSE, tlv::QINFO, tlv::SPEAKER, tlv::SEQ, tlv::ACKTYPE, tlv::PREV, tlv::REASON, tlv::ROOM, tlv::SOURCES, tlv::TALK];
    assert_eq!(live.iter().collect::<BTreeSet<_>>().len(), live.len(), "연:RULE-FLR-TLV — TLV 번호 하나에 TLV 하나");
    assert_eq!(floor::RETIRED, &[7, 0x1c, 0x1e], "연:RULE-FLR-TLV — 폐기 TLV 번호(원천 tlvRules.retired)");
    for n in floor::RETIRED {
        assert!(!live.contains(n), "{n} — 폐기 TLV 번호는 비워 둔다(연:RULE-FLR-TLV)");
    }
}

#[test]
fn ops_match_ledger() {
    let l = ledger();
    let rows: BTreeMap<u16, (String, Dir)> = l["op"]
        .as_array()
        .expect("op")
        .iter()
        .map(|o| (o["code"].as_u64().expect("op code") as u16, (o["name"].as_str().expect("name").to_string(), dir_of(o["dir"].as_str().expect("dir")))))
        .collect();
    let ours: BTreeMap<u16, (String, Dir)> = Op::ALL.iter().map(|o| (o.as_u16(), (o.name().to_string(), o.dir()))).collect();
    assert!(rows.len() >= 20, "형상 — 원장 op 를 읽었다({})", rows.len());
    assert_eq!(ours, rows, "연:TRN.oplist — oxsig op 표(번호 · 이름 · 방향)가 원장 전량과 같다 — CP-OP-SUBSCRIBE-LAYER · CP-OP-TRACK-SET · CP-OP-ICE-RESTART · CP-OP-TRACK-STATE · CP-OP-PARTICIPANT-STATE");
}

#[test]
fn floor_message_and_timers_match_ledger() {
    assert_eq!(floor::QPOS_REQ, 8, "CP-MSG-FLOOR-QUEUE-POS-REQUEST");
    assert_eq!((timers::T101_MS, timers::C101), (500, 3), "CP-TIMER-T101");
    assert_eq!((timers::T100_MS, timers::C100), (500, 3), "CP-TIMER-T100");
    assert_eq!((timers::T104_MS, timers::C104), (500, 3), "CP-TIMER-T104");
    assert_eq!(timers::T132_MS, 2000, "CP-TIMER-T132");
    assert_eq!((timers::T1_MS, timers::T1MAX_MS), (4000, 6000), "CP-TIMER-T1");
    assert_eq!(timers::T2_MS, 30000, "CP-TIMER-T2");
    assert_eq!(timers::T3_MS, 3000, "CP-TIMER-T3");
    assert_eq!((timers::T7_MS, timers::C7), (1000, 10), "CP-TIMER-T7");
    assert_eq!((timers::T8_MS, timers::C8), (1000, 3), "CP-TIMER-T8");
    assert_eq!((timers::T20_MS, timers::C20), (1000, 3), "CP-TIMER-T20");
    assert_eq!((timers::T21_MS, timers::C21), (1000, 3), "CP-TIMER-T21");
    assert_eq!(timers::T9_MS, 3000, "CP-TIMER-T9");
}
