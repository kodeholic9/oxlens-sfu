// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CFG-SYSTEM-FILE · 운영:RULE-BOOT-ARGS · 정:IMPL-OPS-REC-UNIT · 정:IMPL-OPS-BOT-UNIT · 운영:RULE-CTL-LOG-LEVEL · model: claude-opus-5-5
//! 1층 hub 가 녹음 · 봇 유닛에 넘기는 인자 — `--hub-base` 는 hub 가 실제로 듣는 주소(`--listen` 이 파일값을 덮으면 덮은 값) · 정책 파일 경로(`--policy`)도 넘긴다(유닛이 그 파일의 로깅 값으로 선다).

use common::system::RoomUnit;

fn load(listen: Option<&str>) -> (oxhubd::cfg::HubCfg, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("oxhubd-l1-unit-args-{}-{}", std::process::id(), listen.unwrap_or("file").replace(':', "_")));
    std::fs::create_dir_all(&dir).expect("dir");
    let sys = dir.join("system.toml");
    let text = "[hub]\nlisten = \"0.0.0.0:19810\"\nbase_path = \"/media\"\n[[hub.auth.api_keys]]\nkey = \"ox_k_rec\"\nsecret = \"s\"\nparticipant_types = [1]\nhidden_allowed = true\n[[unit]]\nid = \"n1\"\nkind = \"process\"\norder = 1\nrole = \"sfu\"\ncmd = [\"x\"]\n[[unit]]\nid = \"r1\"\nkind = \"process\"\norder = 3\nrole = \"rec\"\ncmd = [\"x\"]\napi_key = \"ox_k_rec\"\n[data]\nroot = \"/d\"\n[bus]\nnamespace = \"ox\"\nlisten = [\"tcp/127.0.0.1:7810\"]\n";
    std::fs::write(&sys, text).expect("write");
    let policy = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../policy.toml");
    let mut argv = vec!["--system".to_string(), sys.display().to_string(), "--policy".to_string(), policy.display().to_string()];
    if let Some(l) = listen {
        argv.extend(["--listen".to_string(), l.to_string()]);
    }
    (oxhubd::cfg::HubCfg::load(argv).expect("load"), policy)
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[test]
fn the_hub_base_handed_to_room_units_is_where_the_hub_listens() {
    let (cfg, _) = load(Some("127.0.0.1:19811"));
    for ru in RoomUnit::ALL {
        let args = cfg.unit_args(ru);
        assert_eq!(
            (cfg.listen.as_str(), arg(&args, "--hub-base").as_deref()),
            ("127.0.0.1:19811", Some("http://127.0.0.1:19811/media")),
            "정:IMPL-CFG-SYSTEM-FILE ↔ 운영:RULE-BOOT-ARGS — --listen 이 파일값을 덮으면 {ru:?} 유닛의 --hub-base 도 hub 가 실제로 듣는 그 주소다(아니면 녹음 방이 201 로 서도 녹음이 안 된다)"
        );
    }
    let (cfg, _) = load(None);
    assert_eq!(arg(&cfg.unit_args(RoomUnit::Rec), "--hub-base").as_deref(), Some("http://127.0.0.1:19810/media"), "대조 — 덮지 않으면 파일의 [hub] listen(모든 주소면 루프백)");
}

#[test]
fn room_units_get_the_policy_file_the_hub_read() {
    let (cfg, policy) = load(None);
    for ru in RoomUnit::ALL {
        let handed = arg(&cfg.unit_args(ru), "--policy").map(std::path::PathBuf::from);
        assert_eq!(
            handed.and_then(|p| std::fs::canonicalize(p).ok()),
            std::fs::canonicalize(&policy).ok(),
            "운영:RULE-CTL-LOG-LEVEL · 정:IMPL-CFG-SYSTEM-FILE — {ru:?} 유닛도 hub 가 읽은 정책 파일로 로깅을 세운다(Policy::default 아님)"
        );
    }
}
