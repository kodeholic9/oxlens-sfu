// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:RULE-CFG-THREE-PLACES · 정책:logging · 정책:media · 정책:floor · 정책:hub · 정책:quota · 정책:hook · model: claude-opus-5-5
//! 정책 파일 — hub · sfud 공통. 키 · 기본값 · 범위 · 교차 규칙은 정책서 생성본(`policy/out/policy.rs`) 그대로 · 모르는 키 · 범위 밖은 기동 실패.

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyError(pub String);
impl std::fmt::Display for PolicyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "policy: {}", self.0)
    }
}
impl std::error::Error for PolicyError {}
fn bad<T>(msg: impl Into<String>) -> Result<T, PolicyError> {
    Err(PolicyError(msg.into()))
}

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

impl LoggingLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            LoggingLevel::Trace => "trace",
            LoggingLevel::Debug => "debug",
            LoggingLevel::Info => "info",
            LoggingLevel::Warn => "warn",
            LoggingLevel::Error => "error",
        }
    }

    pub fn parse(s: &str) -> Option<LoggingLevel> {
        match s {
            "trace" => Some(LoggingLevel::Trace),
            "debug" => Some(LoggingLevel::Debug),
            "info" => Some(LoggingLevel::Info),
            "warn" => Some(LoggingLevel::Warn),
            "error" => Some(LoggingLevel::Error),
            _ => None,
        }
    }

    pub fn rank(self) -> u8 {
        match self {
            LoggingLevel::Trace => 0,
            LoggingLevel::Debug => 1,
            LoggingLevel::Info => 2,
            LoggingLevel::Warn => 3,
            LoggingLevel::Error => 4,
        }
    }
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
pub enum MediaAudiored {
    On,
    Off,
}

impl MediaAudiored {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaAudiored::On => "on",
            MediaAudiored::Off => "off",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaAudioredbare {
    Opus,
    Red,
}

impl MediaAudioredbare {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaAudioredbare::Opus => "opus",
            MediaAudioredbare::Red => "red",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaAutolayer {
    Off,
    V1,
    V2,
}

impl MediaAutolayer {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaAutolayer::Off => "off",
            MediaAutolayer::V1 => "v1",
            MediaAutolayer::V2 => "v2",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaLayerStrategy {
    AllPoints,
    LowestTemporal,
    HalveWait,
}

impl MediaLayerStrategy {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaLayerStrategy::AllPoints => "all_points",
            MediaLayerStrategy::LowestTemporal => "lowest_temporal",
            MediaLayerStrategy::HalveWait => "halve_wait",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Media {
    pub bwe_mode: MediaBwemode,
    pub slot_mid_reserve: u16,
    pub auto_layer: MediaAutolayer,
    pub layer_strategy: MediaLayerStrategy,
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
            layer_strategy: MediaLayerStrategy::LowestTemporal,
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
        Self { queue_max: 10, t2_stop_talking_secs: 30, talk_min_ms: 500 }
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

    pub fn load(path: &std::path::Path) -> Result<Policy, PolicyError> {
        let text = std::fs::read_to_string(path).map_err(|e| PolicyError(format!("{}: {e}", path.display())))?;
        Policy::parse(&text)
    }

    pub fn validate(&self) -> Result<(), PolicyError> {
        if self.hub.token_ttl_secs < 60 {
            return bad(format!("hub.token_ttl_secs {} 는 60 미만", self.hub.token_ttl_secs));
        }
        if !(1000..=60000).contains(&self.hub.heartbeat_interval_ms) {
            return bad(format!("hub.heartbeat_interval_ms {} 는 1000~60000 밖", self.hub.heartbeat_interval_ms));
        }
        if self.hub.heartbeat_timeout_ms < 2000 {
            return bad(format!("hub.heartbeat_timeout_ms {} 는 2000 미만", self.hub.heartbeat_timeout_ms));
        }
        if self.hub.resume_window_ms < 52000 {
            return bad(format!("hub.resume_window_ms {} 는 52000 미만", self.hub.resume_window_ms));
        }
        if !(1..=10).contains(&self.hub.ws_flow_window) {
            return bad(format!("hub.ws_flow_window {} 는 1~10 밖", self.hub.ws_flow_window));
        }
        if !(1..=1000).contains(&self.hub.room_default_capacity) {
            return bad(format!("hub.room_default_capacity {} 는 1~1000 밖", self.hub.room_default_capacity));
        }
        if self.hub.metadata_max_bytes < 256 {
            return bad(format!("hub.metadata_max_bytes {} 는 256 미만", self.hub.metadata_max_bytes));
        }
        if self.hub.join_retry_after_ms < 100 {
            return bad(format!("hub.join_retry_after_ms {} 는 100 미만", self.hub.join_retry_after_ms));
        }
        if self.logging.rotate_max_bytes < 1048576 {
            return bad(format!("logging.rotate_max_bytes {} 는 1048576 미만", self.logging.rotate_max_bytes));
        }
        if !(256..=2047).contains(&self.logging.line_max_bytes) {
            return bad(format!("logging.line_max_bytes {} 는 256~2047 밖", self.logging.line_max_bytes));
        }
        if self.logging.queue_max_lines < 256 {
            return bad(format!("logging.queue_max_lines {} 는 256 미만", self.logging.queue_max_lines));
        }
        if self.logging.spool_max_bytes < 1048576 {
            return bad(format!("logging.spool_max_bytes {} 는 1048576 미만", self.logging.spool_max_bytes));
        }
        if self.logging.socket_rcvbuf_bytes < 65536 {
            return bad(format!("logging.socket_rcvbuf_bytes {} 는 65536 미만", self.logging.socket_rcvbuf_bytes));
        }
        if self.logging.history_max_lines < 100 {
            return bad(format!("logging.history_max_lines {} 는 100 미만", self.logging.history_max_lines));
        }
        if self.logging.history_window_secs < 60 {
            return bad(format!("logging.history_window_secs {} 는 60 미만", self.logging.history_window_secs));
        }
        if !(200..=60000).contains(&self.logging.stat_interval_ms) {
            return bad(format!("logging.stat_interval_ms {} 는 200~60000 밖", self.logging.stat_interval_ms));
        }
        if self.media.slot_mid_reserve > 128 {
            return bad(format!("media.slot_mid_reserve {} 는 0~128 밖", self.media.slot_mid_reserve));
        }
        if !(100000..=5000000).contains(&self.media.max_bitrate_bps) {
            return bad(format!("media.max_bitrate_bps {} 는 100000~5000000 밖", self.media.max_bitrate_bps));
        }
        if !(100000..=5000000).contains(&self.media.ingress_remb_max_bps) {
            return bad(format!("media.ingress_remb_max_bps {} 는 100000~5000000 밖", self.media.ingress_remb_max_bps));
        }
        if !(300..=10000).contains(&self.media.pli_throttle_high_ms) {
            return bad(format!("media.pli_throttle_high_ms {} 는 300~10000 밖", self.media.pli_throttle_high_ms));
        }
        if !(300..=10000).contains(&self.media.pli_throttle_low_ms) {
            return bad(format!("media.pli_throttle_low_ms {} 는 300~10000 밖", self.media.pli_throttle_low_ms));
        }
        if self.media.pli_reopen_margin_ms > 1000 {
            return bad(format!("media.pli_reopen_margin_ms {} 는 0~1000 밖", self.media.pli_reopen_margin_ms));
        }
        if !(200..=10000).contains(&self.media.rtcp_rr_ms) {
            return bad(format!("media.rtcp_rr_ms {} 는 200~10000 밖", self.media.rtcp_rr_ms));
        }
        if !(200..=10000).contains(&self.media.rtcp_remb_ms) {
            return bad(format!("media.rtcp_remb_ms {} 는 200~10000 밖", self.media.rtcp_remb_ms));
        }
        if self.media.rtcp_idle_periods > 600 {
            return bad(format!("media.rtcp_idle_periods {} 는 0~600 밖", self.media.rtcp_idle_periods));
        }
        if self.media.rtcp_idle_rr_ms > 60000 {
            return bad(format!("media.rtcp_idle_rr_ms {} 는 0~60000 밖", self.media.rtcp_idle_rr_ms));
        }
        if !(500..=10000).contains(&self.media.stun_interval_ms) {
            return bad(format!("media.stun_interval_ms {} 는 500~10000 밖", self.media.stun_interval_ms));
        }
        if !(1000..=14000).contains(&self.media.stun_idle_interval_ms) {
            return bad(format!("media.stun_idle_interval_ms {} 는 1000~14000 밖", self.media.stun_idle_interval_ms));
        }
        if !(1..=253).contains(&self.floor.queue_max) {
            return bad(format!("floor.queue_max {} 는 1~253 밖", self.floor.queue_max));
        }
        if !(5..=600).contains(&self.floor.t2_stop_talking_secs) {
            return bad(format!("floor.t2_stop_talking_secs {} 는 5~600 밖", self.floor.t2_stop_talking_secs));
        }
        if self.floor.talk_min_ms > 10_000 {
            return bad(format!("floor.talk_min_ms {} 는 0~10000 밖", self.floor.talk_min_ms));
        }
        if self.hook.queue_max < 1 {
            return bad(format!("hook.queue_max {} 는 1 미만", self.hook.queue_max));
        }
        if self.hook.webhook_timeout_ms < 1 {
            return bad(format!("hook.webhook_timeout_ms {} 는 1 미만", self.hook.webhook_timeout_ms));
        }
        if self.hook.ext_window < 1 {
            return bad(format!("hook.ext_window {} 는 1 미만", self.hook.ext_window));
        }
        if self.hook.ext_reply_timeout_ms < 1 {
            return bad(format!("hook.ext_reply_timeout_ms {} 는 1 미만", self.hook.ext_reply_timeout_ms));
        }
        if self.hook.ext_timeout_close < 1 {
            return bad(format!("hook.ext_timeout_close {} 는 1 미만", self.hook.ext_timeout_close));
        }
        if self.hook.ext_max_tries < 1 {
            return bad(format!("hook.ext_max_tries {} 는 1 미만", self.hook.ext_max_tries));
        }
        if self.hook.ext_sweep_secs < 1 {
            return bad(format!("hook.ext_sweep_secs {} 는 1 미만", self.hook.ext_sweep_secs));
        }
        if self.hub.heartbeat_timeout_ms < 2 * self.hub.heartbeat_interval_ms {
            return bad("hb-timeout: hub.heartbeat_timeout_ms ≥ 2 × hub.heartbeat_interval_ms");
        }
        if self.media.auto_layer == MediaAutolayer::V2 && self.media.bwe_mode != MediaBwemode::Twcc {
            return bad("v2-twcc: media.auto_layer = v2 면 media.bwe_mode = twcc");
        }
        if self.media.ingress_remb_max_bps < 2_260_000 {
            return bad("bitrate-layers: media.ingress_remb_max_bps ≥ 2,260,000");
        }
        if self.media.ingress_remb_max_bps < self.media.max_bitrate_bps {
            return bad("remb-ge-encoder: media.ingress_remb_max_bps ≥ media.max_bitrate_bps");
        }
        if self.media.stun_idle_interval_ms < self.media.stun_interval_ms {
            return bad("stun-idle-ge-active: media.stun_idle_interval_ms ≥ media.stun_interval_ms");
        }
        if self.hook.retry_max as usize > self.hook.retry_backoff_ms.len() {
            return bad("hook-retry: hook.retry_max ≤ hook.retry_backoff_ms 길이");
        }
        Ok(())
    }

    pub fn banner_fields_sfu(&self) -> Vec<(String, String)> {
        let h = &self.hub;
        let mut v = vec![
            ("hub.room_unused_ttl_secs".to_string(), h.room_unused_ttl_secs.to_string()),
            ("hub.room_departure_ttl_secs".to_string(), h.room_departure_ttl_secs.to_string()),
            ("hub.room_bot_idle_ttl_secs".to_string(), h.room_bot_idle_ttl_secs.to_string()),
            ("hub.room_default_capacity".to_string(), h.room_default_capacity.to_string()),
        ];
        v.extend(self.logging_fields());
        v.extend(self.media_fields());
        v.push(("floor.queue_max".into(), self.floor.queue_max.to_string()));
        v.push(("floor.t2_stop_talking_secs".into(), self.floor.t2_stop_talking_secs.to_string()));
        v.push(("floor.talk_min_ms".into(), self.floor.talk_min_ms.to_string()));
        v
    }

    pub fn banner_fields_unit(&self) -> Vec<(String, String)> {
        self.logging_fields()
    }

    pub fn banner_fields_hub(&self) -> Vec<(String, String)> {
        let mut v = self.logging_fields();
        let h = &self.hub;
        for (k, x) in [
            ("hub.token_ttl_secs", h.token_ttl_secs.to_string()),
            ("hub.heartbeat_interval_ms", h.heartbeat_interval_ms.to_string()),
            ("hub.heartbeat_timeout_ms", h.heartbeat_timeout_ms.to_string()),
            ("hub.resume_window_ms", h.resume_window_ms.to_string()),
            ("hub.ws_flow_window", h.ws_flow_window.to_string()),
            ("hub.room_unused_ttl_secs", h.room_unused_ttl_secs.to_string()),
            ("hub.room_departure_ttl_secs", h.room_departure_ttl_secs.to_string()),
            ("hub.room_default_capacity", h.room_default_capacity.to_string()),
            ("hub.metadata_max_bytes", h.metadata_max_bytes.to_string()),
            ("hub.join_admit_per_sec", h.join_admit_per_sec.to_string()),
            ("hub.join_retry_after_ms", h.join_retry_after_ms.to_string()),
            ("hub.allowed_origins", h.allowed_origins.join(",")),
            ("quota.max_sessions", self.quota.max_sessions.to_string()),
            ("quota.max_rooms", self.quota.max_rooms.to_string()),
            (
                "hook.retry_backoff_ms",
                self.hook.retry_backoff_ms.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","),
            ),
            ("hook.retry_max", self.hook.retry_max.to_string()),
            ("hook.queue_max", self.hook.queue_max.to_string()),
            ("hook.webhook_timeout_ms", self.hook.webhook_timeout_ms.to_string()),
            ("hook.ext_window", self.hook.ext_window.to_string()),
            ("hook.ext_reply_timeout_ms", self.hook.ext_reply_timeout_ms.to_string()),
            ("hook.ext_timeout_close", self.hook.ext_timeout_close.to_string()),
            ("hook.ext_max_tries", self.hook.ext_max_tries.to_string()),
            ("hook.ext_sweep_secs", self.hook.ext_sweep_secs.to_string()),
        ] {
            v.push((k.to_string(), x));
        }
        v
    }

    fn logging_fields(&self) -> Vec<(String, String)> {
        let l = &self.logging;
        vec![
            ("logging.level".into(), l.level.as_str().into()),
            ("logging.rotate_max_bytes".into(), l.rotate_max_bytes.to_string()),
            ("logging.retention_days".into(), l.retention_days.to_string()),
            ("logging.line_max_bytes".into(), l.line_max_bytes.to_string()),
            ("logging.queue_max_lines".into(), l.queue_max_lines.to_string()),
            ("logging.spool_max_bytes".into(), l.spool_max_bytes.to_string()),
            ("logging.socket_rcvbuf_bytes".into(), l.socket_rcvbuf_bytes.to_string()),
            ("logging.history_max_lines".into(), l.history_max_lines.to_string()),
            ("logging.history_window_secs".into(), l.history_window_secs.to_string()),
            ("logging.stat_interval_ms".into(), l.stat_interval_ms.to_string()),
        ]
    }

    fn media_fields(&self) -> Vec<(String, String)> {
        let m = &self.media;
        vec![
            ("media.bwe_mode".into(), "twcc".into()),
            ("media.slot_mid_reserve".into(), m.slot_mid_reserve.to_string()),
            ("media.auto_layer".into(), m.auto_layer.as_str().into()),
            ("media.layer_strategy".into(), m.layer_strategy.as_str().into()),
            ("media.max_bitrate_bps".into(), m.max_bitrate_bps.to_string()),
            ("media.ingress_remb_max_bps".into(), m.ingress_remb_max_bps.to_string()),
            ("media.pli_throttle_high_ms".into(), m.pli_throttle_high_ms.to_string()),
            ("media.pli_throttle_low_ms".into(), m.pli_throttle_low_ms.to_string()),
            ("media.pli_reopen_margin_ms".into(), m.pli_reopen_margin_ms.to_string()),
            ("media.audio_red".into(), m.audio_red.as_str().into()),
            ("media.audio_red_bare".into(), m.audio_red_bare.as_str().into()),
            ("media.rtcp_rr_ms".into(), m.rtcp_rr_ms.to_string()),
            ("media.rtcp_remb_ms".into(), m.rtcp_remb_ms.to_string()),
            ("media.rtcp_idle_periods".into(), m.rtcp_idle_periods.to_string()),
            ("media.rtcp_idle_rr_ms".into(), m.rtcp_idle_rr_ms.to_string()),
            ("media.stun_interval_ms".into(), m.stun_interval_ms.to_string()),
            ("media.stun_idle_interval_ms".into(), m.stun_idle_interval_ms.to_string()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_valid_unknown_key_fails() {
        Policy::default().validate().unwrap();
        assert!(Policy::parse("[media]\nnope = 1\n").is_err());
        assert!(Policy::parse("[media]\ningress_remb_max_bps = 800000\n").is_err(), "PL-KEY-MEDIA-INGRESS-REMB-MAX-BPS bitrate-layers 층 합 2,260,000 아래는 기동 실패");
        assert!(Policy::parse("[media]\ningress_remb_max_bps = 2400000\nmax_bitrate_bps = 2500000\n").is_err(), "PL-KEY-MEDIA-INGRESS-REMB-MAX-BPS remb-ge-encoder 클라 인코더 상한 아래는 기동 실패");
        assert!(Policy::parse("[media]\ningress_remb_max_bps = 5000001\n").is_err(), "PL-KEY-MEDIA-INGRESS-REMB-MAX-BPS 범위 끝 5,000,000 을 넘으면 기동 실패");
        assert!(Policy::parse("[media]\nmax_bitrate_bps = 800000\n").is_ok(), "PL-KEY-MEDIA-MAX-BITRATE-BPS 인코딩마다의 상한 — 층 합과 안 견준다");
        assert_eq!(Policy::default().media.ingress_remb_max_bps, 5_000_000, "PL-KEY-MEDIA-INGRESS-REMB-MAX-BPS 배포 기본 5,000,000");
        assert_eq!(Policy::default().media.pli_reopen_margin_ms, 100, "PL-KEY-MEDIA-PLI-REOPEN-MARGIN-MS 배포 기본 100");
        assert!(Policy::parse("[media]\npli_reopen_margin_ms = 0\n").is_ok(), "PL-KEY-MEDIA-PLI-REOPEN-MARGIN-MS 0 = 엔진 바닥에서 곧바로 · 산다");
        assert!(Policy::parse("[media]\npli_reopen_margin_ms = 1001\n").is_err(), "PL-KEY-MEDIA-PLI-REOPEN-MARGIN-MS 범위 끝 1,000 을 넘으면 기동 실패");
        assert!(Policy::parse("[media]\npli_reopen_margin_ms = 1000\n").is_ok(), "PL-KEY-MEDIA-PLI-REOPEN-MARGIN-MS 바닥 + 여유가 창 이상이어도 막지 않는다 — 그 층의 다시 열림만 뜻이 없어진다");
        let p = Policy::parse("[media]\nauto_layer = \"v2\"\n").unwrap();
        assert_eq!(p.media.auto_layer, MediaAutolayer::V2);
        assert_eq!(Policy::default().media.audio_red, MediaAudiored::On, "PL-KEY-MEDIA-AUDIO-RED① 배포 기본 on(202612/20261215a D3)");
        assert_eq!(Policy::parse("[media]\naudio_red = \"off\"\n").unwrap().media.audio_red, MediaAudiored::Off, "PL-KEY-MEDIA-AUDIO-RED② off 를 읽는다");
        assert!(Policy::parse("[media]\naudio_red = \"maybe\"\n").is_err(), "PL-KEY-MEDIA-AUDIO-RED② 모르는 값은 기동 실패");
        assert_eq!(Policy::default().media.audio_red_bare, MediaAudioredbare::Opus, "PL-KEY-MEDIA-AUDIO-RED-BARE① 기본 opus — 지금 동작");
        assert_eq!(Policy::parse("[media]\naudio_red_bare = \"red\"\n").unwrap().media.audio_red_bare, MediaAudioredbare::Red, "PL-KEY-MEDIA-AUDIO-RED-BARE② red 를 읽는다");
        assert!(Policy::parse("[media]\naudio_red_bare = \"keep\"\n").is_err(), "PL-KEY-MEDIA-AUDIO-RED-BARE④ 모르는 값은 기동 실패");
    }

    #[test]
    fn history_keys_have_floors() {
        assert!(Policy::parse("[logging]\nhistory_max_lines = 99\n").is_err(), "PL-KEY-LOGGING-HISTORY-MAX-LINES 99 는 기동 실패");
        assert!(Policy::parse("[logging]\nhistory_max_lines = 100\n").is_ok(), "PL-KEY-LOGGING-HISTORY-MAX-LINES 100 은 산다");
        assert!(Policy::parse("[logging]\nhistory_window_secs = 59\n").is_err(), "PL-KEY-LOGGING-HISTORY-WINDOW-SECS 59 는 기동 실패");
        assert!(Policy::parse("[logging]\nhistory_window_secs = 60\n").is_ok(), "PL-KEY-LOGGING-HISTORY-WINDOW-SECS 60 은 산다");
    }
}
