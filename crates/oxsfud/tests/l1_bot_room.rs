// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:RULE-ROOM-BOT-ROOM · 정:IMPL-ROOM-LIFE · 정:IMPL-ROOM-JOIN · model: claude-opus-5-5
//! 1층 봇 방 — ★유휴(사람이 있어도 마지막 무전 · 사람의 첫 입장 뒤 정책 `hub.room_bot_idle_ttl_secs` 가 지나면 닫는다 · 순수 함수 `idle_due`) · 사람(`participant_type` 0) 정원은 하나 · 봇은 그 수에 들지 않는다 · 입장 앞 판정과 등록 임계 구역이 같은 순수 함수 `seat` 를 부른다 · 수명은 사람 등록만 센다(봇이 남아도 사람이 나가면 빈 방 · 봇 입장은 첫 입장이 아니다) · 보통 방은 그대로다(대조).

use oxsfud::flr::core::Floor;
use oxsfud::room::{BOT_ROOM_PEOPLE, Expiry, Member, PERMANENT, Purpose, Refusal, Room, RoomInit, Seat, idle_due, seat};
use oxsig::msg::{MediaCodecs, Permission};
use std::sync::Arc;

const SWEEP: u64 = 5_000;

fn room(purpose: Purpose, unused: u32, departure: u32) -> Arc<Room> {
    Room::new(RoomInit {
        id: "bot1".into(),
        name: "bot1".into(),
        capacity: 1_000,
        unused_ttl: unused,
        departure_ttl: departure,
        idle_ttl: oxsfud::room::PERMANENT,
        media_codecs: MediaCodecs { audio: Some("opus".into()), video: Some("H264".into()) },
        epoch: "ep-1".into(),
        floor: Floor::new(10, 30),
        record: Vec::new(),
        purpose,
    })
}

fn echo() -> Purpose {
    Purpose::Bot("echo".into())
}

fn person(user: &str) -> Member {
    Member { user: user.into(), role: None, select: true, participant_type: 0, hidden: false, metadata: None, permission: Permission::ALL }
}

fn bot(user: &str) -> Member {
    Member { participant_type: 2, ..person(user) }
}

#[test]
fn a_bot_room_seats_one_person_and_any_bot() {
    let none: Vec<Member> = Vec::new();
    let one = [person("a")];
    let with_bot = [bot("b")];
    assert_eq!(seat(&echo(), 1_000, none.iter(), false, 0), Seat::Free);
    assert_eq!(seat(&echo(), 1_000, with_bot.iter(), false, 0), Seat::Free, "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-3① a bot already in does not take the person's seat");
    assert_eq!(seat(&echo(), 1_000, one.iter(), false, 0), Seat::Full { capacity: BOT_ROOM_PEOPLE, why: "bot_room_people" }, "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-3② the second person is full · details.capacity 1");
    assert_eq!(seat(&echo(), 1_000, one.iter(), false, 2), Seat::Free, "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-3③ a bot comes in after the person");
    assert_eq!(seat(&Purpose::Common, 1_000, one.iter(), false, 0), Seat::Free, "대조 — an ordinary room takes a second person");
    assert_eq!(seat(&echo(), 1, with_bot.iter(), false, 2), Seat::Full { capacity: 1, why: "capacity" }, "the room capacity still stands over everyone visible");
}

#[test]
fn the_registration_sees_the_person_seat_again() {
    let r = room(echo(), 60, 0);
    r.join(bot("bot-echo-n1-bot1"), None).expect("C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-3① the bot registers first");
    r.join(person("a"), None).expect("C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-3① the person still registers");
    assert_eq!(r.join(person("b"), None), Err(Refusal::Full { capacity: 1, why: "bot_room_people" }), "S-sym-IMPL-ROOM-JOIN-6① the second person is refused at the registration (⑥) · capacity 1");
    r.join(person("a"), None).expect("the person registered again is not a second person");
    r.join(bot("bot-other"), None).expect("S-sym-IMPL-ROOM-JOIN-6① a bot is never held by the person seat");
    assert_eq!(r.participants().iter().filter(|m| m.participant_type == 0).count(), 1, "S-sym-IMPL-ROOM-JOIN-6① people in the roster ≤ 1");
    assert_eq!(r.summary().bot.as_deref(), Some("echo"), "연:ROOM.type.RoomSummary bot");
}

#[test]
fn a_bot_left_alone_does_not_keep_the_room_after_the_person_leaves() {
    let r = room(echo(), 60, 0);
    r.join(bot("bot-echo"), None).expect("bot");
    r.join(person("a"), None).expect("person");
    r.remove("a");
    let t0 = r.created_at + 1_000;
    assert!(!r.ttl_due(t0, SWEEP), "S-sym-IMPL-ROOM-LIFE-6① the sweep that first sees no person only records it");
    assert!(r.ttl_due(t0 + SWEEP, SWEEP), "S-sym-IMPL-ROOM-LIFE-6① departure 0 — the next sweep closes the room though the bot is still registered (3004 is not asked)");
    assert!(r.closed(), "S-sym-IMPL-ROOM-LIFE-8 closed in the sweep that saw it empty — the send-out follows");
    assert_eq!(r.users(), vec!["bot-echo".to_string()], "the bot is still there to be sent out");
    let c = room(Purpose::Common, 60, 0);
    c.join(bot("bot-echo"), None).expect("bot");
    c.join(person("a"), None).expect("person");
    c.remove("a");
    assert!(!c.ttl_due(t0, SWEEP) && !c.ttl_due(t0 + SWEEP, SWEEP) && !c.ttl_due(t0 + 9 * SWEEP, SWEEP), "대조 — an ordinary room counts every registration");
}

#[test]
fn a_bot_coming_first_is_not_the_first_join() {
    let before = common::clock::steady_ms();
    let r = room(echo(), 60, 0);
    let after = common::clock::steady_ms();
    r.join(bot("bot-echo"), None).expect("bot");
    for k in 1..=11u64 {
        assert!(!r.ttl_due(before + k * SWEEP, SWEEP), "S-sym-IMPL-ROOM-LIFE-7① C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-5① a bot alone is not a first join — departure 0 does not close it at {}s", k * 5);
    }
    r.remove("bot-echo");
    r.join(bot("bot-echo"), None).expect("S-sym-IMPL-ROOM-LIFE-7③ the bot comes back");
    assert!(!r.ttl_due(before + 59_999, SWEEP), "S-sym-IMPL-ROOM-LIFE-7② unused is still measured from created_at");
    assert!(r.ttl_due(after + 60_000, SWEEP), "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-5② no person within 60s — the room closes");
}

fn idle_room(purpose: Purpose, idle: u32) -> Arc<Room> {
    Room::new(RoomInit {
        id: "idle1".into(),
        name: "idle1".into(),
        capacity: 1_000,
        unused_ttl: 60,
        departure_ttl: 0,
        idle_ttl: idle,
        media_codecs: MediaCodecs { audio: Some("opus".into()), video: Some("H264".into()) },
        epoch: "ep-1".into(),
        floor: Floor::new(10, 30),
        record: Vec::new(),
        purpose,
    })
}

#[test]
fn the_idle_judge_is_a_pure_function() {
    let t = 1_000_000u64;
    assert!(!idle_due(&echo(), 600, t, t + 599_999), "S-sym-IMPL-ROOM-LIFE-9① under 600s since the last talk the room is in use");
    assert!(idle_due(&echo(), 600, t, t + 600_000), "S-sym-IMPL-ROOM-LIFE-9① 600s since the last talk — idle");
    assert!(!idle_due(&echo(), 600, 0, t + 600_000), "no person came yet — the unused ttl decides, not idle");
    assert!(!idle_due(&echo(), PERMANENT, t, u64::MAX), "policy 0 (permanent) — never idle");
    assert!(!idle_due(&Purpose::Common, 600, t, t + 10_000_000), "대조 — an ordinary room has no idle rule");
}

#[test]
fn a_talk_keeps_the_bot_room_and_idle_closes_it_with_the_person_inside() {
    let r = idle_room(echo(), 600);
    r.join(bot("bot-echo"), None).expect("bot");
    let before = common::clock::steady_ms();
    r.join(person("a"), None).expect("person");
    let came = r.active_at.load(std::sync::atomic::Ordering::Acquire);
    assert!(came >= before, "S-sym-IMPL-ROOM-LIFE-9② the person's first arrival starts the idle clock");
    assert_eq!(r.expiry(came + 599_000, SWEEP), None, "S-sym-IMPL-ROOM-LIFE-9② no talk yet · under 600s — kept");
    r.touch(came + 500_000);
    assert_eq!(r.expiry(came + 900_000, SWEEP), None, "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-8① a talk at 500s pushes the limit — kept at 900s");
    r.remove("a");
    r.join(person("a"), None).expect("the person comes back");
    assert_eq!(r.active_at.load(std::sync::atomic::Ordering::Acquire), came + 500_000, "a rejoin is not a talk — the idle clock does not move");
    assert_eq!(r.expiry(came + 1_100_000, SWEEP), Some(Expiry::Idle), "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-8② 600s after the last talk the room closes with the person inside");
    assert!(r.closed(), "closed in that section — the send-out follows (room_closed to the person and the bot)");
    let c = idle_room(Purpose::Common, 600);
    c.join(person("a"), None).expect("person");
    assert_eq!(c.expiry(common::clock::steady_ms() + 10_000_000, SWEEP), None, "대조 — an ordinary room is never closed for idle");
}
