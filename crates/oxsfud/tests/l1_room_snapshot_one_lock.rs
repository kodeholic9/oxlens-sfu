// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-ROOM-VERSION-ISSUE · 정:IMPL-ROOM-RESYNC · 정:IMPL-SES-RESUME · 연:RULE-ROOM-VERSION-CARRIED · 연:RULE-ROOM-VERSION-CLIENT-RULES · model: claude-opus-5-5
//! 1층 방 스냅샷 — 명단 · 나 · 트랙 · `version` 은 방 임계 구역 하나에서 읽는다(`Room::view`): 두 읽기 사이에 든 입장은 스냅샷 명단에 있거나 그 `seq` 가 스냅샷 `version` 보다 크다(클라가 그 사람의 `PARTICIPANT_EVENT` 를 받아들인다) · 입장 응답 · RESUME 스냅샷 · 방 상세가 그 한 조립만 쓴다(소스 가드 — context 202612/20261201a D-C3).

mod support;

use std::sync::mpsc;
use std::time::{Duration, Instant};

use oxsfud::room::Member;
use oxsig::msg::Permission;
use support::*;

fn person(user: &str) -> Member {
    Member { user: user.into(), role: None, select: true, participant_type: 0, hidden: false, metadata: None, permission: Permission::ALL }
}

fn bot(user: &str) -> Member {
    Member { participant_type: 2, ..person(user) }
}

#[test]
fn a_join_between_the_reads_is_in_the_roster_or_above_the_version() {
    let r = room(&tag("snap1"));
    r.join(person("a"), None).expect("the person registers");
    let other = r.clone();
    let v = r
        .view(Some("a"), || {
            let (tx, rx) = mpsc::channel();
            let r3 = other.clone();
            std::thread::spawn(move || {
                let _ = r3.join(bot("bot-echo-n1-snap1"), None);
                let _ = tx.send(());
            });
            let _ = rx.recv_timeout(Duration::from_millis(300));
            Vec::new()
        })
        .expect("the room state is readable");
    let until = Instant::now() + Duration::from_secs(2);
    while !r.has("bot-echo-n1-snap1") && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(r.has("bot-echo-n1-snap1"), "stand check — the bot registered");
    let seen = v.participants.iter().any(|m| m.user_id == "bot-echo-n1-snap1");
    let bot_seq = r.version().seq;
    assert!(seen || bot_seq > v.version.seq, "S-sym-IMPL-ROOM-VERSION-ISSUE-3① a join between the snapshot reads is either in the roster or carries a seq above the snapshot version — roster {:?} · version {} · after the join {}", v.participants.iter().map(|m| m.user_id.as_str()).collect::<Vec<_>>(), v.version.seq, bot_seq);
    assert_eq!(v.version.seq, v.participants.len() as u64, "S-sym-IMPL-ROOM-VERSION-ISSUE-3① every visible join raised the seq once — the roster and the version are one state");
    assert_eq!(v.me.as_ref().map(|m| m.user_id.as_str()), Some("a"), "the me entry is read in the same section");
}

#[test]
fn join_resume_and_detail_take_the_one_assembly() {
    let lines = product_lines();
    assert!(lines.len() > 1_000, "stand check — the product sources were read ({})", lines.len());
    let split: Vec<String> = lines
        .iter()
        .filter(|l| l.file == "ops/rooms.rs" && ["join_res", "snapshot_of", "get", "resume"].contains(&l.func.as_str()))
        .filter(|l| l.text.contains("room.participants()") || l.text.contains("room.version()") || l.text.contains(".member("))
        .map(at)
        .collect();
    assert!(split.is_empty(), "S-sym-IMPL-ROOM-VERSION-ISSUE-3② the join response · RESUME snapshot · room detail read the roster · me · version through Room::view only: {split:?}");
    let through: Vec<&Src> = lines.iter().filter(|l| l.file == "ops/rooms.rs" && (l.text.contains(".view(") || l.text.contains("snapshot_of("))).collect();
    assert!(through.len() >= 3, "stand check — the three readers call the one assembly ({})", through.len());
}
