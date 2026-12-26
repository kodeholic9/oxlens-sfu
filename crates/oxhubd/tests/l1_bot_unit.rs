// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:RULE-ROOM-BOT-ROOM · 정:IMPL-ROOM-LIFE · 정:IMPL-OPS-BOT-UNIT · 정:RULE-OPS-SURFACE · 정:IMPL-CFG-SYSTEM-FILE · model: claude-opus-5-5
//! 1층 봇 방 · 봇 유닛의 게이트웨이 몫 — 봇 방 생성 가르기(`room_id` · `capacity` · 두 TTL · 지원 종류 밖 = 거절 · 빈 `bot` = 보통 방) · 봇 방은 서버가 uuid 를 짓고 봇 방 TTL 을 싣는다 · 지원 종류는 봇 유닛이 없으면 빈 집합 · 못 읽은 동안은 가르지 않는다 · 봇 유닛은 ready 에 세지 않는다 · 봇 유닛 인자에는 진단 파일 자리(`--data-root` · `--bot-keep-days`)가 있다 · 봇 방 진단 가르기(그 방의 봇 · 그 방 사람) · 진단 파일 읽기(줄 고르기 · 앞 자르기).

use std::time::Duration;

use common::policy::Policy;
use common::system::{RoomUnit, Unit, UnitKind};
use oxhubd::ops::supervisor::{Role, SupCfg, Supervisor, UnitState};
use oxhubd::room::{BOT_ROOM_DEPARTURE_TTL_SECS, BOT_ROOM_UNUSED_TTL_SECS, BotRefusal, BotRoom, PERMANENT_TTL, bot_room_of, settle};
use oxsig::msg::CreateRoomReq;

fn unit(id: &str, role: &str) -> Unit {
    Unit { id: id.into(), kind: UnitKind::Process, order: 3, role: role.into(), addr: None, cmd: vec!["true".into()], enabled: true, api_key: None }
}

fn sup(units: &[Unit]) -> std::sync::Arc<Supervisor> {
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let cfg = SupCfg {
        node: "n1".into(),
        hub_inst: "i1".into(),
        build_label: None,
        backoff_ms: vec![100],
        intensity_max: 5,
        intensity_window: Duration::from_secs(60),
        hello_timeout: Duration::from_secs(1),
        extra_args: Vec::new(),
        sfu_args: Vec::new(),
        launch: Vec::new(),
    };
    let s = Supervisor::new(units, cfg, tx);
    s.mark_state(Role::Bus, UnitState::Running, "l1");
    s
}

fn ask(bot: &str) -> CreateRoomReq {
    CreateRoomReq { name: "echo".into(), bot: Some(bot.into()), ..CreateRoomReq::default() }
}

#[test]
fn a_bot_room_refuses_a_room_id_a_capacity_and_both_ttls() {
    let known = ["echo".to_string()];
    let k = Some(&known[..]);
    assert_eq!(bot_room_of(&ask("echo"), k), Ok(Some(BotRoom { kind: "echo".into() })), "연:RULE-ROOM-BOT-ROOM 종류 — a known kind is a bot room");
    let with = |f: &dyn Fn(&mut CreateRoomReq)| {
        let mut r = ask("echo");
        f(&mut r);
        bot_room_of(&r, k)
    };
    assert_eq!(with(&|r| r.room_id = Some("mine".into())), Err(BotRefusal::RoomId), "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-1① — the request's room_id is refused");
    assert_eq!(with(&|r| r.room_id = Some(String::new())), Ok(Some(BotRoom { kind: "echo".into() })), "연:RULE-ROOM-BOT-ROOM 방 id — an empty room_id is not a room_id");
    assert_eq!(with(&|r| r.capacity = Some(2)), Err(BotRefusal::Capacity), "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-2① capacity");
    assert_eq!(with(&|r| r.unused_ttl_secs = Some(5)), Err(BotRefusal::UnusedTtl), "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-2① unused_ttl_secs");
    assert_eq!(with(&|r| r.departure_ttl_secs = Some(0)), Err(BotRefusal::DepartureTtl), "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-2① departure_ttl_secs");
    assert_eq!(bot_room_of(&ask("nope"), k), Err(BotRefusal::UnknownKind), "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-7① an unknown kind is refused");
    assert_eq!(bot_room_of(&ask("echo"), Some(&[])), Err(BotRefusal::UnknownKind), "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-7① no bot unit — the empty set refuses every kind");
    assert_eq!(bot_room_of(&ask("nope"), None), Ok(Some(BotRoom { kind: "nope".into() })), "S-sym-IMPL-OPS-BOT-UNIT-5① never read — the kind passes unchecked");
    assert_eq!(bot_room_of(&ask(""), k), Ok(None), "연:ROOM.http.CREATE_ROOM bot — an empty bot is not a bot room");
    assert_eq!(bot_room_of(&CreateRoomReq { name: "x".into(), room_id: Some("r".into()), capacity: Some(4), ..CreateRoomReq::default() }, k), Ok(None), "an ordinary room keeps its room_id and capacity");
}

#[test]
fn the_server_names_a_bot_room_and_puts_the_bot_room_ttls() {
    let p = Policy::default();
    let a = settle(ask("echo"), Vec::new(), Some(BotRoom { kind: "echo".into() }), &p);
    let b = settle(ask("echo"), Vec::new(), Some(BotRoom { kind: "echo".into() }), &p);
    let (ra, rb) = (a.room_id.clone().unwrap_or_default(), b.room_id.clone().unwrap_or_default());
    assert!(!ra.is_empty() && ra != rb, "C-sym-R-ROOM-BOT-ROOM-SYMPTOMS-1② two asks are two rooms the server names — {ra} · {rb}");
    assert_eq!((a.unused_ttl_secs, a.departure_ttl_secs, a.bot.as_deref(), a.capacity), (Some(BOT_ROOM_UNUSED_TTL_SECS), Some(BOT_ROOM_DEPARTURE_TTL_SECS), Some("echo"), None), "연:RULE-ROOM-BOT-ROOM 수명 — the bot room ttls · the default capacity");
    assert_eq!((BOT_ROOM_UNUSED_TTL_SECS, BOT_ROOM_DEPARTURE_TTL_SECS), (60, 0), "연:RULE-ROOM-BOT-ROOM 수명 — 60 · 0");
    let plain = settle(CreateRoomReq { name: "x".into(), room_id: Some("r1".into()), bot: Some(String::new()), ..CreateRoomReq::default() }, vec!["talk".into()], None, &p);
    assert_eq!((plain.room_id.as_deref(), plain.bot.as_deref(), plain.record.as_deref()), (Some("r1"), None, Some(&["talk".to_string()][..])), "an ordinary room keeps its id · carries no bot");
    let pol = |v: u32| if v == 0 { PERMANENT_TTL } else { v };
    assert_eq!((plain.unused_ttl_secs, plain.departure_ttl_secs), (Some(pol(p.hub.room_unused_ttl_secs)), Some(pol(p.hub.room_departure_ttl_secs))), "an ordinary room still takes the policy ttls");
}

#[test]
fn supported_bot_kinds_come_from_the_bot_unit_and_are_open_until_first_read() {
    assert_eq!(sup(&[unit("n1", "sfu")]).bot_kinds(), Some(Vec::new()), "정:IMPL-OPS-BOT-UNIT 종류 등록 — no bot unit in the system file is the empty set");
    assert_eq!(sup(&[unit("b1", "bot")]).bot_kinds(), None, "S-sym-IMPL-OPS-BOT-UNIT-5① a bot unit not yet read — not checked");
    assert_eq!(sup(&[unit("b1", "bot")]).record_kinds(), Some(Vec::new()), "the bot unit is not a rec unit");
    assert_eq!(RoomUnit::Bot.kinds_path(), "unit/bot_kinds", "정:IMPL-OPS-BOT-UNIT 운영 표면 — GET /unit/bot_kinds");
    use oxhubd::ops::supervisor::kinds_after;
    let echo = vec!["echo".to_string()];
    assert_eq!(kinds_after(None, Ok(echo.clone())), Some(echo.clone()), "S-sym-IMPL-OPS-BOT-UNIT-5② a read sets the kinds");
    assert_eq!(kinds_after(Some(echo.clone()), Err("call timed out".into())), Some(echo.clone()), "S-sym-IMPL-OPS-BOT-UNIT-5③ a failed read keeps the last read set");
    assert_eq!(kinds_after(None, Err("refused".into())), None, "S-sym-IMPL-OPS-BOT-UNIT-5③ a failed first read stays unread — not checked");
}

#[test]
fn a_bot_unit_that_is_not_running_does_not_fail_ready() {
    let s = sup(&[unit("b1", "bot")]);
    assert_eq!(s.process_units().iter().map(|u| (u.id.as_str(), u.role)).collect::<Vec<_>>(), vec![("b1", Role::Bot)], "the supervisor starts and stops the bot unit");
    assert!(s.down_units().is_empty(), "정:RULE-OPS-SURFACE S-sym-IMPL-OPS-BOT-UNIT-2① a bot unit not Running does not take the node out of ready");
    let c = sup(&[unit("n1", "sfu"), unit("b1", "bot")]);
    assert_eq!(c.down_units(), vec!["n1".to_string()], "대조 — a media server that is not Running does");
}

#[test]
fn the_gateway_hands_the_bot_unit_its_system_file_and_the_diagnostics_place() {
    let dir = std::env::temp_dir().join(format!("oxhubd-l1-bot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let sys = dir.join("system.toml");
    let text = "[hub]\nlisten = \"127.0.0.1:11001\"\n[[hub.auth.api_keys]]\nkey = \"ox_k_bot\"\nsecret = \"s\"\nparticipant_types = [2]\n[[unit]]\nid = \"n1\"\nkind = \"process\"\norder = 1\nrole = \"sfu\"\ncmd = [\"x\"]\n[[unit]]\nid = \"b1\"\nkind = \"process\"\norder = 3\nrole = \"bot\"\ncmd = [\"x\"]\napi_key = \"ox_k_bot\"\n[bus]\nnamespace = \"ox\"\nlisten = [\"tcp/127.0.0.1:11201\"]\n";
    std::fs::write(&sys, text).expect("write");
    let policy = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../policy.toml");
    let load = |t: &str| {
        std::fs::write(&sys, t).expect("write");
        oxhubd::cfg::HubCfg::load(vec!["--system".into(), sys.display().to_string(), "--policy".into(), policy.display().to_string()])
    };
    assert!(load(text).is_err(), "정:IMPL-CFG-SYSTEM-FILE [data] root — bot 유닛이 있는데 없으면 기동 실패(진단 파일을 쓴다)");
    let cfg = load(&format!("{text}[data]\nroot = \"/d\"\nbot_keep_days = 7\n")).expect("load");
    let args = cfg.unit_args(RoomUnit::Bot);
    for k in ["--system", "--backoff-ms", "--intensity-max", "--intensity-window-secs", "--hub-base", "--data-root", "--bot-keep-days"] {
        assert!(args.iter().any(|a| a == k), "정:IMPL-CFG-SYSTEM-FILE bot 유닛 인자 {k}: {args:?}");
    }
    let at = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    assert_eq!((at("--data-root"), at("--bot-keep-days")), (Some("/d".into()), Some("7".into())), "정:IMPL-CFG-SYSTEM-FILE [data] bot_keep_days");
    for k in ["--rec-keep-days", "--token"] {
        assert!(!args.iter().any(|a| a == k), "정:IMPL-CFG-SYSTEM-FILE bot 유닛 — {k} 없음: {args:?}");
    }
    assert_eq!(cfg.system.unit_account(RoomUnit::Bot).map(|a| a.key.as_str()), Some("ox_k_bot"), "정:IMPL-OPS-BOT-UNIT 신원 — the bot unit finds its bot account");
    let _ = std::fs::remove_dir_all(&dir);
}

struct SlowBot {
    answer: Option<common::envelope::Reply>,
}

#[tonic::async_trait]
impl common::envelope::handle::handle_server::Handle for SlowBot {
    async fn hello(&self, _r: tonic::Request<common::envelope::handle::HelloReq>) -> Result<tonic::Response<common::envelope::handle::HelloRes>, tonic::Status> {
        Ok(tonic::Response::new(common::envelope::handle::HelloRes { epoch: "bot-e1".into(), build: "fake".into() }))
    }

    async fn call(&self, r: tonic::Request<common::envelope::handle::CallReq>) -> Result<tonic::Response<common::envelope::handle::CallRes>, tonic::Status> {
        let env = common::envelope::Envelope::decode(&r.into_inner().envelope).map_err(|e| tonic::Status::invalid_argument(e.to_string()))?;
        assert_eq!(env.path.as_deref(), Some("/unit/command"), "정:IMPL-ROOM-BOT-COMMAND ③ the gateway hands the operation envelope POST /unit/command");
        match &self.answer {
            Some(a) => Ok(tonic::Response::new(common::envelope::handle::CallRes { reply: a.encode() })),
            None => {
                tokio::time::sleep(Duration::from_secs(30)).await;
                Err(tonic::Status::unavailable("late"))
            }
        }
    }
}

async fn bot_handle(answer: Option<common::envelope::Reply>) -> std::sync::Arc<Supervisor> {
    let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("port");
    let addr = probe.local_addr().expect("addr");
    drop(probe);
    tokio::spawn(tonic::transport::Server::builder().add_service(common::envelope::handle::handle_server::HandleServer::new(SlowBot { answer })).serve(addr));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let s = sup(&[unit("b1", "bot")]);
    let client = common::envelope::handle::handle_client::HandleClient::connect(format!("http://{addr}")).await.expect("connect");
    let u = s.unit("b1").expect("unit");
    if let Ok(mut h) = u.handle.lock() {
        h.replace(oxhubd::bus::Local { client, epoch: "bot-e1".into(), unit: "b1".into() });
    }
    s.mark_state(Role::Bot, UnitState::Running, "l1");
    s
}

fn detail(bot: Option<&str>, me: Option<u8>) -> oxsig::msg::GetRoomRes {
    let member = |pt: u8| oxsig::msg::MemberInfo { user_id: "u".into(), role: None, select: true, participant_type: pt, metadata: None, permission: None };
    oxsig::msg::GetRoomRes {
        room_id: "r".into(),
        name: "r".into(),
        capacity: 1_000,
        user_count: 1,
        participants: Vec::new(),
        me: me.map(member),
        created_at: 0,
        record: Vec::new(),
        bot: bot.map(str::to_string),
        media_codecs: oxsig::msg::MediaCodecs::default(),
        version: oxsig::msg::Version { epoch: "e".into(), seq: 1 },
        tracks: None,
    }
}

#[test]
fn the_gateway_judges_the_room_and_the_caller_and_nothing_of_the_method() {
    use oxhubd::room::bot::{envelope, judge, parse};
    use oxsig::Code;
    assert_eq!(judge(&detail(None, Some(0))), Err(Code::NotBotRoom), "CP-CODE-NOT-BOT-ROOM① SV-CODE-3021-5005 the gateway judges an ordinary room before any forwarding");
    assert_eq!(judge(&detail(Some("echo"), None)), Err(Code::NotInRoom), "C-sym-R-ROOM-BOT-COMMAND-SYMPTOMS-4 not in the room");
    assert_eq!(judge(&detail(Some("echo"), Some(2))), Err(Code::NotInRoom), "C-sym-R-ROOM-BOT-COMMAND-SYMPTOMS-4 a bot participant is not the person");
    assert_eq!(judge(&detail(Some("echo"), Some(0))), Ok(()), "연:RULE-ROOM-BOT-COMMAND 누가 — the person in that bot room");
    let req = parse(br#"{"method":"anything_new","params":{"x":[1,2]}}"#).expect("C-sym-R-ROOM-BOT-COMMAND-SYMPTOMS-2 any method name passes the gateway");
    let env = envelope("r", "u", req);
    let cmd: common::envelope::UnitCommand = serde_json::from_value(env.body.clone()).expect("unit command");
    assert_eq!((cmd.method.as_str(), cmd.caller.as_str(), cmd.params.get("x").is_some()), ("anything_new", "u", true), "S-sym-IMPL-ROOM-BOT-COMMAND-1① the gateway forwards method · params untouched");
    assert_eq!(parse(br#"{"params":{}}"#).map_err(|f| f.code), Err(1003), "missing.BOT_COMMAND.method — 빠진 필수 칸은 MISSING_FIELD");
    assert_eq!(parse(br#"{"method":""}"#).map_err(|f| f.code), Err(1003), "빈 method 는 빠진 것(CREATE_ROOM name 선례)");
    assert_eq!(parse(br#"{"method":12345}"#).map_err(|f| f.code), Err(1002), "type.BOT_COMMAND.method");
    assert_eq!(parse(br#"{"method":"set_layer","params":[1]}"#).map_err(|f| f.code), Err(1002), "params not an object");
    let big = format!(r#"{{"method":"m","params":{{"x":"{}"}}}}"#, "a".repeat(common::envelope::BOT_COMMAND_MAX_BYTES));
    assert_eq!(parse(big.as_bytes()).map_err(|f| f.code), Err(1002), "연:RULE-ROOM-BOT-COMMAND 상한 15360");
    assert_eq!((common::envelope::BOT_COMMAND_MAX_BYTES, common::envelope::BOT_COMMAND_TIMEOUT.as_secs()), (15_360, 15), "연:RULE-ROOM-BOT-COMMAND 상한 · 응답 시한");
    let st = |c: Code| oxhubd::ops::http::bot_status(&c.failure());
    assert_eq!((st(Code::NotInRoom), st(Code::BotTimeout), st(Code::BotError), st(Code::BotNotJoined), st(Code::NotBotRoom), st(Code::UnknownMethod)), (403, 504, 502, 409, 409, 400), "연:ROOM.http.BOT_COMMAND 실패 상태 번호");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_gateway_answers_bot_not_joined_without_a_running_bot_unit() {
    let s = sup(&[unit("b1", "bot")]);
    let env = oxhubd::room::bot::envelope("r", "u", oxsig::msg::BotCommandReq { method: "set_layer".into(), params: None });
    match oxhubd::room::bot::local_unit(&s, &env).await {
        common::envelope::Reply::Fail { failure } => assert_eq!(failure.code, 3020, "CP-CODE-BOT-NOT-JOINED① C-sym-R-ROOM-BOT-COMMAND-SYMPTOMS-5 no Running bot unit on the node — answered at once, not a timeout"),
        other => panic!("expected 3020: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_bot_is_a_timeout_and_its_failure_passes_untouched() {
    let s = bot_handle(None).await;
    let env = oxhubd::room::bot::envelope("r", "u", oxsig::msg::BotCommandReq { method: "set_layer".into(), params: None });
    let t0 = std::time::Instant::now();
    match oxhubd::room::bot::local_unit_within(&s, &env, Duration::from_millis(300)).await {
        common::envelope::Reply::Fail { failure } => assert_eq!(failure.code, 5005, "CP-CODE-BOT-TIMEOUT① SV-CODE-3021-5005 C-sym-R-ROOM-BOT-COMMAND-SYMPTOMS-3 the bot did not answer in time"),
        other => panic!("expected 5005: {other:?}"),
    }
    assert!(t0.elapsed() < Duration::from_secs(2), "CP-CODE-BOT-TIMEOUT② no request hangs past the limit");
    let f = oxsig::Code::BotError.failure().with_message("layer refused");
    let s2 = bot_handle(Some(common::envelope::Reply::fail(f))).await;
    match oxhubd::room::bot::answer(oxhubd::room::bot::local_unit(&s2, &env).await) {
        Err(f) => assert_eq!((f.code, f.message.as_deref()), (5006, Some("layer refused")), "CP-CODE-BOT-ERROR① SV-CODE-1009-5006 the bot's failure passes untouched"),
        Ok(r) => panic!("expected 5006: {r:?}"),
    }
}

fn probe_detail(bot: Option<&str>, me: Option<u8>, roster: &[(&str, u8)]) -> oxsig::msg::GetRoomRes {
    let mut d = detail(bot, me);
    d.participants = roster.iter().map(|(u, pt)| oxsig::msg::MemberInfo { user_id: (*u).into(), role: None, select: true, participant_type: *pt, metadata: None, permission: None }).collect();
    d
}

#[test]
fn only_the_bot_of_that_room_asks_only_the_person_of_that_room() {
    use oxhubd::room::bot::{ProbeRefusal as R, probe_judge, probe_status};
    use oxsig::Code;
    let roster = [("p1", 0u8), ("bot-echo-n-r", 2u8)];
    assert_eq!(probe_judge(&probe_detail(None, Some(2), &roster), true, "p1"), Err(R::NotBotRoom), "연:RULE-ROOM-BOT-PROBE 봇 방이 아니면");
    assert_eq!(probe_judge(&probe_detail(Some("echo"), Some(2), &roster), false, "p1"), Err(R::NotTheBot), "S-sym-IMPL-ROOM-BOT-PROBE-1 C-sym-R-ROOM-BOT-PROBE-SYMPTOMS-1 participant_type 2 라도 봇 계정이 서명하지 않은 토큰이면 그 방의 봇이 아니다");
    assert_eq!(probe_judge(&probe_detail(Some("echo"), Some(0), &roster), true, "p1"), Err(R::NotTheBot), "C-sym-R-ROOM-BOT-PROBE-SYMPTOMS-1 그 방 사람이 부르면");
    assert_eq!(probe_judge(&probe_detail(Some("echo"), None, &roster), true, "p1"), Err(R::NotTheBot), "그 방에 들지 않은 봇");
    assert_eq!(probe_judge(&probe_detail(Some("echo"), Some(2), &roster), true, "stranger"), Err(R::NotAPerson), "C-sym-R-ROOM-BOT-PROBE-SYMPTOMS-2 그 방 사람이 아니면");
    assert_eq!(probe_judge(&probe_detail(Some("echo"), Some(2), &roster), true, "bot-echo-n-r"), Err(R::NotAPerson), "C-sym-R-ROOM-BOT-PROBE-SYMPTOMS-2 봇 자신 · 봇 참가자는 물을 사람이 아니다");
    assert_eq!(probe_judge(&probe_detail(Some("echo"), Some(2), &roster), true, "p1"), Ok(()), "연:RULE-ROOM-BOT-PROBE 그 방의 봇 → 그 방 사람");
    let (a, b, c) = (R::NotBotRoom, R::NotTheBot, R::NotAPerson);
    assert_eq!([(a.failure().code, a.status()), (b.failure().code, b.status()), (c.failure().code, c.status())], [(3021, 409), (3002, 403), (3002, 404)], "연:ROOM.http.BOT_PROBE 거절 갈래 — 부른 쪽 3002 403(봇 명령 선례) · 물을 사람 3002 404");
    assert_ne!(b.failure().message, c.failure().message, "두 3002 는 message 로도 갈린다");
    let st = |c: Code| probe_status(&c.failure());
    assert_eq!((st(Code::RoomNotFound), st(Code::InvalidPayload), st(Code::TokenInvalid)), (404, 400, 401), "연:ROOM.http.BOT_PROBE 실패 상태 번호");
    let key = |secret: &str| common::system::ApiKey { key: "k".into(), secret: secret.into(), name: None, participant_types: vec![2], hidden_allowed: false, ops_allowed: false, hook_allowed: false, subscribe: None, facts: None };
    let accounts = oxhubd::ses::token::Accounts { keys: vec![key("bot-secret"), key("other-secret")], jwt_secret: None };
    let req = |k: &str, s: &str| oxsig::msg::TokenReq { api_key: k.into(), api_secret: s.into(), user_id: "b".into(), participant_type: Some(2), hidden: None, metadata: None, permission: None };
    let mut other = accounts.clone();
    other.keys[0].key = "kb".into();
    let tok = other.issue(&req("k", "other-secret"), 60, 0).expect("issue").token;
    let mine = other.issue(&req("kb", "bot-secret"), 60, 0).expect("issue").token;
    assert!(oxhubd::ses::token::Accounts::signed_with(&mine, "bot-secret"), "정:IMPL-ROOM-BOT-PROBE ③ 봇 계정 비밀로 서명");
    assert!(!oxhubd::ses::token::Accounts::signed_with(&tok, "bot-secret"), "S-sym-IMPL-ROOM-BOT-PROBE-1 다른 계정이 낸 participant_type 2 토큰은 봇 계정 서명이 아니다");
}

#[test]
fn the_diagnostics_file_is_read_by_ts_and_cut_at_the_front() {
    use oxhubd::ops::admin::{bot_diag_ask, pick_diag_lines};
    let text = (1..=5).map(|i| json_line(i * 100)).collect::<Vec<_>>().join("\n") + "\n\n";
    let (all, cut) = pick_diag_lines(&text, None, None, 10);
    assert_eq!((all.len(), cut), (5, false), "운영:RULE-READ-BOT-DIAG 줄은 파일 그대로 · 빈 줄 뺌");
    let (mid, _) = pick_diag_lines(&text, Some(200), Some(400), 10);
    assert_eq!(mid, vec![json_line(200), json_line(300), json_line(400)], "운영:RULE-READ-BOT-DIAG since · until 은 줄의 ts");
    let (tail, cut) = pick_diag_lines(&text, None, None, 2);
    assert_eq!((tail, cut), (vec![json_line(400), json_line(500)], true), "O-sym-RULE-READ-BOT-DIAG-2 상한을 넘으면 앞(오래된 쪽)을 자른다 · truncated");
    let q = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect::<std::collections::HashMap<_, _>>();
    assert!(bot_diag_ask("..", &q(&[])).is_err() && bot_diag_ask("a/b", &q(&[])).is_err(), "방 id 가 키 조각으로 무효면 1002");
    assert!(bot_diag_ask("r", &q(&[("since", "x")])).is_err() && bot_diag_ask("r", &q(&[("since", "5"), ("until", "1")])).is_err());
    assert_eq!(bot_diag_ask("r", &q(&[("since", "1")])).ok(), Some((Some(1), None)));
}

fn json_line(ts: u64) -> String {
    format!(r#"{{"line":"probe","ts":{ts}}}"#)
}


#[test]
fn bot_probe_cursor_is_passed_as_params_and_a_bad_number_is_invalid_payload() {
    let q = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<std::collections::HashMap<_, _>>();
    let p = oxhubd::room::bot::probe_params(&q(&[("since_seq", "42"), ("since_at", "1796139377000")])).unwrap();
    assert_eq!((p.since_seq, p.since_at), (Some(42), Some(1_796_139_377_000)), "정:IMPL-ROOM-BOT-PROBE ⑤ 연:RULE-AUX-PROBE-PARAMS 커서를 params 에 그대로");
    assert_eq!(oxhubd::room::bot::probe_params(&q(&[])).unwrap(), oxsig::msg::ProbeParams::default(), "커서 없으면 params {{}}");
    assert_eq!(serde_json::to_value(oxsig::msg::ProbeParams::default()).unwrap(), serde_json::json!({}));
    for bad in [("since_seq", "x"), ("since_seq", "-1"), ("since_seq", "4294967296"), ("since_at", "1.5")] {
        let f = oxhubd::room::bot::probe_params(&q(&[bad])).unwrap_err();
        assert_eq!(f.code, oxsig::Code::InvalidPayload.num(), "정:IMPL-ROOM-BOT-PROBE ① 커서 꼴이 틀리면 1002 — {bad:?}");
    }
}

#[test]
fn a_bot_command_body_answers_by_the_one_number_space() {
    let code = |b: &[u8]| oxhubd::room::bot::parse(b).map(|_| ()).map_err(|f| f.code);
    let (missing, invalid) = (Err(oxsig::Code::MissingField.num()), Err(oxsig::Code::InvalidPayload.num()));
    assert_eq!(code(br#"{"params":{}}"#), missing, "연:RULE-ERR-ONE-NUMBER-ONE-MEANING · 연:ROOM.http.BOT_COMMAND — no method is MISSING_FIELD");
    assert_eq!(code(br#"{"method":""}"#), missing, "연:ROOM.http.BOT_COMMAND — an empty method is MISSING_FIELD(같은 접속점 묶음의 빈 이름 선례 — CREATE_ROOM name)");
    assert_eq!(code(br#"{"method":7}"#), invalid, "연:RULE-ERR-ONE-NUMBER-ONE-MEANING — a method of the wrong type is INVALID_PAYLOAD");
    assert_eq!(code(br#"{"method":"m","params":[1]}"#), invalid, "정:IMPL-ROOM-BOT-COMMAND ① — params not an object is INVALID_PAYLOAD");
    assert_eq!(code(b"not json"), invalid, "정:IMPL-ROOM-BOT-COMMAND ① — a body that is not JSON is INVALID_PAYLOAD");
    assert_eq!(code(&vec![b' '; common::envelope::BOT_COMMAND_MAX_BYTES + 1]), invalid, "정:IMPL-ROOM-BOT-COMMAND ① — over the body limit is INVALID_PAYLOAD");
    assert_eq!(code(br#"{"method":"m"}"#), Ok(()), "control — a method alone is taken");
}
