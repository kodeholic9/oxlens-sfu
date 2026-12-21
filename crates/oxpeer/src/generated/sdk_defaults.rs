// author: kodeholic (powered by Claude)
// ★생성 파일 — context/spec/policy/keys.ts SDK_DEFAULTS 가 정본(gen/policy.mts) · sdk_defaults.ts 의 Rust 판. 값이 연 원장 · SDK 정의서에 있는 것(canon)은 여기 없다. 앱이 안 준 칸은 이 값으로 채운다.
#![allow(dead_code)]
pub const MIC_COLD_AFTER_MS: i64 = 30000;
pub const PTT_TAIL_MS: i64 = 300;
pub const DEVICE_ACQUIRE_TIMEOUT_MS: i64 = 30000;
pub mod opus_fmtp_default {
    pub const USEDTX: i64 = 1;
    pub const USEINBANDFEC: i64 = 1;
    pub const STEREO: i64 = 0;
}
pub const AUDIO_RED: bool = true;
pub const SIMULCAST_LAYERS_JSON: &str = "[{\"rid\":\"l\",\"scaleResolutionDownBy\":4,\"maxBitrate\":160000,\"maxFramerate\":20,\"scalabilityMode\":\"L1T3\"},{\"rid\":\"m\",\"scaleResolutionDownBy\":2,\"maxBitrate\":450000,\"maxFramerate\":20,\"scalabilityMode\":\"L1T3\"},{\"rid\":\"h\",\"scaleResolutionDownBy\":1,\"maxBitrate\":1650000,\"maxFramerate\":30,\"scalabilityMode\":\"L1T3\"}]";
pub mod camera_capture {
    pub const WIDTH: i64 = 1280;
    pub const HEIGHT: i64 = 720;
    pub const FRAME_RATE: i64 = 30;
}
pub mod screen_share {
    pub const SIMULCAST: bool = false;
    pub const CONTENT_HINT: &str = "detail";
    pub const DEGRADATION_PREFERENCE: &str = "maintain-resolution";
    pub const MAX_BITRATE: i64 = 1500000;
    pub const MAX_FRAMERATE: i64 = 15;
}
pub const PLAYOUT_DELAY_MS: Option<i64> = None;
pub const SILENCE_WINDOW_MS: i64 = 1000;
pub const ADAPTIVE_STREAM_SETTLE_MS: i64 = 500;
pub mod dc_reopen {
    pub const TRIES: i64 = 3;
    pub const INTERVAL_MS: i64 = 1000;
}
pub const WOBBLY_GRACE_MS: i64 = 2000;
pub const ICE_RESTART_TIMEOUT_MS: i64 = 5000;
pub const WS_PROBE_TIMEOUT_MS: i64 = 2000;
pub const MASS_JITTER_MS: i64 = 5000;
pub const UNREACHABLE_AFTER: i64 = 3;
pub const WAKE_DETECT_MS: i64 = 2000;
pub const STUN_INTERVAL_MS: i64 = 2500;
pub const STUN_IDLE_INTERVAL_MS: i64 = 10000;
pub const PTT_MAX_DELAY_MS: i64 = 280;
pub const PLAYOUT_HOLD_MS: i64 = 30000;
pub const CONNECT_TIMEOUT_MS: i64 = 10000;
pub const FRAME_TAP: bool = true;
pub const STATS_INTERVAL_MS: i64 = 5000;
pub mod quality {
    pub mod excellent {
        pub const LOSS_PCT: i64 = 2;
        pub const RTT_MS: i64 = 150;
    }
    pub mod good {
        pub const LOSS_PCT: i64 = 5;
        pub const RTT_MS: i64 = 400;
    }
}
pub mod adaptive_stream {
    pub const TOLERANCE: f64 = 0.9;
    pub const SHORT_SIDES_JSON: &str = "[180,360]";
}
