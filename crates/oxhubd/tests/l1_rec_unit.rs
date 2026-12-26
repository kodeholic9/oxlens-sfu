// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-REC-UNIT · 정:IMPL-SES-TOKEN-ISSUE · 정:IMPL-ROOM-LIFE · 정:RULE-OPS-SURFACE · 정:IMPL-CFG-SYSTEM-FILE · 연:ROOM.http.CREATE_ROOM · model: claude-opus-5-5
//! 1층 녹음 유닛의 감독 — `role = "rec"` 유닛은 `/healthz/ready` 에 세지 않는다(미디어 서버는 센다 — 대조) · 슈퍼바이저가 띄우고 멈추는 유닛 목록에는 든다 · ★게이트웨이는 녹음 유닛에 토큰을 넘기지 않고 시스템 파일 경로(`--system`)를 넘긴다 — 유닛이 그 파일의 녹음 계정으로 `/auth/token` 을 스스로 부른다 · 녹음 계정 토큰(`rec-{node}-{room}` · 참가자 종류 1 · 투명)은 계정 비밀로 발급되고 검증된다 · 지원 종류(rec 유닛 없음 = 빈 집합 · 못 읽음 = 기본 셋 · 읽음 = 그 집합) · 방 생성의 `record` 가르기(모르는 이름 1002 · 중복 없이 요청 차례).

use std::time::Duration;

use common::system::{ApiKey, Unit, UnitKind};
use oxhubd::ops::supervisor::{Role, SupCfg, Supervisor, UnitState, supported_kinds};
use oxhubd::room::record_kinds_of;
use oxhubd::ses::token::Accounts;
use oxsig::Code;
use serde_json::json;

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

fn accounts(jwt: Option<&str>) -> Accounts {
    Accounts { keys: vec![ApiKey { key: "k".into(), secret: "s".into(), name: None, participant_types: vec![0, 1], hidden_allowed: true, ops_allowed: false, hook_allowed: false, subscribe: None, facts: None }], jwt_secret: jwt.map(str::to_string) }
}

#[test]
fn a_rec_unit_that_is_not_running_does_not_fail_ready() {
    let s = sup(&[unit("r1", "rec")]);
    assert_eq!(s.process_units().iter().map(|u| (u.id.as_str(), u.role)).collect::<Vec<_>>(), vec![("r1", Role::Rec)], "the supervisor starts and stops the rec unit");
    assert!(s.down_units().is_empty(), "정:RULE-OPS-SURFACE S-sym-IMPL-OPS-REC-UNIT-2 — a rec unit not Running does not take the node out of ready");
    let c = sup(&[unit("n1", "sfu"), unit("r1", "rec")]);
    assert_eq!(c.down_units(), vec!["n1".to_string()], "대조 — a media server that is not Running does");
}

#[test]
fn the_hub_base_is_the_listen_and_base_path_with_loopback_for_any() {
    use oxhubd::cfg::hub_base;
    assert_eq!(hub_base("0.0.0.0:11001", "/media", false), "http://127.0.0.1:11001/media", "정:IMPL-CFG-SYSTEM-FILE --hub-base — 모든 주소면 같은 갈래의 루프백");
    assert_eq!(hub_base("[::]:11001", "/media", true), "https://[::1]:11001/media", "[hub.tls] 면 https");
    assert_eq!(hub_base("10.0.0.5:8443", "/", true), "https://10.0.0.5:8443", "listen · base_path 그대로");
}

#[test]
fn the_gateway_hands_the_rec_unit_its_system_file_and_no_token() {
    let dir = std::env::temp_dir().join(format!("oxhubd-l1-rec-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let sys = dir.join("system.toml");
    let text = "[hub]\nlisten = \"127.0.0.1:11001\"\n[[hub.auth.api_keys]]\nkey = \"ox_k_rec\"\nsecret = \"s\"\nparticipant_types = [1]\nhidden_allowed = true\n[[unit]]\nid = \"n1\"\nkind = \"process\"\norder = 1\nrole = \"sfu\"\ncmd = [\"x\"]\n[[unit]]\nid = \"r1\"\nkind = \"process\"\norder = 3\nrole = \"rec\"\ncmd = [\"x\"]\napi_key = \"ox_k_rec\"\n[data]\nroot = \"/d\"\nfile_base = [\"http://store-1:11001\"]\n[bus]\nnamespace = \"ox\"\nlisten = [\"tcp/127.0.0.1:11201\"]\n";
    std::fs::write(&sys, text).expect("write");
    let policy = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../policy.toml");
    let cfg = oxhubd::cfg::HubCfg::load(vec!["--system".into(), sys.display().to_string(), "--policy".into(), policy.display().to_string()]).expect("load");
    let args = cfg.rec_args();
    let at = args.iter().position(|a| a == "--system").expect("정:IMPL-CFG-SYSTEM-FILE — hub 가 rec 유닛에 --system 을 덧붙인다");
    let handed = std::path::PathBuf::from(&args[at + 1]);
    assert_eq!(std::fs::canonicalize(&handed).ok(), std::fs::canonicalize(&sys).ok(), "정:IMPL-OPS-REC-UNIT 신원 — the path is the system file the hub read");
    let read = common::system::System::load(&handed).expect("the unit reads the same file");
    assert_eq!(read.rec_account().map(|a| a.key.as_str()), Some("ox_k_rec"), "the rec unit finds its recording account there");
    assert!(!args.iter().any(|a| a == "--token"), "정:IMPL-SES-TOKEN-ISSUE 발급 경로는 하나 — the gateway signs no token for the rec unit: {args:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_recording_account_token_binds_as_a_hidden_recorder_of_that_room() {
    let acc = accounts(Some("j"));
    let req = oxsig::msg::TokenReq { api_key: "k".into(), api_secret: "s".into(), user_id: "rec-n1-r1".into(), participant_type: Some(1), hidden: Some(true), metadata: None, permission: None };
    let t = acc.issue(&req, 60, 2048).expect("정:IMPL-SES-TOKEN-ISSUE — the recording account issues at the front door");
    let id = acc.verify_user(&t.token).expect("it binds");
    assert_eq!((id.user_id.as_str(), id.claims.participant_type, id.claims.hidden), ("rec-n1-r1", 1, true), "정:IMPL-OPS-REC-UNIT 방마다 신원 — participant_type 1 · hidden");
    let other = Accounts { keys: Vec::new(), jwt_secret: None };
    assert_eq!(other.verify_user(&t.token).map(|i| i.user_id), Err(Code::TokenInvalid), "정:IMPL-SES-TOKEN-ISSUE 검증 비밀 = 계정 비밀 전부 + jwt_secret — nothing else opens a token");
}

#[test]
fn supported_record_kinds_come_from_the_rec_unit_and_are_open_until_first_read() {
    assert_eq!(supported_kinds(false, None), Some(Vec::new()), "정:IMPL-OPS-REC-UNIT 결과물 소비자 — no rec unit in the system file is the empty set");
    assert_eq!(supported_kinds(false, Some(&["talk".to_string()])), Some(Vec::new()));
    assert_eq!(supported_kinds(true, None), None, "never read since the gateway started — not checked (a passing state is not a lasting refusal)");
    assert_eq!(supported_kinds(true, Some(&["talk".to_string(), "x".to_string()])), Some(vec!["talk".to_string(), "x".to_string()]), "read — the unit's registered set");
    assert_eq!(sup(&[unit("n1", "sfu")]).record_kinds(), Some(Vec::new()), "stand check — the supervisor without a rec unit");
    assert_eq!(sup(&[unit("r1", "rec")]).record_kinds(), None, "stand check — the supervisor with a rec unit not yet read");
}

#[test]
fn the_room_record_list_is_kept_in_request_order_without_repeats_and_unknown_names_refuse() {
    let kinds: Vec<String> = ["talk", "tracks", "raw"].iter().map(|s| s.to_string()).collect();
    let known = Some(kinds.as_slice());
    assert_eq!(record_kinds_of(None, known).ok(), Some(Vec::<String>::new()), "연:ROOM.http.CREATE_ROOM 없으면 녹음하지 않는다");
    assert_eq!(record_kinds_of(Some(&json!(null)), known).ok(), Some(Vec::<String>::new()));
    assert_eq!(record_kinds_of(Some(&json!(["raw", "talk", "raw"])), known).ok(), Some(vec!["raw".to_string(), "talk".to_string()]), "중복 없이 요청 차례로");
    for bad in [json!(["talk", "hls"]), json!(true), json!("talk"), json!([1])] {
        let f = record_kinds_of(Some(&bad), known).expect_err("refused");
        assert_eq!(f.code, 1002, "정:IMPL-ROOM-LIFE 생성 — {bad} is INVALID_PAYLOAD");
    }
    assert_eq!(record_kinds_of(Some(&json!(["talk"])), Some(&[])).map_err(|f| f.code), Err(1002), "the empty set refuses a non-empty record");
    assert!(record_kinds_of(Some(&json!([])), Some(&[])).is_ok_and(|v| v.is_empty()), "an empty record is fine without a rec unit");
    assert_eq!(record_kinds_of(Some(&json!(["hls", "talk", "hls"])), None).ok(), Some(vec!["hls".to_string(), "talk".to_string()]), "not yet read — names pass unchecked · still without repeats in request order");
    assert_eq!(record_kinds_of(Some(&json!(true)), None).map_err(|f| f.code), Err(1002), "not yet read — the shape is still checked");
}
