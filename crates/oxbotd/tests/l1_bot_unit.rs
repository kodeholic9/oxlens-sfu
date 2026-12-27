// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-BOT-UNIT · 연:RULE-ROOM-BOT-COMMAND · 연:RULE-ROOM-BOT-METHODS · 연:RULE-ROOM-BOT-ROOM · model: claude-opus-5-5
//! 1층 봇 유닛 — 등록부(기본 `echo` · 바꾸기 · 더하기) · 신원 · 운영 표면(`GET /unit/bot_kinds` · `POST /unit/command`) · 명령 가르기(방 작업 없음 3020 · 메서드 표 밖 1009 · params 꼴 1002 · 방 작업이 상태의 주인으로 답한다 · 방 작업이 끝나면 3020) · 방 작업 끝 가르기(`room_closed`) · 에코의 순수 판단(간격 · 받아 두기 상한 · 받을 패킷 · 되돌릴 카메라 · 층 상한).

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use common::envelope::{CallKind, Envelope, Reply, UnitCommand};
use oxbotd::echo::{self, Heard, Take};
use oxbotd::job::{Leave, on_event};
use oxbotd::{BotKind, Command, Method, Params, Registry, RoomRun, RoomSession, Rooms};
use tokio::sync::mpsc;

struct Probe;

impl BotKind for Probe {
    fn run(&self, _s: RoomSession) -> RoomRun {
        Box::pin(async { Ok(()) })
    }

    fn methods(&self) -> &'static [Method] {
        &PROBE
    }
}

static PROBE: [Method; 1] = [Method { name: "ping", check: |_| Ok(()) }];

fn params(v: serde_json::Value) -> Params {
    v.as_object().cloned().unwrap_or_default()
}

fn cmd(room: &str, method: &str, p: serde_json::Value) -> UnitCommand {
    UnitCommand { room_id: room.into(), caller: "u".into(), method: method.into(), params: params(p) }
}

#[test]
fn the_registry_starts_with_echo_and_only_replaces_or_adds() {
    let mut r = Registry::defaults();
    assert_eq!(r.names(), vec!["echo".to_string()], "정:IMPL-OPS-BOT-UNIT 종류 등록 — 기본 하나 echo");
    r.register("probe", Arc::new(Probe));
    r.register("echo", Arc::new(Probe));
    assert_eq!(r.names(), vec!["echo".to_string(), "probe".to_string()], "같은 이름은 바꾸고 새 이름은 더할 뿐 빼지 못한다");
    assert_eq!(r.get("probe").map(|k| k.methods().iter().map(|m| m.name).collect::<Vec<_>>()), Some(vec!["ping"]), "C-sym-R-ROOM-BOT-COMMAND-SYMPTOMS-1 a new kind with a new method is the kind code and its method table only — no gateway · media server · wire change");
    assert_eq!(r.get("echo").map(|k| k.methods()[0].name), Some("ping"), "the later registration replaces");
    assert_eq!(oxbotd::bot_room_user("echo", "node-a", "r1"), "bot-echo-node-a-r1", "S-sym-IMPL-OPS-BOT-UNIT-3① 신원 bot-{{종류}}-{{node}}-{{room}}");
    let t = oxbotd::token_request(&oxtapd::Account { key: "k".into(), secret: "s".into() }, "bot-echo-node-a-r1");
    assert_eq!((t.participant_type, t.hidden), (Some(2), None), "봇 참가자 · 명단에 보인다");
}

#[test]
fn the_operation_surface_answers_bot_kinds_and_knows_a_command() {
    let mut e = Envelope::new(CallKind::Admin);
    e.method = Some("GET".into());
    e.path = Some("/unit/bot_kinds".into());
    match oxbotd::admin_answer(&e, None, &["echo".to_string()]) {
        Reply::Ok { body } => assert_eq!(body.get("kinds"), Some(&serde_json::json!(["echo"])), "S-sym-IMPL-OPS-BOT-UNIT-5② GET /unit/bot_kinds"),
        other => panic!("{other:?}"),
    }
    e.method = Some("POST".into());
    e.path = Some("/unit/command".into());
    assert!(oxbotd::is_command(&e), "정:IMPL-OPS-BOT-UNIT 명령 — POST /unit/command");
    e.path = Some("/unit/other".into());
    assert!(matches!(oxbotd::admin_answer(&e, None, &[]), Reply::Fail { .. }), "Call 의 다른 경로는 실패");
}

#[tokio::test]
async fn a_command_goes_to_the_room_job_that_owns_the_room_state() {
    let rooms = Rooms::default();
    let f = oxbotd::command(&rooms, cmd("r1", "ping", serde_json::json!({}))).await.expect_err("no job");
    assert_eq!(f.code, 3020, "CP-CODE-BOT-NOT-JOINED① SV-CODE-3020 no room job in that room");
    let (tx, mut rx) = mpsc::unbounded_channel::<Command>();
    rooms.open("r1", Arc::new(Probe), tx.clone());
    let f = oxbotd::command(&rooms, cmd("r1", "nope", serde_json::json!({}))).await.expect_err("unknown");
    assert_eq!(f.code, 1009, "CP-CODE-UNKNOWN-METHOD① C-sym-R-ROOM-BOT-COMMAND-SYMPTOMS-2 not in the kind's method table");
    assert!(rx.try_recv().is_err(), "CP-CODE-UNKNOWN-METHOD② the room job never sees it — its state (the layer cap) is untouched");
    let job = tokio::spawn(async move {
        let c = rx.recv().await.expect("the room job receives the command");
        assert_eq!((c.method.as_str(), c.caller.as_str()), ("ping", "u"));
        let _ = c.reply.send(Ok(Some(params(serde_json::json!({"pong": true})))));
        rx
    });
    let r = oxbotd::command(&rooms, cmd("r1", "ping", serde_json::json!({}))).await.expect("answered");
    assert_eq!(r.and_then(|m| m.get("pong").cloned()), Some(serde_json::json!(true)), "정:IMPL-OPS-BOT-UNIT 명령 ④ the room job answers");
    let rx = job.await.expect("job");
    drop(rx);
    let f = oxbotd::command(&rooms, cmd("r1", "ping", serde_json::json!({}))).await.expect_err("job gone");
    assert_eq!(f.code, 3020, "정:IMPL-OPS-BOT-UNIT 명령 ⑤ the room job ended meanwhile");
    rooms.close("r1", &tx);
    assert!(rooms.find("r1").is_none(), "S-sym-IMPL-OPS-BOT-UNIT-12① the closed job leaves nothing shared behind");
}

#[tokio::test]
async fn set_layer_params_are_checked_before_the_room_job() {
    let rooms = Rooms::default();
    let (tx, _rx) = mpsc::unbounded_channel::<Command>();
    rooms.open("r1", Arc::new(echo::Echo), tx);
    for bad in [serde_json::json!({}), serde_json::json!({"spatial": 3}), serde_json::json!({"spatial": "h"}), serde_json::json!({"spatial": -1})] {
        let f = oxbotd::command(&rooms, cmd("r1", "set_layer", bad.clone())).await.expect_err("bad params");
        assert_eq!(f.code, 1002, "연:RULE-ROOM-BOT-METHODS set_layer — spatial 0~2 밖 · 없음 = 1002: {bad}");
    }
    assert_eq!(echo::spatial_of(&params(serde_json::json!({"spatial": 2}))), Ok(2));
}

#[test]
fn a_room_closed_ends_the_job_and_a_kick_rejoins() {
    let closed = oxpeer::Event::Forced { room: "r1".into(), cause: "room_closed".into() };
    let kicked = oxpeer::Event::Forced { room: "r1".into(), cause: "kick".into() };
    let other = oxpeer::Event::Forced { room: "r2".into(), cause: "room_closed".into() };
    assert_eq!(on_event("r1", &closed), Leave::Closed, "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-6② room_closed ends the bot room job");
    assert_eq!(on_event("r1", &kicked), Leave::Rejoin);
    assert_eq!(on_event("r1", &other), Leave::Stay, "another room's closing is not this job's");
    let link = |state| oxpeer::Event::Link(oxpeer::LinkInfo { server: "sfu-1".into(), state, rung: 0, attempt: 0, cause: None });
    let done = oxpeer::Event::Closed { code: 0, name: "TRANSPORT".into(), retryable: true };
    assert_eq!(on_event("r1", &done), Leave::Reattach, "연:DEV-SES-GIVE-UP-CLOSES 세션이 닫혔으면 접속부터 다시 한다");
    assert_eq!(on_event("r1", &link(oxpeer::LinkState::Lost)), Leave::Reenter, "연:DEV-LINK-GIVE-UP 미디어만 포기했으면 세션은 둔 채 방을 나갔다 다시 든다");
    assert_eq!(on_event("r1", &link(oxpeer::LinkState::Rebuilding)), Leave::Stay, "다시 세우는 중은 SDK 의 몫이다");
}

#[test]
fn the_echo_gaps_follow_rtp_time_between_one_frame_and_one_second() {
    let h = |ts: u32| Heard { ts, payload: Bytes::from_static(b"x") };
    let g = echo::gaps(&[h(0), h(960), h(960 + 19_200), h(960 + 19_200), h(100), h(100 + 240_000), h(100 + 240_000 + 960)]);
    let ms: Vec<u128> = g.iter().map(Duration::as_millis).collect();
    assert_eq!(ms, vec![20, 400, 20, 20, 1_000, 20, 20], "S-sym-IMPL-OPS-BOT-UNIT-7 DTX 침묵은 RTP 시각 차 그대로 · 20ms ~ 1s");
    assert_eq!(echo::SILENT_LEVEL, 127);
    let tail: Vec<&[u8]> = echo::TAIL.to_vec();
    assert_eq!(tail, vec![&[0xF8, 0xFF, 0xFE][..], &[0xF8, 0xFF, 0xFE], &[0xF8, 0xFF, 0xFE], &[0xF8, 0xFF, 0xFE], &[0xF8, 0xFF, 0xFE], &[0xF8]], "S-sym-IMPL-OPS-BOT-UNIT-8② · S-sym-IMPL-OPS-BOT-UNIT-15 Opus 무음 다섯 뒤 DTX 표지(TOC 한 바이트 · 프레임 길이 0) 하나로 끝맺는다");
}

#[test]
fn a_take_holds_at_most_thirty_five_seconds() {
    let mut t = Take::default();
    let mut ts = 0u32;
    let mut kept = 0;
    for _ in 0..2_000 {
        if t.push(Heard { ts, payload: Bytes::from_static(b"x") }) {
            kept += 1;
        }
        ts = ts.wrapping_add(960);
    }
    assert!(t.held >= echo::MAX_HOLD && kept == 1_751, "정:IMPL-OPS-BOT-UNIT 에코 음성 ① 35s 까지 — kept {kept} held {:?}", t.held);
}

#[test]
fn only_the_cameras_of_others_are_echoed_and_the_layer_cap_fits_the_track() {
    let entry = |user: &str, kind: oxpeer::Kind, ty: oxpeer::TrackEntryType, source: Option<oxpeer::TrackSource>, sim: Option<bool>, sc: Option<&str>| oxpeer::TrackEntry {
        type_: ty,
        room_id: "r1".into(),
        track_id: format!("t-{user}"),
        kind,
        codec: None,
        fmtp: None,
        user_id: Some(user.into()),
        csrc: None,
        source,
        active: None,
        muted: None,
        simulcast: sim,
        scalability: sc.map(str::to_string),
    };
    use oxpeer::{Kind, TrackEntryType as T, TrackSource as S};
    assert!(echo::echoed_camera(&entry("a", Kind::Video, T::Individual, Some(S::Camera), None, None), "bot"), "정:IMPL-OPS-BOT-UNIT 에코 영상 ① 사람의 전이중 카메라");
    assert!(!echo::echoed_camera(&entry("a", Kind::Video, T::Individual, Some(S::Screen), None, None), "bot"), "화면 공유는 되돌리지 않는다");
    assert!(!echo::echoed_camera(&entry("a", Kind::Video, T::Slot, None, None, None), "bot"), "반이중 슬롯 영상은 되돌리지 않는다");
    assert!(!echo::echoed_camera(&entry("bot", Kind::Video, T::Individual, None, None, None), "bot"), "봇 제 트랙");
    assert!(!echo::echoed_camera(&entry("a", Kind::Audio, T::Individual, None, None, None), "bot"), "음성 트랙");
    let sim = entry("a", Kind::Video, T::Individual, Some(S::Camera), Some(true), Some("L3T3"));
    let one = entry("a", Kind::Video, T::Individual, Some(S::Camera), None, None);
    assert_eq!((echo::cap_for(&sim, 0), echo::cap_for(&sim, 1), echo::cap_for(&sim, 2), echo::cap_for(&one, 0)), (Some(0), Some(1), Some(2), None), "연:RULE-ROOM-BOT-METHODS set_layer — 고정 번호 그대로(l 0 · m 1 · h 2 — 연:RULE-PUB-RID-TO-SPATIAL) · 시뮬캐스트가 아니면 걸지 않는다");
}

fn refusal(name: &str) -> oxpeer::Error {
    oxpeer::Error { code: 0, name: name.into(), category: oxpeer::Category::Closed, permanent: false, message: None, details: None, cause: None }
}

#[tokio::test(start_paused = true)]
async fn an_echo_unmute_is_asked_again_until_it_is_taken_and_stops_when_the_track_is_gone() {
    for (last, want) in [(None, true), (Some("NO_TRACK"), false), (Some("CLOSED"), false)] {
        let asked = std::cell::Cell::new(0);
        let t0 = tokio::time::Instant::now();
        let opened = echo::until_open(|| {
            asked.set(asked.get() + 1);
            let r = match (asked.get(), last) {
                (1, _) => Err(refusal("REQ_EXPIRED")),
                (2, _) => Err(refusal("TRANSPORT")),
                (_, Some(n)) => Err(refusal(n)),
                (_, None) => Ok(()),
            };
            async move { r }
        })
        .await;
        assert_eq!((opened, asked.get(), t0.elapsed()), (want, 3, echo::REOPEN_WAIT * 2), "정:IMPL-OPS-BOT-UNIT 에코 영상 — 풀기가 실패하면 다시 하고 트랙이 끝났으면 그친다");
    }
}
