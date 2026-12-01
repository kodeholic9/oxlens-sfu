// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-BOT-UNIT · 연:RULE-ROOM-BOT-ROOM · 연:RULE-TRK-CSRC · 연:RULE-SUB-LAYER-PROC · 연:RULE-ROOM-MEDIA-CODECS · 연:PUB.op.TRACK_SET · 정:IMPL-ROOM-STALL · model: claude-opus-5-5
//! 종류 `echo` — 음성: 무전 슬롯 음성 가운데 출처가 봇이 아닌 패킷을 화자가 있는 동안 받아 두었다가(한 번에 35초까지 · 빈 페이로드 거름) 화자가 비면 발언권을 요청해 허가(5초까지) 뒤 받은 간격(RTP 시각 차 · 20ms ~ 1초)대로 다시 인코딩 없이 보내고 Opus 무음 다섯 · DTX 표지(TOC 한 바이트) 하나로 끝맺어 다 나간 뒤 놓는다 · 영상: 사람의 전이중 카메라 트랙마다 봇 전이중 영상 트랙 하나(층 하나 · 수명을 같이) — 조립 프레임을 받는 대로 곧바로 보낸다(다시 인코딩 없음 · 송신 시계가 기다리게 하지 않는다) · 받는 층 상한을 두지 않는다 · 봇 트랙에 온 키프레임 요청은 원천 트랙에 잇는다 · 원천의 음소거를 봇 트랙에 옮긴다.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use oxpeer::{Client, Duplex, Event, Kind, Layer, LocalTrack, MediaFrame, MediaPacket, OutFrame, TrackEntry, TrackEntryType, TrackSource, TrackSpec, Unit};
use oxsig::{Code, Failure};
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

enum Voice {
    Listening,
    Pressing { until: Instant, heard: Vec<Heard> },
    Speaking(tokio::task::JoinHandle<()>),
}

struct Mirror {
    track: Arc<LocalTrack>,
}

async fn speak(client: Client, track: Arc<LocalTrack>, room: String, heard: Vec<Heard>) {
    let mut sent = 0usize;
    for (h, d) in heard.iter().zip(gaps(&heard)) {
        if track.write(OutFrame { data: h.payload.clone(), duration: d, keyframe: true, audio_level: None }).await.is_err() {
            break;
        }
        sent += 1;
    }
    for f in TAIL {
        if track.write(OutFrame { data: Bytes::from_static(f), duration: FRAME, keyframe: true, audio_level: Some(SILENT_LEVEL) }).await.is_err() {
            break;
        }
    }
    track.drain().await;
    let _ = client.ptt_release(&room).await;
    tracing::info!(kind = "diag", spec = SPEC, room = %room, heard = heard.len(), sent, tail = TAIL.len(), "echo voice returned");
}

async fn echo_room(s: RoomSession) -> Result<(), String> {
    let RoomSession { room, me, client, mut events, mut media, mut frames, mut commands } = s;
    let mut cap: Option<u8> = None;
    let mut cameras: BTreeMap<String, TrackEntry> = BTreeMap::new();
    let voice_track = Arc::new(client.publish(&room, TrackSpec { kind: Kind::Audio, duplex: Duplex::Half, simulcast: false }).await.map_err(|e| format!("voice publish: {e}"))?);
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
                    Event::Speaker { room: r, user_id } if r == room => {
                        let was = speaker.take();
                        speaker = user_id.filter(|u| *u != me);
                        if speaker.is_none() && was.is_some() && !take.heard.is_empty() && matches!(voice, Voice::Listening) {
                            let heard = std::mem::take(&mut take).heard;
                            match client.ptt_press(&room, 0).await {
                                Ok(()) => voice = Voice::Pressing { until: Instant::now() + PRESS_WAIT, heard },
                                Err(e) => tracing::warn!(kind = "diag", spec = SPEC, room = %room, "echo floor press failed: {e} — the take is dropped"),
                            }
                        }
                    }
                    Event::Ptt { room: r, event, .. } if r == room => {
                        if let Voice::Pressing { heard, .. } = &mut voice {
                            match event.as_str() {
                                "granted" => {
                                    let heard = std::mem::take(heard);
                                    voice = Voice::Speaking(tokio::spawn(speak(client.clone(), voice_track.clone(), room.clone(), heard)));
                                }
                                "denied" | "revoked" => {
                                    tracing::info!(kind = "diag", spec = SPEC, room = %room, "in.event" = %event, "echo floor not granted — the take is dropped");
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
                            if let Some(m) = mirrors.remove(&src) {
                                origin.retain(|_, s| *s != src);
                                if let Ok(t) = Arc::try_unwrap(m.track) {
                                    t.unpublish();
                                }
                                tracing::info!(kind = "diag", spec = SPEC, room = %room, source = %src, "echo video unpublished");
                            }
                        }
                        for src in want.keys().filter(|k| !mirrors.contains_key(*k)).cloned().collect::<Vec<_>>() {
                            let _ = client.set_unit(src.clone(), Unit::Frame);
                            match client.publish(&room, TrackSpec { kind: Kind::Video, duplex: Duplex::Full, simulcast: false }).await {
                                Ok(t) => {
                                    origin.insert(t.track_id.clone(), src.clone());
                                    tracing::info!(kind = "diag", spec = SPEC, room = %room, source = %src, track = %t.track_id, "echo video published");
                                    mirrors.insert(src.clone(), Mirror { track: Arc::new(t) });
                                    let _ = client.request_keyframe(src);
                                }
                                Err(e) => tracing::warn!(kind = "diag", spec = SPEC, room = %room, source = %src, "echo video not published: {e}"),
                            }
                        }
                    }
                    Event::Muted { room: r, track_id, muted } if r == room => {
                        if let Some(m) = mirrors.get(&track_id)
                            && let Err(e) = m.track.set_muted(muted).await
                        {
                            tracing::warn!(kind = "diag", spec = SPEC, room = %room, source = %track_id, muted, "echo video mute not carried: {e}");
                        }
                    }
                    Event::KeyframeRequested { room: r, track_id, .. } if r == room => {
                        if let Some(src) = origin.get(&track_id) {
                            let _ = client.request_keyframe(src.clone());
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
                relay(&mirrors, f).await;
            }
            c = commands.recv() => {
                let Some(c) = c else { continue };
                let r = command(&client, &room, &mut cap, &cameras, &c).await;
                tracing::info!(kind = "diag", spec = SPEC, room = %room, method = %c.method, caller = %c.caller, ok = r.is_ok(), "echo command");
                let _ = c.reply.send(r);
            }
            _ = tick.tick() => {
                voice = match voice {
                    Voice::Pressing { until, .. } if Instant::now() >= until => {
                        tracing::info!(kind = "diag", spec = SPEC, room = %room, "echo floor not granted in time — the take is dropped");
                        let _ = client.ptt_release(&room).await;
                        Voice::Listening
                    }
                    Voice::Speaking(h) if h.is_finished() => Voice::Listening,
                    v => v,
                };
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

async fn relay(mirrors: &BTreeMap<String, Mirror>, f: MediaFrame) {
    let Some(m) = mirrors.get(&f.track_id) else { return };
    let _ = m.track.write(OutFrame { data: f.data, duration: Duration::ZERO, keyframe: f.keyframe, audio_level: None }).await;
}
