// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-BOT-UNIT · 연:RULE-ROOM-BOT-ROOM · 연:RULE-TRK-CSRC · 연:RULE-SUB-LAYER-PROC · 연:RULE-ROOM-MEDIA-CODECS · 연:PUB.op.TRACK_SET · 정:IMPL-ROOM-STALL · 연:DEV-LINK-GIVE-UP · model: claude-opus-5-6
//! 종류 `echo` — 음성: 무전 슬롯 음성 가운데 출처가 봇이 아닌 패킷을 화자가 있는 동안 받아 두었다가(한 번에 35초까지 · 빈 페이로드 거름) 화자가 비면 발언권을 요청해 허가(5초까지) 뒤 받은 간격(RTP 시각 차 · 20ms ~ 1초)대로 다시 인코딩 없이 보내고 Opus 무음 다섯 · DTX 표지(TOC 한 바이트) 하나로 끝맺어 다 나간 뒤 놓는다 · 영상: 사람의 전이중 카메라 트랙마다 봇 전이중 영상 트랙 하나(층 하나 · 수명을 같이) — 조립 프레임을 받는 대로 곧바로 보낸다(다시 인코딩 없음 · 송신 시계가 기다리게 하지 않는다 · RTP 시각은 받은 프레임의 원본 시각 차로 잇는다 — oxpeer `RtpTime`) · 받는 층 상한을 두지 않는다 · 봇 트랙에 온 키프레임 요청은 원천 트랙에 잇는다 · 원천의 음소거를 봇 트랙에 옮긴다(풀기가 실패하면 원천이 다시 음소거하거나 트랙이 끝날 때까지 다시 하고 · 풀리면 원천에 키프레임을 청한다) · 진단 — 되울림 시작 · 끝 · 버림 · 영상 발행 · 해제 · 음소거 · 명령을 사건으로 · 세션이 닫혔거나 미디어를 포기해 끝난 트랙은 방에 다시 든 뒤 새로 낸다(음성은 입장 때 · 영상은 카메라 목록이 설 때) · 봇 쪽 상태(되울림 · 되돌린 영상 계수 · VP8 키프레임 크기 · 층 상한)를 100ms 마다 진단에 넘긴다.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use oxpeer::{Client, Duplex, Error, Event, Kind, Layer, LocalTrack, MediaFrame, MediaPacket, OutFrame, RtpTime, TrackEntry, TrackEntryType, TrackSource, TrackSpec, Unit};
use oxsig::{Code, Failure};
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::{BotKind, Command, Method, Params, RoomRun, RoomSession, SPEC};

pub const KIND: &str = "echo";
pub const OPUS_RATE_PER_MS: u32 = 48;
pub const FRAME: Duration = Duration::from_millis(20);
pub const MAX_GAP: Duration = Duration::from_millis(1_000);
pub const PRESS_WAIT: Duration = Duration::from_secs(5);
pub const MAX_HOLD: Duration = Duration::from_secs(35);
pub const TAIL_SILENCE: [u8; 3] = [0xF8, 0xFF, 0xFE];
pub const TAIL_SILENCE_FRAMES: usize = 5;
pub const TAIL_DTX: [u8; 1] = [0xF8];
pub const TAIL: [&[u8]; TAIL_SILENCE_FRAMES + 1] = [&TAIL_SILENCE, &TAIL_SILENCE, &TAIL_SILENCE, &TAIL_SILENCE, &TAIL_SILENCE, &TAIL_DTX];
pub const SILENT_LEVEL: u8 = 127;
const TICK: Duration = Duration::from_millis(100);
pub const REOPEN_WAIT: Duration = Duration::from_secs(1);

pub struct Echo;

impl BotKind for Echo {
    fn run(&self, s: RoomSession) -> RoomRun {
        Box::pin(echo_room(s))
    }

    fn methods(&self) -> &'static [Method] {
        &METHODS
    }
}

pub const SET_LAYER: &str = "set_layer";
pub const MAX_SPATIAL: u8 = 2;

pub static METHODS: [Method; 1] = [Method { name: SET_LAYER, check: check_set_layer }];

pub fn spatial_of(p: &Params) -> Result<u8, String> {
    match p.get("spatial").and_then(serde_json::Value::as_u64) {
        Some(s) if s <= u64::from(MAX_SPATIAL) => Ok(s as u8),
        _ => Err("spatial must be 0, 1 or 2".to_string()),
    }
}

fn check_set_layer(p: &Params) -> Result<(), String> {
    spatial_of(p).map(|_| ())
}

pub fn cap_for(t: &TrackEntry, spatial: u8) -> Option<u8> {
    (t.simulcast == Some(true)).then_some(spatial.min(MAX_SPATIAL))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub ts: u32,
    pub payload: Bytes,
}

pub fn gaps(heard: &[Heard]) -> Vec<Duration> {
    heard
        .iter()
        .enumerate()
        .map(|(i, h)| match heard.get(i + 1) {
            Some(n) => {
                let ticks = n.ts.wrapping_sub(h.ts);
                if ticks == 0 || ticks > u32::MAX / 2 { FRAME } else { Duration::from_millis(u64::from(ticks / OPUS_RATE_PER_MS)).clamp(FRAME, MAX_GAP) }
            }
            None => FRAME,
        })
        .collect()
}

pub fn heard_of(p: &MediaPacket, room: &str, me: &str) -> Option<Heard> {
    let from_other = p.source.as_ref().is_some_and(|s| s.user_id.as_deref().is_some_and(|u| u != me));
    let slot_audio = p.room == room && p.kind == "audio" && p.user_id.is_none();
    (slot_audio && from_other && !p.payload.is_empty()).then(|| Heard { ts: p.timestamp, payload: p.payload.clone() })
}

pub fn echoed_camera(t: &TrackEntry, me: &str) -> bool {
    t.type_ == TrackEntryType::Individual && t.kind == Kind::Video && t.user_id.as_deref().is_some_and(|u| u != me) && matches!(t.source, None | Some(TrackSource::Camera))
}

pub fn source_codec(name: &str) -> Option<&'static str> {
    ["VP8", "H264"].into_iter().find(|c| c.eq_ignore_ascii_case(name))
}

#[derive(Debug, Default)]
pub struct Take {
    pub heard: Vec<Heard>,
    pub held: Duration,
}

impl Take {
    pub fn push(&mut self, h: Heard) -> bool {
        if self.held >= MAX_HOLD {
            return false;
        }
        if let Some(last) = self.heard.last() {
            let ticks = h.ts.wrapping_sub(last.ts);
            if ticks < u32::MAX / 2 {
                self.held += Duration::from_millis(u64::from(ticks / OPUS_RATE_PER_MS)).min(MAX_GAP);
            }
        }
        self.heard.push(h);
        true
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spoken {
    pub heard: usize,
    pub sent: usize,
    pub tail: usize,
    pub bytes: usize,
}

pub fn heard_bytes(heard: &[Heard]) -> (usize, usize) {
    (heard.iter().map(|h| h.payload.len()).sum(), heard.iter().map(|h| h.payload.len()).max().unwrap_or(0))
}

enum Voice {
    Listening,
    Pressing { until: Instant, heard: Vec<Heard> },
    Speaking(tokio::task::JoinHandle<Spoken>),
}

impl Voice {
    fn name(&self) -> &'static str {
        match self {
            Voice::Listening => "listening",
            Voice::Pressing { .. } => "pressing",
            Voice::Speaking(_) => "speaking",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Relayed {
    pub codec: String,
    pub frames_in: u64,
    pub keyframes_in: u64,
    pub frames_out: u64,
    pub write_fail: u64,
    pub pli_carried: u64,
    pub muted: bool,
    pub key_size: Option<(u16, u16)>,
}

struct Mirror {
    track: Arc<LocalTrack>,
    seen: Relayed,
    opening: JoinSet<()>,
}

pub fn track_gone(e: &Error) -> bool {
    matches!(e.name.as_str(), "NO_TRACK" | "CLOSED")
}

pub async fn until_open<F, R>(ask: F) -> bool
where
    F: Fn() -> R,
    R: Future<Output = Result<(), Error>>,
{
    loop {
        match ask().await {
            Ok(()) => return true,
            Err(e) if track_gone(&e) => return false,
            Err(e) => tracing::warn!(kind = "diag", spec = SPEC, "echo video unmute not carried: {e} — tried again"),
        }
        tokio::time::sleep(REOPEN_WAIT).await;
    }
}

pub fn vp8_key_size(f: &[u8]) -> Option<(u16, u16)> {
    let b = f.get(..10)?;
    if b[0] & 1 != 0 || b[3..6] != [0x9d, 0x01, 0x2a] {
        return None;
    }
    let w = u16::from_le_bytes([b[6], b[7]]) & 0x3fff;
    let h = u16::from_le_bytes([b[8], b[9]]) & 0x3fff;
    Some((w, h))
}

pub fn relayed_json(source: &str, track: &str, r: &Relayed) -> serde_json::Value {
    let mut o = serde_json::json!({
        "source": source, "track": track, "codec": r.codec, "frames_in": r.frames_in, "keyframes_in": r.keyframes_in,
        "frames_out": r.frames_out, "write_fail": r.write_fail, "pli_carried": r.pli_carried, "muted": r.muted,
    });
    if let Some((w, h)) = r.key_size {
        o["key_size"] = serde_json::json!(format!("{w}x{h}"));
    }
    o
}

pub struct VoiceView<'a> {
    pub state: &'a str,
    pub speaker: Option<&'a str>,
    pub holding: usize,
    pub returns: u64,
    pub last: Option<Spoken>,
}

pub fn echo_view(v: &VoiceView, video: Vec<serde_json::Value>, cap: Option<u8>) -> serde_json::Value {
    let mut voice = serde_json::json!({ "state": v.state, "holding": v.holding, "returns": v.returns });
    if let Some(s) = v.speaker {
        voice["speaker"] = serde_json::json!(s);
    }
    if let Some(l) = v.last {
        voice["last"] = serde_json::json!({ "heard": l.heard, "sent": l.sent, "tail": l.tail, "bytes": l.bytes });
    }
    let mut o = serde_json::json!({ "voice": voice, "video": video });
    if let Some(c) = cap {
        o["cap"] = serde_json::json!(c);
    }
    o
}

async fn speak(client: Client, track: Arc<LocalTrack>, room: String, heard: Vec<Heard>) -> Spoken {
    let mut sent = 0usize;
    for (h, d) in heard.iter().zip(gaps(&heard)) {
        if track.write(OutFrame { data: h.payload.clone(), duration: d, keyframe: true, audio_level: None, rtp_time: None }).await.is_err() {
            break;
        }
        sent += 1;
    }
    let mut tail = 0usize;
    for f in TAIL {
        if track.write(OutFrame { data: Bytes::from_static(f), duration: FRAME, keyframe: true, audio_level: Some(SILENT_LEVEL), rtp_time: None }).await.is_err() {
            break;
        }
        tail += 1;
    }
    track.drain().await;
    let _ = client.ptt_release(&room).await;
    tracing::info!(kind = "diag", spec = SPEC, room = %room, heard = heard.len(), sent, tail, "echo voice returned");
    Spoken { heard: heard.len(), sent, tail, bytes: heard_bytes(&heard).0 }
}

fn detail(pairs: &[(&str, serde_json::Value)]) -> serde_json::Map<String, serde_json::Value> {
    pairs.iter().map(|(k, v)| ((*k).to_string(), v.clone())).collect()
}

async fn publish_voice(client: &Client, room: &str) -> Result<Arc<LocalTrack>, String> {
    let spec = TrackSpec { kind: Kind::Audio, duplex: Duplex::Half, simulcast: false, codec: None };
    client.publish(room, spec).await.map(Arc::new).map_err(|e| format!("voice publish: {e}"))
}

async fn echo_room(s: RoomSession) -> Result<(), String> {
    let RoomSession { room, me, client, mut events, mut media, mut frames, mut commands, diag } = s;
    let mut returns = 0u64;
    let mut last: Option<Spoken> = None;
    let mut cap: Option<u8> = None;
    let mut cameras: BTreeMap<String, TrackEntry> = BTreeMap::new();
    let mut voice_track = Some(publish_voice(&client, &room).await?);
    let mut speaker: Option<String> = None;
    let mut take = Take::default();
    let mut voice = Voice::Listening;
    let mut mirrors: BTreeMap<String, Mirror> = BTreeMap::new();
    let mut origin: BTreeMap<String, String> = BTreeMap::new();
    let mut tick = tokio::time::interval(TICK);
    loop {
        tokio::select! {
            e = events.recv() => {
                let Some(e) = e else { break };
                match e {
                    Event::Closed { .. } => {
                        voice_track = None;
                        mirrors.clear();
                        origin.clear();
                        cameras.clear();
                    }
                    Event::TrackEnded { room: r, track_id, .. } if r == room => {
                        voice_track = voice_track.filter(|t| t.track_id != track_id);
                        if let Some(src) = origin.remove(&track_id) {
                            mirrors.remove(&src);
                        }
                    }
                    Event::Joined { room: r } if r == room && voice_track.is_none() => voice_track = Some(publish_voice(&client, &room).await?),
                    Event::Speaker { room: r, user_id } if r == room => {
                        let was = speaker.take();
                        speaker = user_id.filter(|u| *u != me);
                        if speaker.is_none() && was.is_some() && !take.heard.is_empty() && matches!(voice, Voice::Listening) {
                            let heard = std::mem::take(&mut take).heard;
                            match client.ptt_press(&room, 0).await {
                                Ok(()) => voice = Voice::Pressing { until: Instant::now() + PRESS_WAIT, heard },
                                Err(e) => {
                                    tracing::warn!(kind = "diag", spec = SPEC, room = %room, "echo floor press failed: {e} — the take is dropped");
                                    diag.note("echo_dropped", detail(&[("why", serde_json::json!("press_failed")), ("heard", serde_json::json!(heard.len()))]));
                                }
                            }
                        }
                    }
                    Event::Ptt { room: r, event, .. } if r == room => {
                        if let (Voice::Pressing { heard, .. }, Some(track)) = (&mut voice, &voice_track) {
                            match event.as_str() {
                                "granted" => {
                                    let heard = std::mem::take(heard);
                                    let (bytes, max_bytes) = heard_bytes(&heard);
                                    diag.note("echo_start", detail(&[("heard", serde_json::json!(heard.len())), ("bytes", serde_json::json!(bytes)), ("max_bytes", serde_json::json!(max_bytes))]));
                                    voice = Voice::Speaking(tokio::spawn(speak(client.clone(), track.clone(), room.clone(), heard)));
                                }
                                "denied" | "revoked" => {
                                    tracing::info!(kind = "diag", spec = SPEC, room = %room, "in.event" = %event, "echo floor not granted — the take is dropped");
                                    diag.note("echo_dropped", detail(&[("why", serde_json::json!(event))]));
                                    let _ = client.ptt_release(&room).await;
                                    voice = Voice::Listening;
                                }
                                _ => {}
                            }
                        }
                    }
                    Event::Tracks { room: r, tracks } if r == room => {
                        let now: BTreeMap<String, TrackEntry> = tracks.iter().filter(|t| echoed_camera(t, &me)).map(|t| (t.track_id.clone(), t.clone())).collect();
                        if let Some(c) = cap {
                            for t in now.values().filter(|t| !cameras.contains_key(&t.track_id)) {
                                if let Err(e) = cap_track(&client, t, c).await {
                                    tracing::warn!(kind = "diag", spec = SPEC, room = %room, source = %t.track_id, "echo layer cap not put on a new camera: {e}");
                                }
                            }
                        }
                        cameras = now;
                        let want: BTreeMap<String, ()> = cameras.keys().map(|k| (k.clone(), ())).collect();
                        let gone: Vec<String> = mirrors.keys().filter(|k| !want.contains_key(*k)).cloned().collect();
                        for src in gone {
                            if let Some(mut m) = mirrors.remove(&src) {
                                m.opening.shutdown().await;
                                origin.retain(|_, s| *s != src);
                                if let Ok(t) = Arc::try_unwrap(m.track) {
                                    t.unpublish();
                                }
                                tracing::info!(kind = "diag", spec = SPEC, room = %room, source = %src, "echo video unpublished");
                                diag.note("video_unpublished", detail(&[("source", serde_json::json!(src)), ("frames_out", serde_json::json!(m.seen.frames_out))]));
                            }
                        }
                        for src in want.keys().filter(|k| !mirrors.contains_key(*k)).cloned().collect::<Vec<_>>() {
                            let _ = client.set_unit(src.clone(), Unit::Frame);
                            let codec = cameras.get(&src).and_then(|t| t.codec.as_deref()).and_then(source_codec);
                            match client.publish(&room, TrackSpec { kind: Kind::Video, duplex: Duplex::Full, simulcast: false, codec }).await {
                                Ok(t) => {
                                    origin.insert(t.track_id.clone(), src.clone());
                                    tracing::info!(kind = "diag", spec = SPEC, room = %room, source = %src, track = %t.track_id, "echo video published");
                                    diag.note("video_published", detail(&[("source", serde_json::json!(src)), ("track", serde_json::json!(t.track_id))]));
                                    mirrors.insert(src.clone(), Mirror { track: Arc::new(t), seen: Relayed::default(), opening: JoinSet::new() });
                                    let _ = client.request_keyframe(src);
                                }
                                Err(e) => tracing::warn!(kind = "diag", spec = SPEC, room = %room, source = %src, "echo video not published: {e}"),
                            }
                        }
                    }
                    Event::Muted { room: r, track_id, muted } if r == room => {
                        if let Some(m) = mirrors.get_mut(&track_id) {
                            m.seen.muted = muted;
                            diag.note("video_muted", detail(&[("source", serde_json::json!(track_id)), ("muted", serde_json::json!(muted))]));
                            m.opening.shutdown().await;
                            if !muted {
                                let (track, client) = (m.track.clone(), client.clone());
                                m.opening.spawn(async move {
                                    if until_open(|| track.set_muted(false)).await {
                                        let _ = client.request_keyframe(track_id);
                                    }
                                });
                            } else if let Err(e) = m.track.set_muted(true).await {
                                tracing::warn!(kind = "diag", spec = SPEC, room = %room, source = %track_id, "echo video mute not carried: {e}");
                            }
                        }
                    }
                    Event::KeyframeRequested { room: r, track_id, .. } if r == room => {
                        if let Some(src) = origin.get(&track_id) {
                            let _ = client.request_keyframe(src.clone());
                            if let Some(m) = mirrors.get_mut(src) {
                                m.seen.pli_carried += 1;
                            }
                            tracing::debug!(kind = "diag", spec = SPEC, room = %room, track = %track_id, source = %src, "echo keyframe request carried to the source");
                        }
                    }
                    _ => {}
                }
            }
            p = media.next() => {
                let Some(p) = p else { break };
                if speaker.is_some()
                    && let Some(h) = heard_of(&p, &room, &me)
                {
                    take.push(h);
                }
            }
            f = frames.next() => {
                let Some(f) = f else { break };
                relay(&mut mirrors, f).await;
            }
            c = commands.recv() => {
                let Some(c) = c else { continue };
                let r = command(&client, &room, &mut cap, &cameras, &c).await;
                tracing::info!(kind = "diag", spec = SPEC, room = %room, method = %c.method, caller = %c.caller, ok = r.is_ok(), "echo command");
                diag.note("command", detail(&[("method", serde_json::json!(c.method)), ("params", serde_json::Value::Object(c.params.clone())), ("ok", serde_json::json!(r.is_ok()))]));
                let _ = c.reply.send(r);
            }
            _ = tick.tick() => {
                voice = match voice {
                    Voice::Pressing { until, .. } if Instant::now() >= until => {
                        tracing::info!(kind = "diag", spec = SPEC, room = %room, "echo floor not granted in time — the take is dropped");
                        diag.note("echo_dropped", detail(&[("why", serde_json::json!("timeout"))]));
                        let _ = client.ptt_release(&room).await;
                        Voice::Listening
                    }
                    Voice::Speaking(h) if h.is_finished() => {
                        let s = h.await.unwrap_or_default();
                        returns += 1;
                        last = Some(s);
                        diag.note_then("echo_end", detail(&[("heard", serde_json::json!(s.heard)), ("sent", serde_json::json!(s.sent)), ("tail", serde_json::json!(s.tail)), ("bytes", serde_json::json!(s.bytes))]), crate::diag::AFTER_END_MS);
                        Voice::Listening
                    }
                    v => v,
                };
                let video: Vec<serde_json::Value> = mirrors.iter().map(|(src, m)| relayed_json(src, &m.track.track_id, &m.seen)).collect();
                let vv = VoiceView { state: voice.name(), speaker: speaker.as_deref(), holding: take.heard.len(), returns, last };
                diag.view(crate::diag::View { active: matches!(voice, Voice::Speaking(_)) || !mirrors.is_empty(), bot: echo_view(&vv, video, cap) });
            }
        }
    }
    Ok(())
}

async fn cap_track(client: &Client, t: &TrackEntry, spatial: u8) -> Result<(), String> {
    let Some(s) = cap_for(t, spatial) else { return Ok(()) };
    client.set_layer(&t.track_id, Layer { spatial: Some(s), temporal: None, paused: None, priority: None }).await.map_err(|e| e.to_string())
}

async fn command(client: &Client, room: &str, cap: &mut Option<u8>, cameras: &BTreeMap<String, TrackEntry>, c: &Command) -> Result<Option<Params>, Failure> {
    match c.method.as_str() {
        SET_LAYER => {
            let s = spatial_of(&c.params).map_err(|e| Code::InvalidPayload.failure().with_message(e))?;
            cap.replace(s);
            for t in cameras.values() {
                cap_track(client, t, s).await.map_err(|e| Code::BotError.failure().with_message(format!("set_layer {}: {e}", t.track_id)))?;
            }
            tracing::info!(kind = "diag", spec = SPEC, room = %room, spatial = s, cameras = cameras.len(), "echo layer cap set");
            Ok(None)
        }
        other => Err(Code::UnknownMethod.failure().with_message(other.to_string())),
    }
}

async fn relay(mirrors: &mut BTreeMap<String, Mirror>, f: MediaFrame) {
    let Some(m) = mirrors.get_mut(&f.track_id) else { return };
    m.seen.frames_in += 1;
    if m.seen.codec != f.codec {
        m.seen.codec.clone_from(&f.codec);
    }
    if f.keyframe {
        m.seen.keyframes_in += 1;
        if let Some(sz) = vp8_key_size(&f.data) {
            m.seen.key_size = Some(sz);
        }
    }
    match m.track.write(OutFrame { data: f.data, duration: Duration::ZERO, keyframe: f.keyframe, audio_level: None, rtp_time: Some(RtpTime { ssrc: f.ssrc, timestamp: f.timestamp }) }).await {
        Ok(_) => m.seen.frames_out += 1,
        Err(_) => m.seen.write_fail += 1,
    }
}
