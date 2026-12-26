// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CFG-SYSTEM-FILE · 정:RULE-CFG-THREE-PLACES · 정:RULE-BUS-SHAPE · 정:RULE-BUS-KEYSPACE · 정:RULE-MESH-SHAPE · 정:RULE-CHAT-GATEWAY-MODULE · 정:IMPL-CHAT-MEMBERSHIP · 정:IMPL-CHAT-STORE-FORMS · 정:IMPL-OPS-REC-UNIT · 정:RULE-CHAT-EXT-SUB · 정:RULE-HOOK-FACTS-SUB · 정:RULE-HOOK-WEBHOOK · 정:RULE-HOOK-DIRECT · 연:RULE-CHAT-FILE-SWITCH · model: claude-opus-5-5
//! 시스템 파일 —키 전량 strict(모르는 키 = 기동 실패) · `[bus]` 는 oxmesh router 의 접속 좌표와 배포 이름공간 · `[chat] db` 값의 꼴이 채팅 저장소를 고른다(모르는 꼴 = 기동 실패 · 배너는 비밀번호를 가린다) · `[data]` 는 남아야 할 파일의 뿌리(녹음 유닛이 있으면 필수) · 계정 `subscribe`(꼴이 틀린 항목 · 연동 허용 없는 계정 · 키 조각이 못 되는 계정 키 · 채팅 없음 = 기동 실패) · 계정 `facts`(카탈로그 밖 이름 · 연동 허용 없는 계정 · 키 조각이 못 되는 계정 키 = 기동 실패) · `[[hook.webhooks]]`(url http · https · secret `whsec_` + base64 · 풀린 24 ~ 64 바이트 · 연동 허용 계정 key 하나에 하나) · `[hook] zenoh_*`(zenoh 입구 — `tls/` 꼴 · 인증서 · 키 · CA 넷이 함께 · `[chat]` 없이 선다) · `facts_bundle_max_bytes`.

use serde::Deserialize;

use crate::extsub::{ExtSubs, Subscribe};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemError(pub String);

impl std::fmt::Display for SystemError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "system: {}", self.0)
    }
}

impl std::error::Error for SystemError {}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct System {
    pub hub: HubSection,
    #[serde(default)]
    pub unit: Vec<Unit>,
    pub bus: Bus,
    #[serde(default)]
    pub supervisor: Supervisor,
    #[serde(default)]
    pub hook: Option<HookSection>,
    #[serde(default)]
    pub chat: Option<ChatSection>,
    #[serde(default)]
    pub data: Option<DataSection>,
    #[serde(default)]
    pub file: Option<FileSection>,
}

pub const FILE_MAX_BYTES_DEFAULT: u64 = 104_857_600;
pub const FILE_MAX_UPLOADS_DEFAULT: usize = 32;
pub const FILE_MAX_DOWNLOADS_DEFAULT: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileDriver {
    Local,
    S3,
}

impl FileDriver {
    pub fn as_str(self) -> &'static str {
        match self {
            FileDriver::Local => "local",
            FileDriver::S3 => "s3",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileSection {
    pub driver: FileDriver,
    pub base: String,
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub max_bytes: Option<u64>,
    #[serde(default)]
    pub max_uploads: Option<usize>,
    #[serde(default)]
    pub max_downloads: Option<usize>,
    #[serde(default)]
    pub listen: Option<String>,
    #[serde(default)]
    pub rec_keep_days: Option<u32>,
}

impl FileSection {
    pub fn max_bytes(&self) -> u64 {
        self.max_bytes.unwrap_or(FILE_MAX_BYTES_DEFAULT)
    }

    pub fn max_uploads(&self) -> usize {
        self.max_uploads.unwrap_or(FILE_MAX_UPLOADS_DEFAULT)
    }

    pub fn max_downloads(&self) -> usize {
        self.max_downloads.unwrap_or(FILE_MAX_DOWNLOADS_DEFAULT)
    }

    pub fn rec_keep_days(&self) -> u32 {
        self.rec_keep_days.unwrap_or(REC_KEEP_DAYS_DEFAULT)
    }

    pub fn validate(&self) -> Result<(), SystemError> {
        if self.base.is_empty() {
            return Err(SystemError("file.base 가 비었다".into()));
        }
        if self.driver == FileDriver::Local {
            if !self.base.starts_with('/') {
                return Err(SystemError(format!("file.base {:?} — local 은 절대 디렉터리", self.base)));
            }
            if self.endpoint.is_some() || self.region.is_some() {
                return Err(SystemError("file.endpoint · file.region 은 s3 만 읽는다".into()));
            }
        }
        if let Some(l) = &self.listen
            && l.rsplit_once(':').and_then(|(h, p)| (!h.is_empty()).then_some(p)).and_then(|p| p.parse::<u16>().ok()).is_none()
        {
            return Err(SystemError(format!("file.listen {l:?} — <주소>:<포트>")));
        }
        if self.max_bytes == Some(0) || self.max_uploads == Some(0) || self.max_downloads == Some(0) || self.rec_keep_days == Some(0) {
            return Err(SystemError("file.max_bytes · max_uploads · max_downloads · rec_keep_days 는 1 이상".into()));
        }
        Ok(())
    }
}

pub const ROLE_SFU: &str = "sfu";
pub const ROLE_LOG: &str = "log";
pub const ROLES: [&str; 4] = [ROLE_SFU, ROLE_LOG, ROLE_REC, ROLE_BOT];
pub const BUS_UNIT_ID: &str = "bus";
pub const UNIT_STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(20);
pub const UNIT_STOP_MARGIN: std::time::Duration = std::time::Duration::from_secs(1);

pub fn unit_stop_budget() -> std::time::Duration {
    UNIT_STOP_GRACE.saturating_sub(UNIT_STOP_MARGIN)
}
pub const PARTICIPANT_TYPE_MAX: u8 = 2;

pub fn participant_type_known(pt: u8) -> bool {
    pt <= PARTICIPANT_TYPE_MAX
}

pub const REC_KEEP_DAYS_DEFAULT: u32 = 30;
pub const BOT_KEEP_DAYS_DEFAULT: u32 = 30;
pub const ROLE_REC: &str = "rec";
pub const REC_KINDS_PATH: &str = "unit/record_kinds";
pub const ROLE_BOT: &str = "bot";
pub const BOT_KINDS_PATH: &str = "unit/bot_kinds";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RoomUnit {
    Rec,
    Bot,
}

impl RoomUnit {
    pub const ALL: [RoomUnit; 2] = [RoomUnit::Rec, RoomUnit::Bot];

    pub fn of(role: &str) -> Option<RoomUnit> {
        RoomUnit::ALL.into_iter().find(|r| r.role() == role)
    }

    pub fn role(self) -> &'static str {
        match self {
            RoomUnit::Rec => ROLE_REC,
            RoomUnit::Bot => ROLE_BOT,
        }
    }

    pub fn kinds_path(self) -> &'static str {
        match self {
            RoomUnit::Rec => REC_KINDS_PATH,
            RoomUnit::Bot => BOT_KINDS_PATH,
        }
    }

    pub fn participant_type(self) -> u8 {
        match self {
            RoomUnit::Rec => 1,
            RoomUnit::Bot => 2,
        }
    }

    pub fn needs_hidden(self) -> bool {
        match self {
            RoomUnit::Rec => true,
            RoomUnit::Bot => false,
        }
    }

    pub fn account_fits(self, acc: &ApiKey) -> bool {
        acc.participant_types.contains(&self.participant_type()) && (!self.needs_hidden() || acc.hidden_allowed)
    }

    pub fn writes_files(self) -> bool {
        match self {
            RoomUnit::Rec | RoomUnit::Bot => true,
        }
    }

    pub fn keep_days_arg(self) -> &'static str {
        match self {
            RoomUnit::Rec => "--rec-keep-days",
            RoomUnit::Bot => "--bot-keep-days",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataSection {
    #[serde(default)]
    pub root: Option<String>,
    #[serde(default)]
    pub rec_keep_days: Option<u32>,
    #[serde(default)]
    pub bot_keep_days: Option<u32>,
    #[serde(default)]
    pub file_base: Option<Vec<String>>,
}

impl DataSection {
    pub fn keep_days(&self) -> u32 {
        self.rec_keep_days.unwrap_or(REC_KEEP_DAYS_DEFAULT)
    }

    pub fn bot_keep_days(&self) -> u32 {
        self.bot_keep_days.unwrap_or(BOT_KEEP_DAYS_DEFAULT)
    }
}

pub use oxsig::msg::Visibility;

pub const DB_POOL_DEFAULT: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatDb {
    Memory,
    Sqlite(String),
    Postgres(String),
}

impl ChatDb {
    pub fn parse(v: &str) -> Result<ChatDb, String> {
        if v == "memory:" {
            Ok(ChatDb::Memory)
        } else if let Some(p) = v.strip_prefix("sqlite:")
            && !p.is_empty()
        {
            Ok(ChatDb::Sqlite(p.to_string()))
        } else if v.starts_with("postgres://") {
            Ok(ChatDb::Postgres(v.to_string()))
        } else {
            Err(format!("chat.db {:?} — memory: · sqlite:<경로> · postgres://… 중 하나여야 한다", ChatDb::shown_of(v)))
        }
    }

    pub fn shown_of(v: &str) -> String {
        let Some((scheme, rest)) = v.split_once("://") else { return v.to_string() };
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let (auth, tail) = rest.split_at(end);
        let Some((info, host)) = auth.rsplit_once('@') else { return v.to_string() };
        match info.split_once(':') {
            Some((user, _)) => format!("{scheme}://{user}:***@{host}{tail}"),
            None => v.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatSection {
    pub db: String,
    #[serde(default)]
    pub db_pool: Option<usize>,
    #[serde(default)]
    pub history_visibility: Visibility,
    #[serde(default = "default_undelivered_ttl_days")]
    pub undelivered_ttl_days: u64,
    #[serde(default = "default_catchup_bundle_max_msgs")]
    pub catchup_bundle_max_msgs: usize,
    #[serde(default = "default_catchup_bundle_max_bytes")]
    pub catchup_bundle_max_bytes: usize,
    #[serde(default = "default_live_bundle_max_bytes")]
    pub live_bundle_max_bytes: usize,
}

impl ChatSection {
    pub fn form(&self) -> Result<ChatDb, String> {
        ChatDb::parse(&self.db)
    }

    pub fn pool(&self) -> usize {
        self.db_pool.unwrap_or(DB_POOL_DEFAULT)
    }
}

fn default_live_bundle_max_bytes() -> usize {
    65_536
}

fn default_undelivered_ttl_days() -> u64 {
    7
}

fn default_catchup_bundle_max_msgs() -> usize {
    100
}

fn default_catchup_bundle_max_bytes() -> usize {
    524_288
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HubSection {
    pub listen: String,
    #[serde(default = "default_base_path")]
    pub base_path: String,
    #[serde(default)]
    pub log_dir: Option<String>,
    #[serde(default)]
    pub log_socket: Option<String>,
    #[serde(default)]
    pub tls: Option<Tls>,
    #[serde(default)]
    pub auth: Auth,
    #[serde(default = "default_send_queue_max_bytes")]
    pub send_queue_max_bytes: usize,
}

fn default_send_queue_max_bytes() -> usize {
    4_194_304
}

fn default_base_path() -> String {
    "/media".to_string()
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    pub cert: String,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Auth {
    #[serde(default)]
    pub jwt_secret: Option<String>,
    #[serde(default)]
    pub api_keys: Vec<ApiKey>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApiKey {
    pub key: String,
    pub secret: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default = "default_participant_types")]
    pub participant_types: Vec<u8>,
    #[serde(default)]
    pub hidden_allowed: bool,
    #[serde(default)]
    pub ops_allowed: bool,
    #[serde(default)]
    pub hook_allowed: bool,
    #[serde(default)]
    pub subscribe: Option<Subscribe>,
    #[serde(default)]
    pub facts: Option<Vec<String>>,
}

impl ApiKey {
    pub fn subscribes(&self) -> bool {
        self.subscribe.as_ref().is_some_and(|s| !s.is_empty())
    }

    pub fn wants_facts(&self) -> bool {
        self.facts.as_ref().is_some_and(|f| !f.is_empty())
    }
}

pub const WEBHOOK_SECRET_PREFIX: &str = "whsec_";
pub const WEBHOOK_SECRET_BYTES: std::ops::RangeInclusive<usize> = 24..=64;

pub fn webhook_secret_key(secret: &str) -> Result<Vec<u8>, &'static str> {
    use base64::Engine;
    let rest = secret.strip_prefix(WEBHOOK_SECRET_PREFIX).ok_or("whsec_ 로 시작하지 않는다")?;
    let key = base64::engine::general_purpose::STANDARD.decode(rest).map_err(|_| "whsec_ 뒤가 base64 로 풀리지 않는다")?;
    if !WEBHOOK_SECRET_BYTES.contains(&key.len()) {
        return Err("풀린 바이트가 24 ~ 64 밖");
    }
    Ok(key)
}

pub fn webhook_url_ok(url: &str) -> bool {
    ["http://", "https://"].iter().any(|p| url.strip_prefix(p).is_some_and(|h| !h.is_empty()))
}

fn default_participant_types() -> Vec<u8> {
    vec![0]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UnitKind {
    Process,
    Remote,
    Inproc,
}

impl UnitKind {
    pub fn as_str(self) -> &'static str {
        match self {
            UnitKind::Process => "process",
            UnitKind::Remote => "remote",
            UnitKind::Inproc => "inproc",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unit {
    pub id: String,
    pub kind: UnitKind,
    pub order: i32,
    #[serde(default = "default_role")]
    pub role: String,
    #[serde(default)]
    pub addr: Option<String>,
    #[serde(default)]
    pub cmd: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub api_key: Option<String>,
}

fn default_role() -> String {
    ROLE_SFU.to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bus {
    #[serde(default)]
    pub listen: Vec<String>,
    #[serde(default)]
    pub advertise: Vec<String>,
    #[serde(default)]
    pub connect: Vec<String>,
    pub namespace: String,
    #[serde(default = "default_follow_sessions")]
    pub follow_sessions: bool,
}

fn default_follow_sessions() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Supervisor {
    #[serde(default = "default_backoff")]
    pub backoff_ms: Vec<u64>,
    #[serde(default = "default_intensity_max")]
    pub intensity_max: u32,
    #[serde(default = "default_intensity_window")]
    pub intensity_window_secs: u64,
    #[serde(default = "default_hello_timeout")]
    pub hello_timeout_ms: u64,
    #[serde(default = "default_node_grace")]
    pub node_grace_secs: u64,
}

impl Default for Supervisor {
    fn default() -> Self {
        Supervisor {
            backoff_ms: default_backoff(),
            intensity_max: default_intensity_max(),
            intensity_window_secs: default_intensity_window(),
            hello_timeout_ms: default_hello_timeout(),
            node_grace_secs: default_node_grace(),
        }
    }
}

fn default_backoff() -> Vec<u64> {
    vec![200, 500, 1000, 2000, 5000]
}
fn default_intensity_max() -> u32 {
    5
}
fn default_intensity_window() -> u64 {
    60
}
fn default_hello_timeout() -> u64 {
    10_000
}
fn default_node_grace() -> u64 {
    30
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookSection {
    #[serde(default)]
    pub webhooks: Vec<Webhook>,
    #[serde(default)]
    pub zenoh_listen: Option<String>,
    #[serde(default)]
    pub zenoh_cert: Option<String>,
    #[serde(default)]
    pub zenoh_key: Option<String>,
    #[serde(default)]
    pub zenoh_ca: Option<String>,
    #[serde(default)]
    pub facts_bundle_max_bytes: Option<usize>,
}

pub const ZENOH_SCHEME: &str = "tls/";
pub const FACTS_BUNDLE_MAX_BYTES_DEFAULT: usize = 65_536;

impl HookSection {
    pub fn facts_bundle_max_bytes(&self) -> usize {
        self.facts_bundle_max_bytes.unwrap_or(FACTS_BUNDLE_MAX_BYTES_DEFAULT)
    }

    pub fn zenoh_files(&self) -> [(&'static str, Option<&str>); 3] {
        [("zenoh_cert", self.zenoh_cert.as_deref()), ("zenoh_key", self.zenoh_key.as_deref()), ("zenoh_ca", self.zenoh_ca.as_deref())]
    }

    fn validate(&self) -> Result<(), SystemError> {
        let files = self.zenoh_files();
        match self.zenoh_listen.as_deref() {
            Some(l) => {
                if !l.starts_with(ZENOH_SCHEME) || l.len() == ZENOH_SCHEME.len() {
                    return Err(SystemError(format!("hook.zenoh_listen {l:?} — tls/<host>:<port> 꼴만 받는다")));
                }
                if let Some((k, _)) = files.iter().find(|(_, v)| v.is_none_or(str::is_empty)) {
                    return Err(SystemError(format!("hook.zenoh_listen 이 있는데 hook.{k} 가 없다")));
                }
            }
            None => {
                if let Some((k, _)) = files.iter().find(|(_, v)| v.is_some()) {
                    return Err(SystemError(format!("hook.{k} 가 있는데 hook.zenoh_listen 이 없다 — 읽지 않는 키")));
                }
            }
        }
        Ok(())
    }

    fn validate_webhooks(&self, keys: &[ApiKey]) -> Result<(), SystemError> {
        let mut seen = std::collections::HashSet::new();
        for (i, w) in self.webhooks.iter().enumerate() {
            if !webhook_url_ok(&w.url) {
                return Err(SystemError(format!("hook.webhooks[{i}].url {:?} — http · https 꼴만 받는다", w.url)));
            }
            if let Err(why) = webhook_secret_key(&w.secret) {
                return Err(SystemError(format!("hook.webhooks[{i}].secret — {why}")));
            }
            match keys.iter().find(|k| k.key == w.key) {
                None => return Err(SystemError(format!("hook.webhooks[{i}].key {:?} 가 계정 목록에 없다", w.key))),
                Some(k) if !k.hook_allowed => {
                    return Err(SystemError(format!("hook.webhooks[{i}].key {:?} — hook_allowed 계정이 아니다", w.key)));
                }
                Some(k) if !k.wants_facts() => {
                    return Err(SystemError(format!("hook.webhooks[{i}].key {:?} — 그 계정에 facts 가 없어 받을 사실이 없다", w.key)));
                }
                Some(_) => {}
            }
            if !seen.insert(w.key.as_str()) {
                return Err(SystemError(format!("hook.webhooks[{i}].key {:?} — 한 계정에 webhook 둘", w.key)));
            }
        }
        Ok(())
    }

    pub fn webhook_of(&self, key: &str) -> Option<&Webhook> {
        self.webhooks.iter().find(|w| w.key == key)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Webhook {
    pub url: String,
    pub secret: String,
    pub key: String,
}

impl System {
    pub fn parse(text: &str) -> Result<System, SystemError> {
        let s: System = toml::from_str(text).map_err(|e| SystemError(e.to_string()))?;
        s.validate()?;
        Ok(s)
    }

    pub fn load(path: &std::path::Path) -> Result<System, SystemError> {
        let text = std::fs::read_to_string(path).map_err(|e| SystemError(format!("{}: {e}", path.display())))?;
        System::parse(&text)
    }

    pub fn value_fault(&self) -> Option<String> {
        if let Some(u) = self.unit.iter().find(|u| !ROLES.contains(&u.role.as_str())) {
            return Some(format!("unit {} role = {:?} 는 sfu · log · rec · bot 밖이다", u.id, u.role));
        }
        if let Some(u) = self.unit.iter().find(|u| u.role == ROLE_LOG && u.kind != UnitKind::Inproc) {
            return Some(format!("unit {} role = log 는 kind = inproc 다", u.id));
        }
        if self.unit.iter().any(|u| u.id == BUS_UNIT_ID) {
            return Some(format!("unit id {BUS_UNIT_ID:?} 는 감독자의 버스 유닛 이름이다"));
        }
        if let Some(r) = ROLES.into_iter().find(|r| self.unit.iter().filter(|u| u.role == *r).count() > 1) {
            return Some(format!("role = {r} 유닛이 둘 이상이다"));
        }
        if self.hub.send_queue_max_bytes == 0 {
            return Some("hub.send_queue_max_bytes 는 1 이상".into());
        }
        let mut keys = std::collections::HashSet::new();
        if let Some(k) = self.hub.auth.api_keys.iter().find(|k| !keys.insert(k.key.as_str())) {
            return Some(format!("계정 key {:?} 중복", k.key));
        }
        if let Some((k, pt)) = self.hub.auth.api_keys.iter().find_map(|k| k.participant_types.iter().find(|p| !participant_type_known(**p)).map(|p| (k, p))) {
            return Some(format!("계정 {:?} — participant_types 의 {pt} 는 0 ~ {PARTICIPANT_TYPE_MAX} 밖이다", k.key));
        }
        if self.bus.listen.is_empty() && self.unit.iter().any(|u| u.kind == UnitKind::Process && u.enabled) {
            return Some("process 유닛이 있는데 bus.listen 이 비었다 — 넘길 --bus-connect 가 없다".into());
        }
        None
    }

    pub fn validate(&self) -> Result<(), SystemError> {
        if !crate::keyspace::valid_piece(&self.bus.namespace) {
            return Err(SystemError(format!("bus.namespace {:?} 는 키 조각이 못 된다", self.bus.namespace)));
        }
        if let Some(why) = self.value_fault() {
            return Err(SystemError(why));
        }
        let mut seen = std::collections::HashSet::new();
        for u in &self.unit {
            if !seen.insert(u.id.clone()) {
                return Err(SystemError(format!("unit id {} 중복", u.id)));
            }
            if u.kind == UnitKind::Process && u.cmd.is_empty() {
                return Err(SystemError(format!("unit {} process 인데 cmd 가 없다", u.id)));
            }
            if let Some(r) = RoomUnit::of(&u.role)
                && u.kind != UnitKind::Process
            {
                return Err(SystemError(format!("unit {} role = {} 는 kind = process 다", u.id, r.role())));
            }
        }
        if self.unit.iter().any(|u| RoomUnit::of(&u.role).is_some_and(RoomUnit::writes_files) && u.enabled) && self.data_root().is_none() {
            return Err(SystemError("role = rec · bot 유닛이 있는데 [data] root 가 없다".into()));
        }
        for u in &self.unit {
            let Some(r) = RoomUnit::of(&u.role) else {
                if u.api_key.is_some() {
                    return Err(SystemError(format!("unit {} — api_key 는 rec · bot 유닛만 읽는다", u.id)));
                }
                continue;
            };
            if !u.enabled {
                continue;
            }
            let Some(key) = u.api_key.as_deref() else {
                return Err(SystemError(format!("unit {} — {} 유닛에 계정 api_key 가 없다", u.id, r.role())));
            };
            let Some(acc) = self.hub.auth.api_keys.iter().find(|k| k.key == key) else {
                return Err(SystemError(format!("unit {} — api_key {key:?} 가 계정 목록에 없다", u.id)));
            };
            if !r.account_fits(acc) {
                let need = if r.needs_hidden() { format!("participant_types 에 {} · hidden_allowed", r.participant_type()) } else { format!("participant_types 에 {}", r.participant_type()) };
                return Err(SystemError(format!("unit {} — {} 유닛 계정 {key:?} 는 {need} 가 있어야 한다", u.id, r.role())));
            }
        }
        for k in &self.hub.auth.api_keys {
            if let Some(bad) = k.facts.iter().flatten().find(|f| !crate::envelope::facts_item_ok(f)) {
                return Err(SystemError(format!("계정 {:?} — facts 항목 {bad:?} 는 사실 카탈로그에 없다", k.key)));
            }
            if !k.subscribes() && !k.wants_facts() {
                continue;
            }
            if !k.hook_allowed {
                return Err(SystemError(format!("계정 {:?} — subscribe · facts 는 hook_allowed 계정에만 둔다", k.key)));
            }
            if !crate::keyspace::valid_piece(&k.key) {
                return Err(SystemError(format!(
                    "계정 {:?} — subscribe · facts 가 있는 계정의 key 는 버스 키 조각이 못 된다(빈 값 · / * $ ? #)",
                    k.key
                )));
            }
        }
        if let Some(h) = &self.hook {
            h.validate()?;
            h.validate_webhooks(&self.hub.auth.api_keys)?;
        }
        if self.chat.is_none()
            && let Some(k) = self.hub.auth.api_keys.iter().find(|k| k.subscribes())
        {
            return Err(SystemError(format!("계정 {:?} — subscribe 가 있는데 [chat] 이 없다", k.key)));
        }
        if let Some(f) = &self.file {
            if self.chat.is_none() {
                return Err(SystemError("[file] 이 있는데 [chat] 이 없다".into()));
            }
            f.validate()?;
            let port = |l: &str| l.rsplit_once(':').map(|(_, p)| p.to_string());
            if let Some(l) = &f.listen
                && port(l) == port(&self.hub.listen)
            {
                return Err(SystemError(format!("file.listen {l:?} — hub.listen 과 같은 포트")));
            }
        }
        if let Some(b) = self.data.as_ref().and_then(|d| d.file_base.as_ref())
            && let Some(bad) = b.iter().find(|x| !(x.starts_with("http://") || x.starts_with("https://")))
        {
            return Err(SystemError(format!("data.file_base {bad:?} — http(s):// 주소")));
        }
        if self.unit.iter().any(|u| u.enabled && RoomUnit::of(&u.role) == Some(RoomUnit::Rec)) && self.file_base().is_empty() && self.file.is_none() {
            return Err(SystemError("rec 유닛이 있는데 [data] file_base 도 [file] 도 없다 — 녹취를 올릴 곳이 없다".into()));
        }
        if let Some(c) = &self.chat {
            let form = c.form().map_err(SystemError)?;
            match (c.db_pool, &form) {
                (Some(_), ChatDb::Memory | ChatDb::Sqlite(_)) => return Err(SystemError("chat.db_pool 은 postgres:// 꼴에서만 읽는다".into())),
                (Some(0), _) => return Err(SystemError("chat.db_pool 은 1 이상".into())),
                _ => {}
            }
        }
        Ok(())
    }

    pub fn zenoh_listen(&self) -> Option<&str> {
        self.hook.as_ref().and_then(|h| h.zenoh_listen.as_deref())
    }

    pub fn ext_subs(&self) -> ExtSubs {
        ExtSubs::new(
            self.hub
                .auth
                .api_keys
                .iter()
                .filter(|k| k.hook_allowed)
                .filter_map(|k| k.subscribe.clone().map(|s| (k.key.clone(), s)))
                .collect(),
        )
    }

    pub fn first_sfu_unit(&self) -> Option<&Unit> {
        self.unit.iter().find(|u| u.role == ROLE_SFU)
    }

    pub fn rec_account(&self) -> Option<&ApiKey> {
        self.unit_account(RoomUnit::Rec)
    }

    pub fn unit_account(&self, r: RoomUnit) -> Option<&ApiKey> {
        let key = self.unit.iter().find(|u| u.role == r.role() && u.enabled)?.api_key.as_deref()?;
        self.hub.auth.api_keys.iter().find(|k| k.key == key)
    }

    pub fn has_unit(&self, r: RoomUnit) -> bool {
        self.unit.iter().any(|u| u.role == r.role())
    }

    pub fn data_root(&self) -> Option<&str> {
        self.data.as_ref().and_then(|d| d.root.as_deref()).filter(|r| !r.is_empty())
    }

    pub fn rec_keep_days(&self) -> u32 {
        self.data.as_ref().map(|d| d.keep_days()).unwrap_or(REC_KEEP_DAYS_DEFAULT)
    }

    pub fn file_base(&self) -> Vec<String> {
        self.data.as_ref().and_then(|d| d.file_base.clone()).unwrap_or_default()
    }

    pub fn bot_keep_days(&self) -> u32 {
        self.data.as_ref().map(|d| d.bot_keep_days()).unwrap_or(BOT_KEEP_DAYS_DEFAULT)
    }

    pub fn keep_days_of(&self, r: RoomUnit) -> u32 {
        match r {
            RoomUnit::Rec => self.rec_keep_days(),
            RoomUnit::Bot => self.bot_keep_days(),
        }
    }

    pub fn banner_fields(&self) -> Vec<(String, String)> {
        let opt = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".to_string());
        let h = &self.hub;
        let mut v: Vec<(String, String)> = vec![
            ("hub.listen".into(), h.listen.clone()),
            ("hub.base_path".into(), h.base_path.clone()),
            ("hub.log_dir".into(), opt(&h.log_dir)),
            ("hub.log_socket".into(), opt(&h.log_socket)),
            ("hub.tls.cert".into(), h.tls.as_ref().map(|t| t.cert.clone()).unwrap_or_else(|| "-".into())),
            ("hub.tls.key".into(), h.tls.as_ref().map(|t| t.key.clone()).unwrap_or_else(|| "-".into())),
            ("hub.auth.jwt_secret".into(), if h.auth.jwt_secret.is_some() { "***".into() } else { "-".into() }),
            ("hub.send_queue_max_bytes".into(), h.send_queue_max_bytes.to_string()),
        ];
        for (i, k) in h.auth.api_keys.iter().enumerate() {
            let p = format!("hub.auth.api_keys[{i}]");
            v.push((format!("{p}.key"), k.key.clone()));
            v.push((format!("{p}.secret"), "***".into()));
            v.push((format!("{p}.name"), opt(&k.name)));
            v.push((
                format!("{p}.participant_types"),
                k.participant_types.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","),
            ));
            v.push((format!("{p}.hidden_allowed"), k.hidden_allowed.to_string()));
            v.push((format!("{p}.ops_allowed"), k.ops_allowed.to_string()));
            v.push((format!("{p}.hook_allowed"), k.hook_allowed.to_string()));
            v.push((
                format!("{p}.subscribe"),
                match &k.subscribe {
                    Some(s) => format!("[{}]", s.raw().iter().map(|x| format!("{x:?}")).collect::<Vec<_>>().join(",")),
                    None => "-".into(),
                },
            ));
            v.push((
                format!("{p}.facts"),
                match &k.facts {
                    Some(f) => format!("[{}]", f.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>().join(",")),
                    None => "-".into(),
                },
            ));
        }
        for (i, u) in self.unit.iter().enumerate() {
            let p = format!("unit[{i}]");
            v.push((format!("{p}.id"), u.id.clone()));
            v.push((format!("{p}.kind"), u.kind.as_str().into()));
            v.push((format!("{p}.order"), u.order.to_string()));
            v.push((format!("{p}.role"), u.role.clone()));
            v.push((format!("{p}.addr"), opt(&u.addr)));
            v.push((format!("{p}.cmd"), if u.cmd.is_empty() { "-".into() } else { u.cmd.join(" ") }));
            v.push((format!("{p}.enabled"), u.enabled.to_string()));
            v.push((format!("{p}.api_key"), opt(&u.api_key)));
        }
        let b = &self.bus;
        v.push(("bus.listen".into(), b.listen.join(",")));
        v.push(("bus.advertise".into(), if b.advertise.is_empty() { "-".into() } else { b.advertise.join(",") }));
        v.push(("bus.connect".into(), if b.connect.is_empty() { "-".into() } else { b.connect.join(",") }));
        v.push(("bus.namespace".into(), b.namespace.clone()));
        v.push(("bus.follow_sessions".into(), b.follow_sessions.to_string()));
        let s = &self.supervisor;
        v.push(("supervisor.backoff_ms".into(), s.backoff_ms.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")));
        v.push(("supervisor.intensity_max".into(), s.intensity_max.to_string()));
        v.push(("supervisor.intensity_window_secs".into(), s.intensity_window_secs.to_string()));
        v.push(("supervisor.hello_timeout_ms".into(), s.hello_timeout_ms.to_string()));
        v.push(("supervisor.node_grace_secs".into(), s.node_grace_secs.to_string()));
        match &self.hook {
            Some(hk) if !hk.webhooks.is_empty() => {
                for (i, w) in hk.webhooks.iter().enumerate() {
                    v.push((format!("hook.webhooks[{i}].url"), w.url.clone()));
                    v.push((format!("hook.webhooks[{i}].secret"), "***".into()));
                    v.push((format!("hook.webhooks[{i}].key"), w.key.clone()));
                }
            }
            _ => v.push(("hook.webhooks".into(), "-".into())),
        }
        let hk = self.hook.clone().unwrap_or_default();
        v.push(("hook.zenoh_listen".into(), hk.zenoh_listen.clone().unwrap_or_else(|| "-".into())));
        for (k, val) in hk.zenoh_files() {
            v.push((format!("hook.{k}"), val.unwrap_or("-").to_string()));
        }
        v.push(("hook.facts_bundle_max_bytes".into(), hk.facts_bundle_max_bytes().to_string()));
        match &self.chat {
            Some(c) => {
                v.push(("chat.db".into(), ChatDb::shown_of(&c.db)));
                let pg = matches!(c.form(), Ok(ChatDb::Postgres(_)));
                v.push(("chat.db_pool".into(), if pg { c.pool().to_string() } else { "-".into() }));
                v.push(("chat.history_visibility".into(), c.history_visibility.as_str().into()));
                v.push(("chat.undelivered_ttl_days".into(), c.undelivered_ttl_days.to_string()));
                v.push(("chat.catchup_bundle_max_msgs".into(), c.catchup_bundle_max_msgs.to_string()));
                v.push(("chat.catchup_bundle_max_bytes".into(), c.catchup_bundle_max_bytes.to_string()));
                v.push(("chat.live_bundle_max_bytes".into(), c.live_bundle_max_bytes.to_string()));
            }
            None => v.push(("chat".into(), "-".into())),
        }
        v.push(("data.root".into(), self.data_root().unwrap_or("-").to_string()));
        v.push(("data.rec_keep_days".into(), self.rec_keep_days().to_string()));
        v.push(("data.bot_keep_days".into(), self.bot_keep_days().to_string()));
        let fb = self.file_base();
        v.push(("data.file_base".into(), if fb.is_empty() { "-".into() } else { fb.join(",") }));
        match &self.file {
            Some(f) => {
                v.push(("file.driver".into(), f.driver.as_str().into()));
                v.push(("file.base".into(), f.base.clone()));
                v.push(("file.endpoint".into(), f.endpoint.clone().unwrap_or_else(|| "-".into())));
                v.push(("file.region".into(), f.region.clone().unwrap_or_else(|| "-".into())));
                v.push(("file.max_bytes".into(), f.max_bytes().to_string()));
                v.push(("file.max_uploads".into(), f.max_uploads().to_string()));
                v.push(("file.max_downloads".into(), f.max_downloads().to_string()));
                v.push(("file.listen".into(), f.listen.clone().unwrap_or_else(|| "-".into())));
                v.push(("file.rec_keep_days".into(), f.rec_keep_days().to_string()));
            }
            None => v.push(("file".into(), "-".into())),
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: &str = "[hub]\nlisten = \"0.0.0.0:11001\"\n[bus]\nnamespace = \"ox\"\nlisten = [\"tcp/127.0.0.1:11201\"]\n";

    #[test]
    fn strict_and_fixed() {
        let s = System::parse(MIN).unwrap();
        assert_eq!(s.hub.base_path, "/media");
        assert_eq!(s.supervisor.node_grace_secs, 30);
        assert!(System::parse(&format!("{MIN}typo = 1\n")).is_err());
        assert!(System::parse(&MIN.replace("[bus]", "[zenoh]")).is_err());
        assert!(System::parse(&format!("{MIN}mode = \"router\"\n")).is_err());
        assert!(System::parse(&MIN.replace("\"ox\"", "\"o/x\"")).is_err());
        assert!(s.banner_fields().iter().any(|(k, v)| k == "hub.auth.jwt_secret" && v == "-"));
        assert!(s.banner_fields().iter().any(|(k, v)| k == "hub.send_queue_max_bytes" && v == "4194304"));
        let c = System::parse(&format!("{MIN}[chat]\ndb = \"memory:\"\n")).unwrap();
        assert!(c.banner_fields().iter().any(|(k, v)| k == "chat.live_bundle_max_bytes" && v == "65536"));
        assert!(c.banner_fields().iter().any(|(k, v)| k == "chat.db_pool" && v == "-"));
        let p = System::parse(&format!("{MIN}[chat]\ndb = \"postgres://u@h/d\"\n")).unwrap();
        assert!(p.banner_fields().iter().any(|(k, v)| k == "chat.db_pool" && v == "16"));
        assert!(System::parse(&format!("{MIN}[chat]\ndb = \"x\"\n")).is_err());
        assert!(System::parse(&format!("{MIN}[chat]\ndb = \"sqlite:/x\"\ndb_pool = 4\n")).is_err());
    }

    #[test]
    fn a_rec_unit_names_its_recording_account() {
        let acct = |pts: &str, hidden: bool| format!("[[hub.auth.api_keys]]\nkey = \"ox_k_rec\"\nsecret = \"rec-secret\"\nparticipant_types = {pts}\nhidden_allowed = {hidden}\n");
        let unit = |role: &str, key: Option<&str>| {
            let k = key.map(|k| format!("api_key = \"{k}\"\n")).unwrap_or_default();
            format!("[[unit]]\nid = \"u-{role}\"\nkind = \"process\"\norder = 3\nrole = \"{role}\"\ncmd = [\"x\"]\n{k}")
        };
        let data = "[data]\nroot = \"/d\"\nfile_base = [\"http://store-1:11001\"]\n";
        let ok = System::parse(&format!("{MIN}{}{}{data}", acct("[1]", true), unit("rec", Some("ox_k_rec")))).expect("정:IMPL-CFG-SYSTEM-FILE rec 유닛 칸 api_key = 녹음 계정");
        assert_eq!(ok.rec_account().map(|a| (a.key.as_str(), a.secret.as_str())), Some(("ox_k_rec", "rec-secret")), "정:IMPL-OPS-REC-UNIT 신원 — 유닛은 같은 파일의 계정 목록에서 그 key 의 secret 을 찾는다");
        assert!(ok.banner_fields().iter().any(|(k, v)| k == "unit[0].api_key" && v == "ox_k_rec"), "정:RULE-CFG-THREE-PLACES 배너 전량 — unit[i].api_key");
        for (why, text) in [
            ("rec 유닛에 api_key 가 없음", format!("{MIN}{}{}{data}", acct("[1]", true), unit("rec", None))),
            ("api_key 가 계정 목록에 없음", format!("{MIN}{}{}{data}", acct("[1]", true), unit("rec", Some("ox_k_other")))),
            ("녹음 계정에 participant_type 1 이 없음", format!("{MIN}{}{}{data}", acct("[0]", true), unit("rec", Some("ox_k_rec")))),
            ("녹음 계정이 hidden_allowed 가 아님", format!("{MIN}{}{}{data}", acct("[1]", false), unit("rec", Some("ox_k_rec")))),
            ("rec 가 아닌 유닛의 api_key", format!("{MIN}{}{}", acct("[1]", true), unit("sfu", Some("ox_k_rec")))),
        ] {
            assert!(System::parse(&text).is_err(), "정:IMPL-CFG-SYSTEM-FILE 녹음 계정의 기동 실패 — {why}");
        }
        let off = format!("{MIN}{}enabled = false\n", unit("rec", None));
        assert!(System::parse(&off).is_ok_and(|s| s.rec_account().is_none()), "a disabled rec unit is not read for an account");
    }

    #[test]
    fn a_bot_unit_names_its_bot_account() {
        let acct = |pts: &str| format!("[[hub.auth.api_keys]]\nkey = \"ox_k_bot\"\nsecret = \"bot-secret\"\nparticipant_types = {pts}\nhidden_allowed = false\n");
        let unit = |role: &str, kind: &str, key: Option<&str>| {
            let k = key.map(|k| format!("api_key = \"{k}\"\n")).unwrap_or_default();
            format!("[[unit]]\nid = \"u-{role}\"\nkind = \"{kind}\"\norder = 3\nrole = \"{role}\"\ncmd = [\"x\"]\n{k}")
        };
        let data = "[data]\nroot = \"/d\"\n";
        assert!(System::parse(&format!("{MIN}{}{}", acct("[2]"), unit("bot", "process", Some("ox_k_bot")))).is_err(), "정:IMPL-CFG-SYSTEM-FILE bot 유닛은 봇 방 진단 파일을 쓴다 — [data] root 없으면 기동 실패");
        let ok = System::parse(&format!("{MIN}{}{}{data}", acct("[2]"), unit("bot", "process", Some("ox_k_bot")))).expect("정:IMPL-CFG-SYSTEM-FILE bot 유닛 칸 api_key = 봇 계정");
        assert_eq!((ok.bot_keep_days(), ok.keep_days_of(RoomUnit::Bot), ok.keep_days_of(RoomUnit::Rec)), (BOT_KEEP_DAYS_DEFAULT, 30, 30), "정:IMPL-CFG-SYSTEM-FILE [data] bot_keep_days 기본 30");
        assert_eq!(ok.unit_account(RoomUnit::Bot).map(|a| (a.key.as_str(), a.secret.as_str())), Some(("ox_k_bot", "bot-secret")), "정:IMPL-OPS-BOT-UNIT 신원");
        assert!(ok.has_unit(RoomUnit::Bot) && !ok.has_unit(RoomUnit::Rec));
        for (why, text) in [
            ("bot 유닛에 api_key 가 없음", format!("{MIN}{}{}{data}", acct("[2]"), unit("bot", "process", None))),
            ("api_key 가 계정 목록에 없음", format!("{MIN}{}{}{data}", acct("[2]"), unit("bot", "process", Some("ox_k_other")))),
            ("봇 계정에 participant_type 2 가 없음", format!("{MIN}{}{}{data}", acct("[0, 1]"), unit("bot", "process", Some("ox_k_bot")))),
            ("bot 유닛이 process 가 아님", format!("{MIN}{}{}{data}", acct("[2]"), unit("bot", "inproc", Some("ox_k_bot")))),
        ] {
            assert!(System::parse(&text).is_err(), "정:IMPL-CFG-SYSTEM-FILE 봇 계정의 기동 실패 — {why}");
        }
        assert_eq!(RoomUnit::of("bot"), Some(RoomUnit::Bot));
        assert_eq!(RoomUnit::Bot.kinds_path(), BOT_KINDS_PATH);
        assert_eq!(RoomUnit::of("sfu"), None);
    }

    #[test]
    fn rec_unit_needs_data_root_and_process() {
        let rec = "[[hub.auth.api_keys]]\nkey = \"ox_k_rec\"\nsecret = \"s\"\nparticipant_types = [1]\nhidden_allowed = true\n[[unit]]\nid = \"r1\"\nkind = \"process\"\norder = 3\nrole = \"rec\"\ncmd = [\"oxtapd\"]\napi_key = \"ox_k_rec\"\n";
        assert!(System::parse(&format!("{MIN}{rec}")).is_err());
        let s = System::parse(&format!("{MIN}{rec}[data]\nroot = \"/d\"\nfile_base = [\"http://s:1\"]\n")).unwrap();
        assert_eq!((s.data_root(), s.rec_keep_days()), (Some("/d"), 30));
        assert!(s.banner_fields().iter().any(|(k, v)| k == "data.root" && v == "/d"));
        let k = System::parse(&format!("{MIN}{rec}[data]\nroot = \"/d\"\nrec_keep_days = 7\nfile_base = [\"http://s:1\"]\n")).unwrap();
        assert_eq!(k.rec_keep_days(), 7);
        let inproc = rec.replace("kind = \"process\"", "kind = \"inproc\"");
        assert!(System::parse(&format!("{MIN}{inproc}[data]\nroot = \"/d\"\n")).is_err());
        assert!(System::parse(&format!("{MIN}[data]\nroots = \"/d\"\n")).is_err());
        let m = System::parse(MIN).unwrap();
        assert!(m.banner_fields().iter().any(|(k, v)| k == "data.root" && v == "-"));
    }

    #[test]
    fn file_section_boots_and_fails() {
        let chat = "[chat]\ndb = \"memory:\"\n";
        let ok = System::parse(&format!("{MIN}{chat}[file]\ndriver = \"local\"\nbase = \"/mnt/files\"\n")).expect("정:IMPL-CFG-SYSTEM-FILE [file] local");
        let f = ok.file.as_ref().expect("file");
        assert_eq!((f.max_bytes(), f.max_uploads(), f.max_downloads(), f.rec_keep_days()), (104_857_600, 32, 64, 30), "정:IMPL-CFG-SYSTEM-FILE [file] 기본값 — max_bytes 104857600 · max_streams 64 · rec_keep_days 30");
        for k in ["file.driver", "file.base", "file.endpoint", "file.region", "file.max_bytes", "file.max_uploads", "file.max_downloads", "file.listen", "file.rec_keep_days", "data.file_base"] {
            assert!(ok.banner_fields().iter().any(|(n, _)| n == k), "정:RULE-CFG-THREE-PLACES 배너 전량 — {k}");
        }
        assert!(System::parse(&format!("{MIN}{chat}[file]\ndriver = \"s3\"\nbase = \"bucket/p\"\nendpoint = \"http://minio:9000\"\nregion = \"ap-northeast-2\"\n")).is_ok(), "s3 는 endpoint · region 을 읽는다");
        let rec = "[[hub.auth.api_keys]]\nkey = \"ox_k_rec\"\nsecret = \"s\"\nparticipant_types = [1]\nhidden_allowed = true\n[[unit]]\nid = \"r1\"\nkind = \"process\"\norder = 3\nrole = \"rec\"\ncmd = [\"oxtapd\"]\napi_key = \"ox_k_rec\"\n[data]\nroot = \"/d\"\n";
        assert!(System::parse(&format!("{MIN}{rec}{chat}[file]\ndriver = \"local\"\nbase = \"/f\"\n")).is_ok(), "rec 유닛 · file_base 없음 · 이 node 에 [file] — 제 hub 에 올린다");
        for (why, text) in [
            ("[file] 이 있는데 [chat] 이 없음", format!("{MIN}[file]\ndriver = \"local\"\nbase = \"/f\"\n")),
            ("driver 가 local · s3 밖", format!("{MIN}{chat}[file]\ndriver = \"gcs\"\nbase = \"/f\"\n")),
            ("local 인데 base 가 절대 경로가 아님", format!("{MIN}{chat}[file]\ndriver = \"local\"\nbase = \"files\"\n")),
            ("local 인데 endpoint", format!("{MIN}{chat}[file]\ndriver = \"local\"\nbase = \"/f\"\nendpoint = \"http://x\"\n")),
            ("local 인데 region", format!("{MIN}{chat}[file]\ndriver = \"local\"\nbase = \"/f\"\nregion = \"r\"\n")),
            ("max_bytes 0", format!("{MIN}{chat}[file]\ndriver = \"local\"\nbase = \"/f\"\nmax_bytes = 0\n")),
            ("max_uploads 0", format!("{MIN}{chat}[file]\ndriver = \"local\"\nbase = \"/f\"\nmax_uploads = 0\n")),
            ("max_downloads 0", format!("{MIN}{chat}[file]\ndriver = \"local\"\nbase = \"/f\"\nmax_downloads = 0\n")),
            ("listen 이 주소:포트가 아님", format!("{MIN}{chat}[file]\ndriver = \"local\"\nbase = \"/f\"\nlisten = \"11002\"\n")),
            ("listen 이 본 포트와 같음", format!("{MIN}{chat}[file]\ndriver = \"local\"\nbase = \"/f\"\nlisten = \"127.0.0.1:11001\"\n")),
            ("rec_keep_days 0", format!("{MIN}{chat}[file]\ndriver = \"local\"\nbase = \"/f\"\nrec_keep_days = 0\n")),
            ("모르는 키", format!("{MIN}{chat}[file]\ndriver = \"local\"\nbase = \"/f\"\nsize = 1\n")),
            ("rec 유닛 · file_base 없음 · [file] 없음", format!("{MIN}{rec}")),
            ("file_base 가 http(s) 아님", format!("{MIN}{rec}file_base = [\"store-1:11001\"]\n")),
        ] {
            assert!(System::parse(&text).is_err(), "정:IMPL-CFG-SYSTEM-FILE 파일 기능의 기동 실패 — {why}");
        }
    }

    #[test]
    fn subscribe_and_zenoh_gate_boot() {
        let chat = "[chat]\ndb = \"memory:\"\n";
        let acct = |extra: &str| format!("[[hub.auth.api_keys]]\nkey = \"acme\"\nsecret = \"s\"\nhook_allowed = true\n{extra}");
        let ok = System::parse(&format!("{MIN}{}{chat}", acct("subscribe = [\"\", \"com.acme.*\", \"talk\", \"*\"]\n"))).unwrap();
        assert_eq!(ok.ext_subs().keys().collect::<Vec<_>>(), vec!["acme"]);
        assert!(ok.banner_fields().iter().any(|(k, v)| k == "hub.auth.api_keys[0].subscribe" && v == "[\"\",\"com.acme.*\",\"talk\",\"*\"]"));
        assert!(ok.banner_fields().iter().any(|(k, v)| k == "hook.zenoh_listen" && v == "-"));
        for bad in ["a*b", ".*", "x.*.y", "**"] {
            assert!(System::parse(&format!("{MIN}{}{chat}", acct(&format!("subscribe = [\"{bad}\"]\n")))).is_err(), "정:IMPL-CFG-SYSTEM-FILE — 꼴이 틀린 항목 {bad}");
        }
        let no_hook = format!("{MIN}[[hub.auth.api_keys]]\nkey = \"acme\"\nsecret = \"s\"\nsubscribe = [\"\"]\n{chat}");
        assert!(System::parse(&no_hook).is_err(), "정:IMPL-CFG-SYSTEM-FILE — hook_allowed 아닌 계정의 subscribe");
        let slash = format!("{MIN}[[hub.auth.api_keys]]\nkey = \"ac/me\"\nsecret = \"s\"\nhook_allowed = true\nsubscribe = [\"\"]\n{chat}");
        assert!(System::parse(&slash).is_err(), "정:RULE-BUS-KEYSPACE — subscribe 계정 키가 버스 금지 문자를 품음");
        let slash_plain = format!("{MIN}[[hub.auth.api_keys]]\nkey = \"ac/me\"\nsecret = \"s\"\n");
        assert!(System::parse(&slash_plain).is_ok(), "형상 — 구독 없는 계정 키는 보지 않는다");
        assert!(System::parse(&format!("{MIN}{}", acct("subscribe = [\"\"]\n"))).is_err(), "정:IMPL-CFG-SYSTEM-FILE — [chat] 없이 subscribe");
        assert!(System::parse(&format!("{MIN}{}", acct("subscribe = []\n"))).is_ok(), "정:IMPL-CFG-SYSTEM-FILE — 빈 배열은 없는 것과 같다");
        let z = "[hook]\nzenoh_listen = \"tls/0.0.0.0:11301\"\nzenoh_cert = \"c.pem\"\nzenoh_key = \"k.pem\"\nzenoh_ca = \"ca.pem\"\n";
        let zs = System::parse(&format!("{MIN}{z}{chat}")).unwrap();
        assert_eq!(zs.zenoh_listen(), Some("tls/0.0.0.0:11301"));
        assert!(zs.banner_fields().iter().any(|(k, v)| k == "hook.zenoh_ca" && v == "ca.pem"));
        assert!(System::parse(&format!("{MIN}{z}")).is_ok(), "정:IMPL-CFG-SYSTEM-FILE · 정:RULE-HOOK-DIRECT — [chat] 없이 zenoh 입구가 선다(사실 구독 · 현황 · 제어)");
        assert!(System::parse(&format!("{MIN}{}{chat}", z.replace("tls/", "tcp/"))).is_err(), "정:IMPL-CFG-SYSTEM-FILE — tls/ 꼴만");
        assert!(System::parse(&format!("{MIN}{}{chat}", z.replace("zenoh_ca = \"ca.pem\"\n", ""))).is_err(), "정:IMPL-CFG-SYSTEM-FILE — 입구가 있는데 CA 가 없음");
        assert!(System::parse(&format!("{MIN}[hook]\nzenoh_cert = \"c.pem\"\n{chat}")).is_err(), "정:IMPL-CFG-SYSTEM-FILE — 입구 없이 인증서(읽지 않는 키)");
        assert!(System::parse(&format!("{MIN}[hook]\nzenoh_port = 1\n{chat}")).is_err(), "형상 — 모르는 키");
    }

    const SECRET32: &str = "whsec_AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

    fn acct(key: &str, hook: bool, extra: &str) -> String {
        format!("[[hub.auth.api_keys]]\nkey = \"{key}\"\nsecret = \"s\"\nhook_allowed = {hook}\n{extra}")
    }

    fn webhook(url: &str, secret: &str, key: &str) -> String {
        format!("[[hook.webhooks]]\nurl = \"{url}\"\nsecret = \"{secret}\"\nkey = \"{key}\"\n")
    }

    #[test]
    fn facts_field_boot() {
        let ok = System::parse(&format!("{MIN}{}", acct("acme", true, "facts = [\"floor_granted\", \"room_created\"]\n"))).unwrap();
        assert!(ok.hub.auth.api_keys[0].wants_facts(), "정:IMPL-CFG-SYSTEM-FILE — facts 이름 목록");
        assert!(
            ok.banner_fields().iter().any(|(k, v)| k == "hub.auth.api_keys[0].facts" && v == "[\"floor_granted\",\"room_created\"]"),
            "정:IMPL-CFG-SYSTEM-FILE — 배너는 계정마다 facts"
        );
        assert!(System::parse(&format!("{MIN}{}", acct("acme", true, "facts = [\"*\"]\n"))).is_ok(), "정:IMPL-CFG-SYSTEM-FILE — facts \"*\"");
        let chat_star = System::parse(&format!("{MIN}{}[chat]\ndb = \"memory:\"\n", acct("acme", true, "subscribe = [\"*\"]\n"))).unwrap();
        assert!(!chat_star.hub.auth.api_keys[0].wants_facts(), "S-rule-RULE-HOOK-FACTS-SUB-2③ — 채팅 subscribe 의 \"*\" 는 사실을 열지 않는다(따로 둔 칸)");
        for bad in ["room_*", "floor", "ROOM_CREATED", "", "message_sent"] {
            assert!(
                System::parse(&format!("{MIN}{}", acct("acme", true, &format!("facts = [\"{bad}\"]\n")))).is_err(),
                "정:IMPL-CFG-SYSTEM-FILE — 카탈로그에 없는 facts 항목 {bad:?}"
            );
        }
        assert!(System::parse(&format!("{MIN}{}", acct("acme", false, "facts = [\"*\"]\n"))).is_err(), "정:IMPL-CFG-SYSTEM-FILE — hook_allowed 아닌 계정의 facts");
        assert!(System::parse(&format!("{MIN}{}", acct("ac/me", true, "facts = [\"*\"]\n"))).is_err(), "정:RULE-BUS-KEYSPACE — facts 계정 키가 버스 금지 문자를 품음");
        assert!(System::parse(&format!("{MIN}{}", acct("acme", true, "facts = []\n"))).is_ok(), "정:IMPL-CFG-SYSTEM-FILE — 빈 배열은 없는 것과 같다");
        let none = System::parse(MIN).unwrap();
        assert!(none.banner_fields().iter().any(|(k, v)| k == "hook.facts_bundle_max_bytes" && v == "65536"), "정:IMPL-CFG-SYSTEM-FILE — facts_bundle_max_bytes 기본 65536");
        let b = System::parse(&format!("{MIN}[hook]\nfacts_bundle_max_bytes = 1024\n")).unwrap();
        assert_eq!(b.hook.as_ref().map(HookSection::facts_bundle_max_bytes), Some(1024));
    }

    #[test]
    fn values_are_checked_not_only_keys() {
        let unit = |id: &str, kind: &str, role: &str| format!("[[unit]]\nid = \"{id}\"\nkind = \"{kind}\"\norder = 1\nrole = \"{role}\"\ncmd = [\"a\"]\n");
        let bad = [
            ("모르는 role", format!("{MIN}{}", unit("x", "process", "recorder"))),
            ("log 인데 process", format!("{MIN}{}", unit("l", "process", "log"))),
            ("id bus", format!("{MIN}{}", unit("bus", "process", "sfu"))),
            ("send_queue_max_bytes 0", MIN.replace("[bus]", "send_queue_max_bytes = 0\n[bus]")),
            ("계정 key 겹침", format!("{MIN}{}{}", acct("k", false, ""), acct("k", false, ""))),
            ("participant_types 7", format!("{MIN}{}", acct("k", false, "participant_types = [7]\n"))),
            ("process 유닛인데 bus.listen 없음", format!("{}{}", MIN.replace("listen = [\"tcp/127.0.0.1:11201\"]\n", ""), unit("n1", "process", "sfu"))),
        ];
        for (why, text) in bad {
            assert!(System::parse(&text).is_err(), "정:IMPL-CFG-SYSTEM-FILE 값의 기동 실패 — {why}");
        }
        let two_rec = format!("{MIN}{}[data]\nroot = \"/d\"\n{}{}", acct("r", false, "participant_types = [1]\nhidden_allowed = true\n"), unit("r1", "process", "rec").replace("cmd", "api_key = \"r\"\ncmd"), unit("r2", "process", "rec").replace("cmd", "api_key = \"r\"\ncmd"));
        assert!(System::parse(&two_rec).is_err(), "정:IMPL-CFG-SYSTEM-FILE 값의 기동 실패 — rec 유닛 둘");
        let one_sfu = format!("{MIN}{}", unit("n1", "process", "sfu"));
        assert!(System::parse(&one_sfu).is_ok(), "positive control — one sfu unit");
        for (why, second) in [
            ("sfu 유닛 둘", unit("n2", "process", "sfu")),
            ("role 을 안 적은 둘째 유닛(기본 sfu)", unit("n2", "process", "sfu").replace("role = \"sfu\"\n", "")),
            ("process 와 remote", unit("n2", "remote", "sfu").replace("cmd = [\"a\"]\n", "")),
            ("꺼 둔 둘째 유닛", format!("{}enabled = false\n", unit("n2", "process", "sfu"))),
        ] {
            let e = System::parse(&format!("{one_sfu}{second}")).err().map(|e| e.to_string()).unwrap_or_default();
            assert!(e.contains("role = sfu 유닛이 둘 이상"), "S-sym-IMPL-CFG-SYSTEM-FILE-1① {why}: {e:?}");
        }
        let one_log = format!("{MIN}{}", unit("l1", "inproc", "log"));
        assert!(System::parse(&one_log).is_ok(), "positive control — one log unit");
        let e = System::parse(&format!("{one_log}{}", unit("l2", "inproc", "log"))).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(e.contains("role = log 유닛이 둘 이상"), "S-sym-IMPL-CFG-SYSTEM-FILE-1② log 유닛 둘(정:RULE-OPS-LOGGER 한 node 에 하나): {e:?}");
        assert!(System::parse(&format!("{MIN}{}", unit("l", "inproc", "log").replace("cmd = [\"a\"]\n", ""))).is_ok(), "positive control — log inproc");
        assert!(System::parse(&format!("{MIN}{}", acct("k", false, "participant_types = [0, 1, 2]\n"))).is_ok(), "positive control — known participant types");
        assert!(System::parse(&MIN.replace("listen = [\"tcp/127.0.0.1:11201\"]\n", "")).is_ok(), "no child unit — bus.listen may be empty");
    }

    #[test]
    fn webhook_boot() {
        let base = acct("acme", true, "facts = [\"*\"]\n");
        let ok = System::parse(&format!("{MIN}{base}[hook]\n{}", webhook("https://h.example/in", SECRET32, "acme"))).unwrap();
        let hk = ok.hook.as_ref().unwrap();
        assert_eq!(hk.webhook_of("acme").map(|w| w.url.as_str()), Some("https://h.example/in"), "정:IMPL-CFG-SYSTEM-FILE — webhook 은 key 로 계정에 묶인다");
        assert!(ok.banner_fields().iter().any(|(k, v)| k == "hook.webhooks[0].key" && v == "acme"), "정:IMPL-CFG-SYSTEM-FILE — 배너는 webhook 마다 key");
        assert!(ok.banner_fields().iter().any(|(k, v)| k == "hook.webhooks[0].secret" && v == "***"));
        assert_eq!(webhook_secret_key(SECRET32).map(|k| k.len()), Ok(32), "정:RULE-HOOK-WEBHOOK 서명 — HMAC 키는 whsec_ 뒤를 base64 로 푼 바이트");
        assert!(System::parse(&format!("{MIN}{base}[hook]\n{}", webhook("http://h:8080/in", SECRET32, "acme"))).is_ok(), "정:IMPL-CFG-SYSTEM-FILE — http 도 받는다");
        let w24 = "whsec_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
        let w64 = "whsec_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA==";
        for s in [w24, w64] {
            assert!(System::parse(&format!("{MIN}{base}[hook]\n{}", webhook("https://h/in", s, "acme"))).is_ok(), "정:IMPL-CFG-SYSTEM-FILE — 풀린 바이트 24 · 64 는 안쪽");
        }
        let bad_secret = [
            ("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=", "whsec_ 없음"),
            ("whsec_@@@", "base64 아님"),
            ("whsec_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=", "23 바이트"),
            ("whsec_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=", "65 바이트"),
            ("whsec_", "빈 값"),
        ];
        for (s, why) in bad_secret {
            assert!(System::parse(&format!("{MIN}{base}[hook]\n{}", webhook("https://h/in", s, "acme"))).is_err(), "정:IMPL-CFG-SYSTEM-FILE — webhook secret {why}");
        }
        for u in ["ftp://h/in", "h/in", "https://", ""] {
            assert!(System::parse(&format!("{MIN}{base}[hook]\n{}", webhook(u, SECRET32, "acme"))).is_err(), "정:IMPL-CFG-SYSTEM-FILE — webhook url {u:?}");
        }
        assert!(System::parse(&format!("{MIN}{base}[hook]\n{}", webhook("https://h/in", SECRET32, "nobody"))).is_err(), "정:IMPL-CFG-SYSTEM-FILE — 계정 목록에 없는 key");
        let plain = acct("acme", false, "");
        assert!(System::parse(&format!("{MIN}{plain}[hook]\n{}", webhook("https://h/in", SECRET32, "acme"))).is_err(), "정:IMPL-CFG-SYSTEM-FILE — hook_allowed 아닌 계정의 webhook");
        let factless = acct("acme", true, "");
        assert!(System::parse(&format!("{MIN}{factless}[hook]\n{}", webhook("https://h/in", SECRET32, "acme"))).is_err(), "정:IMPL-CFG-SYSTEM-FILE — facts 없는 계정의 webhook(받을 사실이 없다)");
        let two = format!("{MIN}{base}[hook]\n{}{}", webhook("https://a/in", SECRET32, "acme"), webhook("https://b/in", SECRET32, "acme"));
        assert!(System::parse(&two).is_err(), "정:IMPL-CFG-SYSTEM-FILE — 한 계정에 webhook 둘");
        let nokey = format!("{MIN}{base}[hook]\n[[hook.webhooks]]\nurl = \"https://h/in\"\nsecret = \"{SECRET32}\"\n");
        assert!(System::parse(&nokey).is_err(), "정:IMPL-CFG-SYSTEM-FILE — webhook key 없음");
    }
}
