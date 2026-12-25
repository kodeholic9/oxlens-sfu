// author: kodeholic (powered by Claude)
// ★생성 파일 — context/spec/policy/keys.ts 가 정본(gen/policy.mts). 정책 파일(policy.toml) — hub · sfud 공통. 모르는 키 · 범위 밖 · 교차 규칙 위반은 기동 실패.
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyError(pub String);
impl std::fmt::Display for PolicyError { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "policy: {}", self.0) } }
impl std::error::Error for PolicyError {}
fn bad<T>(msg: impl Into<String>) -> Result<T, PolicyError> { Err(PolicyError(msg.into())) }

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Policy {
    pub logging: Logging,
    pub media: Media,
    pub floor: Floor,
    pub hub: Hub,
    pub quota: Quota,
    pub hook: Hook,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoggingLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Logging {
    pub level: LoggingLevel,
    pub rotate_max_bytes: u64,
    pub retention_days: u16,
    pub line_max_bytes: u16,
    pub queue_max_lines: u32,
    pub spool_max_bytes: u64,
    pub socket_rcvbuf_bytes: u32,
    pub history_max_lines: u32,
    pub history_window_secs: u32,
    pub stat_interval_ms: u32,
}
impl Default for Logging {
    fn default() -> Self {
        Self {
            level: LoggingLevel::Info,
            rotate_max_bytes: 268_435_456,
            retention_days: 14,
            line_max_bytes: 1_024,
            queue_max_lines: 8_192,
            spool_max_bytes: 67_108_864,
            socket_rcvbuf_bytes: 4_194_304,
            history_max_lines: 5_000,
            history_window_secs: 3_600,
            stat_interval_ms: 5_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaBwemode {
    Twcc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaAutolayer {
    Off,
    V1,
    V2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaLayerstrategy {
    All_points,
    Lowest_temporal,
    Halve_wait,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaAudiored {
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaAudioredbare {
    Opus,
    Red,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Media {
    pub bwe_mode: MediaBwemode,
    pub slot_mid_reserve: u16,
    pub auto_layer: MediaAutolayer,
    pub layer_strategy: MediaLayerstrategy,
    pub max_bitrate_bps: u32,
    pub ingress_remb_max_bps: u32,
    pub pli_throttle_high_ms: u32,
    pub pli_throttle_low_ms: u32,
    pub pli_reopen_margin_ms: u32,
    pub audio_red: MediaAudiored,
    pub audio_red_bare: MediaAudioredbare,
    pub rtcp_rr_ms: u32,
    pub rtcp_remb_ms: u32,
    pub rtcp_idle_periods: u16,
    pub rtcp_idle_rr_ms: u32,
    pub stun_interval_ms: u32,
    pub stun_idle_interval_ms: u32,
}
impl Default for Media {
    fn default() -> Self {
        Self {
            bwe_mode: MediaBwemode::Twcc,
            slot_mid_reserve: 40,
            auto_layer: MediaAutolayer::Off,
            layer_strategy: MediaLayerstrategy::Lowest_temporal,
            max_bitrate_bps: 2_500_000,
            ingress_remb_max_bps: 5_000_000,
            pli_throttle_high_ms: 1_000,
            pli_throttle_low_ms: 500,
            pli_reopen_margin_ms: 100,
            audio_red: MediaAudiored::On,
            audio_red_bare: MediaAudioredbare::Opus,
            rtcp_rr_ms: 1_000,
            rtcp_remb_ms: 1_000,
            rtcp_idle_periods: 8,
            rtcp_idle_rr_ms: 5_000,
            stun_interval_ms: 2_500,
            stun_idle_interval_ms: 10_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Floor {
    pub queue_max: u8,
    pub t2_stop_talking_secs: u16,
    pub talk_min_ms: u16,
}
impl Default for Floor {
    fn default() -> Self {
        Self {
            queue_max: 10,
            t2_stop_talking_secs: 30,
            talk_min_ms: 500,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Hub {
    pub token_ttl_secs: u32,
    pub heartbeat_interval_ms: u32,
    pub heartbeat_timeout_ms: u32,
    pub resume_window_ms: u32,
    pub ws_flow_window: u8,
    pub room_unused_ttl_secs: u32,
    pub room_departure_ttl_secs: u32,
    pub room_bot_idle_ttl_secs: u32,
    pub room_default_capacity: u32,
    pub metadata_max_bytes: u32,
    pub join_admit_per_sec: u32,
    pub join_retry_after_ms: u32,
    pub allowed_origins: Vec<String>,
}
impl Default for Hub {
    fn default() -> Self {
        Self {
            token_ttl_secs: 3_600,
            heartbeat_interval_ms: 10_000,
            heartbeat_timeout_ms: 30_000,
            resume_window_ms: 60_000,
            ws_flow_window: 8,
            room_unused_ttl_secs: 0,
            room_departure_ttl_secs: 0,
            room_bot_idle_ttl_secs: 600,
            room_default_capacity: 1_000,
            metadata_max_bytes: 2_048,
            join_admit_per_sec: 0,
            join_retry_after_ms: 5_000,
            allowed_origins: vec!["*".to_string()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Quota {
    pub max_sessions: u32,
    pub max_rooms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Hook {
    pub retry_backoff_ms: Vec<u32>,
    pub retry_max: u8,
    pub queue_max: u32,
    pub webhook_timeout_ms: u32,
    pub ext_window: u16,
    pub ext_reply_timeout_ms: u32,
    pub ext_timeout_close: u8,
    pub ext_max_tries: u16,
    pub ext_sweep_secs: u32,
}
impl Default for Hook {
    fn default() -> Self {
        Self {
            retry_backoff_ms: vec![1000, 2000, 4000, 8000, 16000],
            retry_max: 5,
            queue_max: 10_000,
            webhook_timeout_ms: 15_000,
            ext_window: 8,
            ext_reply_timeout_ms: 10_000,
            ext_timeout_close: 3,
            ext_max_tries: 10,
            ext_sweep_secs: 30,
        }
    }
}

impl Policy {
    pub fn parse(text: &str) -> Result<Policy, PolicyError> {
        let p: Policy = toml::from_str(text).map_err(|e| PolicyError(e.to_string()))?;
        p.validate()?;
        Ok(p)
    }
    pub fn validate(&self) -> Result<(), PolicyError> {
        if self.hub.token_ttl_secs < 60 { return bad(format!("hub.token_ttl_secs {} 는 60 미만", self.hub.token_ttl_secs)); }
        if !(1000..=60000).contains(&self.hub.heartbeat_interval_ms) { return bad(format!("hub.heartbeat_interval_ms {} 는 1000~60000 밖", self.hub.heartbeat_interval_ms)); }
        if self.hub.heartbeat_timeout_ms < 2000 { return bad(format!("hub.heartbeat_timeout_ms {} 는 2000 미만", self.hub.heartbeat_timeout_ms)); }
        if self.hub.resume_window_ms < 52000 { return bad(format!("hub.resume_window_ms {} 는 52000 미만", self.hub.resume_window_ms)); }
        if !(1..=10).contains(&self.hub.ws_flow_window) { return bad(format!("hub.ws_flow_window {} 는 1~10 밖", self.hub.ws_flow_window)); }
        if !(1..=1000).contains(&self.hub.room_default_capacity) { return bad(format!("hub.room_default_capacity {} 는 1~1000 밖", self.hub.room_default_capacity)); }
        if self.hub.metadata_max_bytes < 256 { return bad(format!("hub.metadata_max_bytes {} 는 256 미만", self.hub.metadata_max_bytes)); }
        if self.hub.join_retry_after_ms < 100 { return bad(format!("hub.join_retry_after_ms {} 는 100 미만", self.hub.join_retry_after_ms)); }
        if self.logging.rotate_max_bytes < 1048576 { return bad(format!("logging.rotate_max_bytes {} 는 1048576 미만", self.logging.rotate_max_bytes)); }
        if !(256..=2047).contains(&self.logging.line_max_bytes) { return bad(format!("logging.line_max_bytes {} 는 256~2047 밖", self.logging.line_max_bytes)); }
        if self.logging.queue_max_lines < 256 { return bad(format!("logging.queue_max_lines {} 는 256 미만", self.logging.queue_max_lines)); }
        if self.logging.spool_max_bytes < 1048576 { return bad(format!("logging.spool_max_bytes {} 는 1048576 미만", self.logging.spool_max_bytes)); }
        if self.logging.socket_rcvbuf_bytes < 65536 { return bad(format!("logging.socket_rcvbuf_bytes {} 는 65536 미만", self.logging.socket_rcvbuf_bytes)); }
        if self.logging.history_max_lines < 100 { return bad(format!("logging.history_max_lines {} 는 100 미만", self.logging.history_max_lines)); }
        if self.logging.history_window_secs < 60 { return bad(format!("logging.history_window_secs {} 는 60 미만", self.logging.history_window_secs)); }
        if !(200..=60000).contains(&self.logging.stat_interval_ms) { return bad(format!("logging.stat_interval_ms {} 는 200~60000 밖", self.logging.stat_interval_ms)); }
        if !(0..=128).contains(&self.media.slot_mid_reserve) { return bad(format!("media.slot_mid_reserve {} 는 0~128 밖", self.media.slot_mid_reserve)); }
        if !(100000..=5000000).contains(&self.media.max_bitrate_bps) { return bad(format!("media.max_bitrate_bps {} 는 100000~5000000 밖", self.media.max_bitrate_bps)); }
        if !(100000..=5000000).contains(&self.media.ingress_remb_max_bps) { return bad(format!("media.ingress_remb_max_bps {} 는 100000~5000000 밖", self.media.ingress_remb_max_bps)); }
        if !(300..=10000).contains(&self.media.pli_throttle_high_ms) { return bad(format!("media.pli_throttle_high_ms {} 는 300~10000 밖", self.media.pli_throttle_high_ms)); }
        if !(300..=10000).contains(&self.media.pli_throttle_low_ms) { return bad(format!("media.pli_throttle_low_ms {} 는 300~10000 밖", self.media.pli_throttle_low_ms)); }
        if !(0..=1000).contains(&self.media.pli_reopen_margin_ms) { return bad(format!("media.pli_reopen_margin_ms {} 는 0~1000 밖", self.media.pli_reopen_margin_ms)); }
        if !(200..=10000).contains(&self.media.rtcp_rr_ms) { return bad(format!("media.rtcp_rr_ms {} 는 200~10000 밖", self.media.rtcp_rr_ms)); }
        if !(200..=10000).contains(&self.media.rtcp_remb_ms) { return bad(format!("media.rtcp_remb_ms {} 는 200~10000 밖", self.media.rtcp_remb_ms)); }
        if !(0..=600).contains(&self.media.rtcp_idle_periods) { return bad(format!("media.rtcp_idle_periods {} 는 0~600 밖", self.media.rtcp_idle_periods)); }
        if !(0..=60000).contains(&self.media.rtcp_idle_rr_ms) { return bad(format!("media.rtcp_idle_rr_ms {} 는 0~60000 밖", self.media.rtcp_idle_rr_ms)); }
        if !(500..=10000).contains(&self.media.stun_interval_ms) { return bad(format!("media.stun_interval_ms {} 는 500~10000 밖", self.media.stun_interval_ms)); }
        if !(1000..=14000).contains(&self.media.stun_idle_interval_ms) { return bad(format!("media.stun_idle_interval_ms {} 는 1000~14000 밖", self.media.stun_idle_interval_ms)); }
        if !(1..=253).contains(&self.floor.queue_max) { return bad(format!("floor.queue_max {} 는 1~253 밖", self.floor.queue_max)); }
        if !(5..=600).contains(&self.floor.t2_stop_talking_secs) { return bad(format!("floor.t2_stop_talking_secs {} 는 5~600 밖", self.floor.t2_stop_talking_secs)); }
        if !(0..=10000).contains(&self.floor.talk_min_ms) { return bad(format!("floor.talk_min_ms {} 는 0~10000 밖", self.floor.talk_min_ms)); }
        if self.hook.queue_max < 1 { return bad(format!("hook.queue_max {} 는 1 미만", self.hook.queue_max)); }
        if self.hook.webhook_timeout_ms < 1 { return bad(format!("hook.webhook_timeout_ms {} 는 1 미만", self.hook.webhook_timeout_ms)); }
        if self.hook.ext_window < 1 { return bad(format!("hook.ext_window {} 는 1 미만", self.hook.ext_window)); }
        if self.hook.ext_reply_timeout_ms < 1 { return bad(format!("hook.ext_reply_timeout_ms {} 는 1 미만", self.hook.ext_reply_timeout_ms)); }
        if self.hook.ext_timeout_close < 1 { return bad(format!("hook.ext_timeout_close {} 는 1 미만", self.hook.ext_timeout_close)); }
        if self.hook.ext_max_tries < 1 { return bad(format!("hook.ext_max_tries {} 는 1 미만", self.hook.ext_max_tries)); }
        if self.hook.ext_sweep_secs < 1 { return bad(format!("hook.ext_sweep_secs {} 는 1 미만", self.hook.ext_sweep_secs)); }
        if self.hub.heartbeat_timeout_ms < 2 * self.hub.heartbeat_interval_ms { return bad("hb-timeout: hub.heartbeat_timeout_ms ≥ 2 × hub.heartbeat_interval_ms".to_string()); }
        if self.hub.resume_window_ms < 52_000 { return bad("resume-window: hub.resume_window_ms ≥ 52,000 — 연:RULE-SES-BACKOFF-LADDER 백오프 합계(44~52초)보다 길어야 정상 재접속이 세션을 잃지 않는다".to_string()); }
        if self.media.stun_idle_interval_ms < self.media.stun_interval_ms { return bad("stun-idle-ge-active: media.stun_idle_interval_ms ≥ media.stun_interval_ms — 대기 주기가 활동 주기보다 짧으면 대기에 무선을 더 깨운다".to_string()); }
        if self.media.auto_layer == MediaAutolayer::V2 && self.media.bwe_mode != MediaBwemode::Twcc { return bad("v2-twcc: media.auto_layer = v2 면 media.bwe_mode = twcc(정:RULE-SIM-TICK v2 = TWCC send-side)".to_string()); }
        if self.media.ingress_remb_max_bps < 2_260_000 { return bad("bitrate-layers: media.ingress_remb_max_bps ≥ 2,260,000 — 카메라 시뮬캐스트 층 비트레이트 합(SDK 기본값 simulcastLayers l 160,000 + m 450,000 + h 1,650,000). 작으면 Ingress REMB 가 업링크를 그 아래로 묶어 h 층이 서지 않는다 — transport-cc 를 협상하지 않은 발행자 몫(협상한 전송로엔 REMB 가 없다 · 20261205)(20261028 결재 · 층 셋 202611/20261122a S4 · 20261123 REMB 상한이 이 키로 갈라져 옮김 — media.max_bitrate_bps 는 인코딩마다의 상한이라 층 합과 견줄 값이 아니다)".to_string()); }
        if self.media.ingress_remb_max_bps < self.media.max_bitrate_bps { return bad("remb-ge-encoder: media.ingress_remb_max_bps ≥ media.max_bitrate_bps — REMB 상한이 클라 인코더 상한보다 작으면 인코더에 준 상한을 업링크가 못 낸다(20261123)".to_string()); }
        if self.hook.retry_max as usize > self.hook.retry_backoff_ms.len() { return bad("hook-retry: hook.retry_max ≤ hook.retry_backoff_ms 길이 — 넘으면 마지막 칸을 반복할지가 안 정해졌다".to_string()); }
        Ok(())
    }
}
