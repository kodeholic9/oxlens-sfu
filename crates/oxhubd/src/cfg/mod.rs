// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-CFG-THREE-PLACES · 정:IMPL-CFG-SYSTEM-FILE · 정:IMPL-OPS-BOT-UNIT · 운영:RULE-BOOT-ARGS · 정:RULE-BUS-KEYSPACE · 정:CAND-CFG-SFUD-NODE-GRACE · 정:IMPL-OPS-REC-UNIT · model: claude-opus-5-5
//! hub 의 값 — 인자(strict) · 시스템 파일 · 정책 파일을 한 번 읽어 최종값으로 · 배너 칸은 출처 이름 그대로.

use std::path::PathBuf;

use common::args::Args;
use common::policy::Policy;
use common::system::{RoomUnit, System};

use crate::ops::supervisor::UnitLaunch;

pub const ARGS: &[&str] = &["system", "policy", "id", "build", "listen", "log-dir", "log-socket"];

pub struct HubCfg {
    pub args: Args,
    pub system: System,
    pub system_path: PathBuf,
    pub policy: Policy,
    pub policy_path: PathBuf,
    pub node: String,
    pub listen: String,
    pub log_dir: Option<PathBuf>,
    pub log_socket: Option<PathBuf>,
    pub build_label: Option<String>,
}

pub fn compiled_build() -> &'static str {
    common::ident::COMPILED
}

impl HubCfg {
    pub fn load(argv: Vec<String>) -> Result<HubCfg, String> {
        let args = Args::parse(argv, ARGS, &["version"]).map_err(|e| e.to_string())?;
        let system_path = args.get("system").unwrap_or("system.toml").to_string();
        let policy_path = args.get("policy").unwrap_or("policy.toml").to_string();
        let system = System::load(std::path::Path::new(&system_path)).map_err(|e| e.to_string())?;
        let system_path = std::fs::canonicalize(&system_path).unwrap_or_else(|_| PathBuf::from(&system_path));
        let policy = Policy::load(std::path::Path::new(&policy_path)).map_err(|e| e.to_string())?;
        let policy_path = std::fs::canonicalize(&policy_path).unwrap_or_else(|_| PathBuf::from(&policy_path));
        let node = match args.get("id") {
            Some(n) => n.to_string(),
            None => system.first_sfu_unit().map(|u| u.id.clone()).ok_or_else(|| "--id 없음 · sfu 유닛 없음".to_string())?,
        };
        if !common::keyspace::valid_piece(&node) {
            return Err(format!("node_id {node:?} 는 키 조각이 못 된다"));
        }
        let listen = args.get("listen").map(|s| s.to_string()).unwrap_or_else(|| system.hub.listen.clone());
        let log_dir = args.get("log-dir").map(PathBuf::from).or_else(|| system.hub.log_dir.as_ref().map(PathBuf::from));
        let log_socket = args.get("log-socket").map(PathBuf::from).or_else(|| system.hub.log_socket.as_ref().map(PathBuf::from));
        let build_label = args.get("build").map(|s| s.to_string());
        Ok(HubCfg { args, system, system_path, policy, policy_path, node, listen, log_dir, log_socket, build_label })
    }

    pub fn build_id(&self) -> String {
        common::ident::build_id(compiled_build(), self.build_label.as_deref())
    }

    pub fn banner_fields(&self) -> Vec<(String, String)> {
        let mut v = self.args.banner_fields();
        v.extend(self.system.banner_fields());
        v.extend(self.policy.banner_fields_hub());
        v
    }

    pub fn child_args(&self) -> Vec<String> {
        let mut a = vec!["--bus-namespace".to_string(), self.system.bus.namespace.clone()];
        if let Some(l) = self.system.bus.listen.first() {
            a.push("--bus-connect".into());
            a.push(l.clone());
        }
        if let Some(d) = &self.log_dir {
            a.push("--log-dir".into());
            a.push(d.display().to_string());
        }
        if let Some(s) = &self.log_socket {
            a.push("--log-socket".into());
            a.push(s.display().to_string());
        }
        a
    }

    pub fn sfu_args(&self) -> Vec<String> {
        vec!["--node-grace-secs".into(), self.system.supervisor.node_grace_secs.to_string()]
    }

    pub fn rec_args(&self) -> Vec<String> {
        self.unit_args(RoomUnit::Rec)
    }

    pub fn launches(&self) -> Vec<UnitLaunch> {
        RoomUnit::ALL.into_iter().map(|unit| UnitLaunch { unit, args: self.unit_args(unit) }).collect()
    }

    pub fn unit_args(&self, ru: RoomUnit) -> Vec<String> {
        let mut a = vec!["--system".to_string(), self.system_path.display().to_string(), "--policy".to_string(), self.policy_path.display().to_string()];
        if ru.writes_files() {
            if let Some(r) = self.system.data_root() {
                a.push("--data-root".into());
                a.push(r.to_string());
            }
            a.push(ru.keep_days_arg().into());
            a.push(self.system.keep_days_of(ru).to_string());
        }
        let sv = &self.system.supervisor;
        a.push("--backoff-ms".into());
        a.push(sv.backoff_ms.iter().map(u64::to_string).collect::<Vec<_>>().join(","));
        a.push("--intensity-max".into());
        a.push(sv.intensity_max.to_string());
        a.push("--intensity-window-secs".into());
        a.push(sv.intensity_window_secs.to_string());
        a.push("--hub-base".into());
        a.push(hub_base(&self.listen, &self.system.hub.base_path, self.system.hub.tls.is_some()));
        if let Some(t) = &self.system.hub.tls {
            a.push("--hub-ca".into());
            a.push(t.cert.clone());
        }
        if ru == RoomUnit::Rec {
            let fb = self.system.file_base();
            a.push("--file-base".into());
            let own = self.system.file.as_ref().and_then(|f| f.listen.as_deref()).unwrap_or(&self.listen);
            a.push(if fb.is_empty() { hub_base(own, &self.system.hub.base_path, self.system.hub.tls.is_some()) } else { fb.join(",") });
        }
        a
    }
}

pub fn hub_base(listen: &str, base_path: &str, tls: bool) -> String {
    let scheme = if tls { "https" } else { "http" };
    let at = match listen.rsplit_once(':') {
        Some(("0.0.0.0", port)) => format!("127.0.0.1:{port}"),
        Some(("[::]" | "::", port)) => format!("[::1]:{port}"),
        _ => listen.to_string(),
    };
    format!("{scheme}://{at}{}", base_path.trim_end_matches('/'))
}
