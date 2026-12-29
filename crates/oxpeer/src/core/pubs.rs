// author: kodeholic (powered by Claude)
// spec: v1.14 · SDK:IMPL-PUB-API · SDK:IMPL-FLR-BUTTON · SDK:RULE-PLAT-SERVER · model: claude-opus-5-5
//! 말하는 쪽(20261107c 에이전트 단계) — 발행 · 소속(발언 방) · 발언 누름 · 메시지. 절차는 위 발행(PUB) · 소속(AFF) · 발언권(FLR) 상태기(생성본)가 정하고
//! 이 파일은 입구 표 · 효과 표 · 이음매(SDK:IMPL-PUB-API · SDK:IMPL-FLR-BUTTON)만 집행한다.
//! ★서버사이드엔 SDP 가 없다 — 발행의 협상 이음매(`sdp.rebuild`)는 곧바로 성공으로 돌아오고(발행 m-line = PUBLISH_TRACKS 의 줄 하나),
//!   트랙을 송신 시계에 얹는 것(`attach`)도 곧바로다(SDK:RULE-PLAT-SERVER — 앱이 인코딩한 프레임을 넣는다).
//! 송신 시계(SDK:RULE-PLAT-SERVER 송신 시계)는 트랙마다 태스크 하나 — 프레임 길이대로 내보내고 · 게이트(허가 · 전이중 송신)가 닫혀 있으면 버리고 센다.
//! 송신 시계가 늦었는데 다음 프레임이 이미 통에 있었으면 그 늦음을 RTP 시각에 넣지 않는다(시각 기준을 늦음만큼 민다 · 보내는 차례만 늦는다) — 통이 비어 있다 늦게 온 프레임은 지금이 차례다.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use super::{Cmd, Core, PublishReply};
use crate::api::{ChatSource, Event, RoomView, Snapshot, TrackSpec};
use crate::error::{Category, Error};
use crate::generated::ws_wire::{AffiliationReq, AffiliationRes, ChatMessage, Duplex, Kind, MessageReq, Op, PublishTrack, PublishTracksReq, PublishTracksReqAddAction, PublishTracksReqRemoveAction, Source, TrackSetReq};
use crate::generated::{aff_binding as ab, aff_client as ac, floor_client as fc, pub_binding as pbd, publish_client as pc};
use crate::link::depack::Codec;
use crate::link::send::{ticks, ExtIds, OutFrame, SendTrack, Stamp};
use crate::link::transport::PubOut;
use crate::sig::{Outcome, PubAt, Purpose};

use super::midpool::{Want, reseat};
use super::pcmode::{URI_AUDIO_LEVEL, URI_MID, URI_REPAIR_RID, URI_RID, URI_TWCC, ext_id, pt_row};

const SSRC_COLLISION: i64 = 3008;
const MID_EXHAUSTED: &str = "MID_EXHAUSTED";
const LINK_LOST: &str = "LINK_LOST";
const REQ_EXPIRED: &str = "REQ_EXPIRED";
const NO_SPEAKING_ROOM: &str = "STATE_NO_SPEAKING_ROOM";
const ENDED_NOWHERE: &str = "no_speaking_room";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SsrcTry {
    First,
    Reissued,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OnPubFail {
    Reissue,
    Fail,
}

pub(crate) fn on_pub_fail(code: i64, tried: SsrcTry, simulcast: bool) -> OnPubFail {
    match (code, tried, simulcast) {
        (SSRC_COLLISION, SsrcTry::First, false) => OnPubFail::Reissue,
        _ => OnPubFail::Fail,
    }
}

pub(crate) fn remove_room(at: &PubAt, stayed: bool) -> Option<&str> {
    stayed.then_some(at.room.as_str())
}

fn standing(t: &PubTrack) -> PubAt {
    PubAt { server: t.io.server.lock().map(|s| s.clone()).unwrap_or_default(), room: t.room.clone(), join: None, mid: t.slot.map(|m| m.to_string()).unwrap_or_default() }
}

pub(crate) fn forgets(st: &pc::St, waiting: bool) -> bool {
    st.ps == pc::PubSt::IDLE && !st.want && !waiting
}

fn awaits_room(st: &pc::St) -> bool {
    st.ps == pc::PubSt::IDLE && st.want
}

pub(crate) fn mid_exhausted() -> Error {
    Error::coded(0, MID_EXHAUSTED, Category::Bug, true)
}

pub(crate) fn publish_fault(wire: Error, tried: SsrcTry) -> Error {
    match (i64::from(wire.code), tried) {
        (SSRC_COLLISION, SsrcTry::Reissued) => Error::negotiation("SSRC_COLLISION", wire),
        _ => wire,
    }
}

pub(crate) fn ext_ids(video: bool, simulcast: bool) -> ExtIds {
    let id = |u: &str| ext_id(u).unwrap_or(0);
    ExtIds {
        mid: id(URI_MID),
        audio_level: if video { 0 } else { id(URI_AUDIO_LEVEL) },
        rid: if simulcast { id(URI_RID) } else { 0 },
        rrid: if simulcast { id(URI_REPAIR_RID) } else { 0 },
        twcc: id(URI_TWCC),
    }
}

const SIM_RIDS: [&str; 2] = ["l", "h"];
pub(crate) const FRAME_QUEUE: usize = 25;
const SR_EVERY: Duration = Duration::from_secs(1);

pub(crate) struct TrackIo {
    pub gate: AtomicBool,
    pub muted: AtomicBool,
    pub half: AtomicBool,
    pub fresh: AtomicBool,
    pub gated: AtomicU64,
    pub sent: AtomicU64,
    pub qa_dropped: AtomicU64,
    pub server: Mutex<String>,
}

impl TrackIo {
    fn silent(&self) -> bool {
        !self.gate.load(Ordering::Acquire) || (self.muted.load(Ordering::Acquire) && !self.half.load(Ordering::Acquire))
    }
}

struct Unmute {
    presses: u64,
    tx: oneshot::Sender<Result<(), Error>>,
}

struct Mute {
    presses: u64,
    told: Option<bool>,
    seq: u64,
    waits: HashMap<u64, Unmute>,
}

impl Default for Mute {
    fn default() -> Mute {
        Mute { presses: 0, told: Some(false), seq: 0, waits: HashMap::new() }
    }
}

impl Mute {
    fn fresh(&mut self) {
        self.seq += 1;
        self.told = Some(false);
    }
}

pub(crate) struct PubTrack {
    pub(crate) id: u64,
    pub(crate) room: String,
    pub(crate) st: pc::St,
    pub(crate) kind: Kind,
    pub(crate) half: bool,
    pub(crate) codec: String,
    pub(crate) fmtp: Option<String>,
    pub(crate) pt: u8,
    pub(crate) rtx: Option<(u32, u8)>,
    pub(crate) ssrc: u32,
    pub(crate) ssrcs: Vec<u32>,
    pub(crate) simulcast: bool,
    pub(crate) slot: Option<u8>,
    pub(crate) track_id: Option<String>,
    undo: Option<(String, PubAt)>,
    pub(crate) io: Arc<TrackIo>,
    waiters: Vec<PublishReply>,
    fault: Option<Error>,
    dup_waiters: Vec<oneshot::Sender<Result<(), Error>>>,
    dup_next: Vec<(bool, oneshot::Sender<Result<(), Error>>)>,
    dup_fault: Option<Error>,
    mute: Mute,
    pacers: Vec<AbortHandle>,
    nego_wait: bool,
    tried: SsrcTry,
}

impl Drop for PubTrack {
    fn drop(&mut self) {
        for p in &self.pacers {
            p.abort();
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn pacer(id: u64, mut rx: mpsc::Receiver<OutFrame>, st: Arc<Mutex<SendTrack>>, io: Arc<TrackIo>, outs: Arc<RwLock<HashMap<String, Arc<OnceLock<PubOut>>>>>, cmd: mpsc::UnboundedSender<Cmd>) {
    let out = |io: &TrackIo| -> Option<PubOut> {
        let server = io.server.lock().ok()?.clone();
        outs.read().ok()?.get(&server)?.get().cloned()
    };
    let mut t0: Option<Instant> = None;
    let mut stamp = Stamp::default();
    let mut next: Option<Instant> = None;
    let mut queued = false;
    let qa_every: u64 = std::env::var("OXPEER_QA_DROP_SEND_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut qa_n = 0u64;
    let video = st.lock().map(|t| t.clock == 90_000).unwrap_or(false);
    let mut sr = tokio::time::interval(SR_EVERY);
    sr.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            f = rx.recv() => {
                let Some(f) = f else { break };
                let now = Instant::now();
                let late = next.filter(|n| now > *n && queued);
                let spurt = late.is_none() && next.is_none_or(|n| now > n + f.duration);
                let due = match next { Some(n) if n > now => n, _ => now };
                if due > now {
                    tokio::time::sleep_until(tokio::time::Instant::from_std(due)).await;
                }
                if let (Some(n), Some(b)) = (late, t0) {
                    t0 = Some(b + due.duration_since(n));
                }
                let base = *t0.get_or_insert(due);
                next = Some(due + f.duration);
                queued = !rx.is_empty();
                if io.silent() {
                    io.gated.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                let Some(o) = out(&io) else {
                    io.gated.fetch_add(1, Ordering::Relaxed);
                    continue;
                };
                let pkts = match st.lock() {
                    Ok(mut t) => {
                        let ts = stamp.at(t.ts_at(due.duration_since(base)), due, ticks(f.duration, t.clock), f.rtp_time, t.clock);
                        t.frame(&f, ts, due, spurt)
                    }
                    Err(_) => continue,
                };
                for p in &pkts {
                    if qa_every > 0 && video && !f.keyframe {
                        qa_n += 1;
                        if qa_n.is_multiple_of(qa_every) {
                            io.qa_dropped.fetch_add(1, Ordering::Relaxed);
                            o.rtp_lost(p);
                            continue;
                        }
                    }
                    o.rtp(p);
                }
                io.sent.fetch_add(1, Ordering::Relaxed);
                if io.fresh.swap(false, Ordering::AcqRel) {
                    let _ = cmd.send(Cmd::RtpTx(id));
                }
            }
            _ = sr.tick() => {
                if let Some(o) = out(&io)
                    && let Some(b) = st.lock().ok().and_then(|t| t.sender_report(Instant::now(), SystemTime::now()))
                {
                    o.rtcp(&b);
                }
            }
        }
    }
}

fn rand_u32() -> u32 {
    let mut b = [0u8; 4];
    let _ = getrandom::fill(&mut b);
    u32::from_be_bytes(b) | 1
}

fn str_or_none(v: Option<&str>) -> String {
    v.map(str::to_string).unwrap_or_else(|| "NONE".to_string())
}

impl Core {
    pub(super) fn sync_outs(&mut self) {
        let m: HashMap<String, Arc<OnceLock<PubOut>>> = self.links.iter().filter_map(|(k, l)| l.out_slot().map(|o| (k.clone(), o))).collect();
        if let Ok(mut g) = self.pub_outs.write() {
            *g = m;
        }
    }


    pub(super) fn publish(&mut self, room: String, spec: TrackSpec, frames: Vec<mpsc::Receiver<OutFrame>>, tx: PublishReply) {
        let Some(r) = self.rooms.get(&room).filter(|r| r.st.rs == crate::generated::room_client::RoomSt::JOINED) else {
            let _ = tx.send(Err(Error::sdk("NOT_JOINED", Category::State)));
            return;
        };
        let Some(server) = r.sfu.clone() else {
            let _ = tx.send(Err(Error::sdk("NOT_JOINED", Category::State)));
            return;
        };
        let video = spec.kind == Kind::Video;
        if spec.simulcast && !video {
            let _ = tx.send(Err(Error::sdk("SIMULCAST_AUDIO", Category::State)));
            return;
        }
        let room_video = || r.media.as_ref().and_then(|m| m.video.clone()).unwrap_or_else(|| "H264".into());
        let codec = match (video, spec.duplex, spec.codec) {
            (true, crate::api::Duplex::Full, Some(c)) => c.to_string(),
            (true, _, _) => room_video(),
            (false, _, _) => r.media.as_ref().and_then(|m| m.audio.clone()).unwrap_or_else(|| "opus".into()),
        };
        let c = Codec::of(&codec);
        let Some(row) = pt_row(c) else {
            let _ = tx.send(Err(Error::sdk("CODEC_UNSUPPORTED", Category::Negotiation)));
            return;
        };
        let (pt, rtx_pt, fmtp) = (row.pt, row.rtx_pt, row.fmtp.map(str::to_string));
        let ext = ext_ids(video, spec.simulcast);
        if spec.simulcast && (ext.rid == 0 || ext.rrid == 0) {
            let _ = tx.send(Err(Error::sdk("SIMULCAST_UNSUPPORTED", Category::Negotiation)));
            return;
        }
        if ext.twcc != 0
            && let Some(o) = self.pub_outs.read().ok().and_then(|g| g.get(&server).and_then(|s| s.get().cloned()))
        {
            o.set_twcc(ext.twcc);
        }
        let Some(slot) = self.mid_seat(&server, spec.kind, spec.simulcast, &codec) else {
            let _ = tx.send(Err(mid_exhausted()));
            return;
        };
        let mid = slot.to_string();
        self.log.emit(crate::log::Line::new(crate::log::Kind::Diag).spec("SD-IMPL-PUB-API").key("in.server", &server).key("in.kind", if video { "video" } else { "audio" }).key("in.mid", &mid).msg("publish seated"));
        self.pub_seq += 1;
        let id = self.pub_seq;
        let picks: Vec<u32> = (0..frames.len()).map(|_| self.pub_ssrc(&server, spec.simulcast)).collect();
        let io = Arc::new(TrackIo { gate: AtomicBool::new(false), muted: AtomicBool::new(false), half: AtomicBool::new(false), fresh: AtomicBool::new(false), gated: AtomicU64::new(0), sent: AtomicU64::new(0), qa_dropped: AtomicU64::new(0), server: Mutex::new(server) });
        let mut ssrcs = Vec::new();
        let mut pacers = Vec::new();
        let mut rtx = None;
        for (k, rx) in frames.into_iter().enumerate() {
            let ssrc = picks.get(k).copied().unwrap_or_else(rand_u32);
            let r = rtx_pt.map(|p| (rand_u32(), p));
            rtx = rtx.or(r);
            let mut t = SendTrack::new(ssrc, pt, r, c, video, mid.clone(), ext);
            if spec.simulcast {
                t.rid = SIM_RIDS.get(k).map(|x| x.to_string());
            }
            let st = Arc::new(Mutex::new(t));
            if let Ok(mut g) = self.sink.senders.write() {
                g.insert(ssrc, st.clone());
            }
            ssrcs.push(ssrc);
            pacers.push(tokio::spawn(pacer(id, rx, st, io.clone(), self.pub_outs.clone(), self.cmd_tx.clone())).abort_handle());
        }
        let ssrc = if spec.simulcast { 0 } else { ssrcs.first().copied().unwrap_or(0) };
        let half = spec.duplex == Duplex::Half;
        let t = PubTrack {
            id,
            room: room.clone(),
            st: pc::St { half, ..pc::initial() },
            kind: spec.kind,
            half,
            codec,
            fmtp,
            pt,
            rtx,
            ssrc,
            ssrcs,
            simulcast: spec.simulcast,
            slot: Some(slot),
            track_id: None,
            undo: None,
            io,
            waiters: vec![tx],
            fault: None,
            dup_waiters: Vec::new(),
            dup_next: Vec::new(),
            dup_fault: None,
            mute: Mute::default(),
            pacers,
            nego_wait: false,
            tried: SsrcTry::First,
        };
        self.pubs.insert(id, t);
        let gone = self.pub_link_gone(id);
        self.pub_enter(id, "on", |s| pc::on(s, gone), "publish");
    }

    fn pub_link_gone(&mut self, id: u64) -> bool {
        let gone = self.pubs.get(&id).and_then(|t| t.io.server.lock().ok().and_then(|s| self.links.get(s.as_str()))).is_some_and(super::Link::lost);
        if gone && let Some(t) = self.pubs.get_mut(&id) {
            t.fault = Some(Error::closed(LINK_LOST));
        }
        gone
    }

    pub(super) fn unpublish(&mut self, id: u64) {
        self.pub_enter(id, "off", |s| Some(pc::off(s)), "unpublish");
    }

    fn recv_mids(&self, server: &str) -> Vec<u8> {
        self.links.get(server).and_then(|l| l.table.as_ref()).map(|t| t.mlines.iter().filter_map(|m| m.mid.parse().ok()).collect()).unwrap_or_default()
    }

    fn mid_seat(&mut self, server: &str, kind: Kind, simulcast: bool, codec: &str) -> Option<u8> {
        let recv = self.recv_mids(server);
        reseat(&mut self.pub_mids, "", None, server, Want { kind, simulcast, codec }, &recv)
    }

    fn mid_release(&mut self, server: &str, slot: Option<u8>) {
        if let (Some(mid), Some(p)) = (slot, self.pub_mids.get_mut(server)) {
            p.release(mid);
        }
    }

    fn pub_ssrc(&mut self, server: &str, simulcast: bool) -> u32 {
        if self.qa_collide == 0 || simulcast {
            return rand_u32();
        }
        let down = self.links.get(server).and_then(|l| l.table.as_ref()).and_then(|t| t.mlines.first()).map(|m| m.ssrc);
        let line = crate::log::Line::new(crate::log::Kind::Diag).spec("SD-RULE-PLAT-PC-MODE").key("in.server", server).key("in.left", self.qa_collide);
        match down {
            Some(ssrc) => {
                self.qa_collide -= 1;
                self.log.emit(line.key("in.ssrc", ssrc).msg("qa publish ssrc set to a downlink ssrc"));
                ssrc
            }
            None => {
                self.log.emit(line.msg("qa publish ssrc collide skipped - no downlink row"));
                rand_u32()
            }
        }
    }

    fn pub_reissue(&mut self, id: u64) -> bool {
        let Some(t) = self.pubs.get(&id) else { return false };
        let (n, simulcast, server) = (t.ssrcs.len(), t.simulcast, t.io.server.lock().map(|s| s.clone()).unwrap_or_default());
        let fresh: Vec<u32> = (0..n).map(|_| self.pub_ssrc(&server, simulcast)).collect();
        let Some(t) = self.pubs.get_mut(&id) else { return false };
        let Ok(mut senders) = self.sink.senders.write() else { return false };
        t.tried = SsrcTry::Reissued;
        let mut ssrcs = Vec::with_capacity(t.ssrcs.len());
        let mut rtx = None;
        for (old, ssrc) in t.ssrcs.iter().zip(fresh) {
            if let Some(st) = senders.remove(old) {
                if let Ok(mut s) = st.lock() {
                    s.reissue(ssrc, rand_u32());
                    rtx = rtx.or(s.rtx);
                }
                senders.insert(ssrc, st);
            }
            ssrcs.push(ssrc);
        }
        drop(senders);
        t.ssrc = if t.simulcast { 0 } else { ssrcs.first().copied().unwrap_or(0) };
        t.ssrcs = ssrcs;
        t.rtx = rtx;
        self.log.emit(crate::log::Line::new(crate::log::Kind::Diag).spec("SD-RULE-PLAT-SERVER").key("in.publish", id).key("in.code", SSRC_COLLISION).msg("publish ssrc collision - reissued with new ssrc"));
        self.send_publish(id);
        true
    }

    pub(super) fn pub_forget_all(&mut self) {
        self.stranded.clear();
        let ids: Vec<u64> = self.pubs.keys().copied().collect();
        for id in ids {
            self.pub_forget(id, &self.drop_fault());
        }
    }

    fn pub_forget(&mut self, id: u64, why: &Error) {
        let Some(mut t) = self.pubs.remove(&id) else { return };
        for w in t.waiters.drain(..) {
            let _ = w.send(Err(why.clone()));
        }
        let unmutes = t.mute.waits.drain().map(|(_, w)| w.tx);
        for tx in t.dup_waiters.drain(..).chain(t.dup_next.drain(..).map(|(_, tx)| tx)).chain(unmutes) {
            let _ = tx.send(Err(why.clone()));
        }
        if let Ok(mut g) = self.sink.senders.write() {
            for s in &t.ssrcs {
                g.remove(s);
            }
        }
        let server = t.io.server.lock().map(|s| s.clone()).unwrap_or_default();
        self.mid_release(&server, t.slot);
    }

    pub(super) fn pub_enter(&mut self, id: u64, entry: &'static str, f: impl Fn(&pc::St) -> Option<pc::Step>, cause: &str) {
        let Some(t) = self.pubs.get(&id) else { return };
        let Some(step) = f(&t.st) else {
            self.impossible("PUB", &id.to_string(), t.st.ps.as_str(), entry);
            return;
        };
        self.pub_apply(id, step, cause);
    }

    fn pub_apply(&mut self, id: u64, step: pc::Step, cause: &str) {
        let Some(t) = self.pubs.get(&id) else { return };
        let prev = t.st.ps;
        let nowhere = step.fx.contains(&pc::Fx::app_stopped);
        let plan = pbd::plan(step);
        let half_away = left_half(&t.st, &plan);
        let label = plan.label;
        let Some(t) = self.pubs.get_mut(&id) else { return };
        t.st = plan.state.clone();
        t.half = plan.state.half;
        self.record("PUB", &id.to_string(), prev.as_str(), plan.state.ps.as_str(), label, cause);
        for tx in &plan.send {
            match tx {
                pc::Tx::PublishTracks { action: pc::PublishTracksAction::add, .. } => {
                    if let Some(t) = self.pubs.get_mut(&id) {
                        t.tried = SsrcTry::First;
                        t.fault = None;
                    }
                    self.send_publish(id);
                }
                pc::Tx::PublishTracks { action: pc::PublishTracksAction::remove, .. } => self.send_unpublish(id),
                pc::Tx::TrackSet { duplex } => self.send_track_set(id, *duplex),
            }
        }
        if let Some(t) = self.pubs.get(&id)
            && !t.half
        {
            t.io.half.store(false, Ordering::Release);
        }
        for a in &plan.actions {
            let Some(t) = self.pubs.get(&id) else { break };
            match a {
                pbd::PubAction::GateOpen => {
                    t.io.fresh.store(true, Ordering::Release);
                    t.io.gate.store(true, Ordering::Release);
                }
                pbd::PubAction::GateClose => t.io.gate.store(false, Ordering::Release),
                pbd::PubAction::TransceiverInactive => {}
            }
        }
        if let Some(t) = self.pubs.get(&id) {
            t.io.half.store(t.half, Ordering::Release);
        }
        if half_away {
            self.floor_half_away(id);
        }
        let mut orphan = false;
        for e in &plan.events {
            let Some(t) = self.pubs.get_mut(&id) else { break };
            let (room, track_id) = (t.room.clone(), t.track_id.clone());
            match e {
                pbd::PubEvent::Published => {
                    let tid = track_id.clone().unwrap_or_default();
                    let codec = t.codec.clone();
                    for w in t.waiters.drain(..) {
                        let _ = w.send(Ok((id, tid.clone(), codec.clone())));
                    }
                    self.emit(Event::Published { room, track_id: tid });
                }
                pbd::PubEvent::PublishFailed => {
                    let err = t.fault.clone().map(|f| publish_fault(f, t.tried)).unwrap_or_else(|| Error::sdk("PUBLISH_FAILED", Category::State));
                    let waited = !t.waiters.is_empty();
                    orphan = waited && t.st.ps == pc::PubSt::IDLE;
                    for w in t.waiters.drain(..) {
                        let _ = w.send(Err(err.clone()));
                    }
                    if !waited && err.name == LINK_LOST {
                        self.emit(Event::TrackEnded { room, track_id: track_id.unwrap_or_default(), reason: "link_lost".into() });
                    } else if !waited && err.name == NO_SPEAKING_ROOM {
                        self.emit(Event::TrackEnded { room, track_id: track_id.unwrap_or_default(), reason: ENDED_NOWHERE.into() });
                    } else {
                        self.emit(Event::PublishFailed { room, error: err });
                    }
                }
                pbd::PubEvent::Ended => {
                    for w in t.dup_waiters.drain(..).chain(t.dup_next.drain(..).map(|(_, tx)| tx)) {
                        let _ = w.send(Err(Error::closed("CLOSED")));
                    }
                    self.emit(Event::TrackEnded { room, track_id: track_id.unwrap_or_default(), reason: if nowhere { ENDED_NOWHERE } else { "revoked" }.into() });
                }
                pbd::PubEvent::DuplexApplied => {
                    t.mute.fresh();
                    for w in t.dup_waiters.drain(..) {
                        let _ = w.send(Ok(()));
                    }
                }
                pbd::PubEvent::DuplexFailed => {
                    let up = matches!(t.st.ps, pc::PubSt::REGISTERED | pc::PubSt::SENDING);
                    let err = match t.dup_fault.take() {
                        Some(f) if up || f.category == Category::Closed => f,
                        None if up => Error::sdk("DUPLEX_FAILED", Category::State),
                        _ => Error::closed("CLOSED"),
                    };
                    for w in t.dup_waiters.drain(..) {
                        let _ = w.send(Err(err.clone()));
                    }
                }
            }
        }
        if orphan {
            self.pub_end(id);
            return;
        }
        if plan.seams.iter().any(|s| s.fx == pc::SeamFx::sdp_rebuild) {
            let joined = self.pubs.get(&id).and_then(|t| self.rooms.get(&t.room)).is_some_and(|r| !r.closed && r.st.rs == crate::generated::room_client::RoomSt::JOINED);
            if joined {
                let seated = self.pub_seat(id);
                self.pub_enter(id, "nego", |s| pc::nego(s, seated), "no-sdp");
            } else if let Some(t) = self.pubs.get_mut(&id) {
                t.nego_wait = true;
            }
        }
        if prev != pc::PubSt::REGISTERED && plan.state.ps == pc::PubSt::REGISTERED {
            self.pub_enter(id, "attach", |s| pc::attach(s, true), "pacer");
        }
        if self.pubs.get(&id).is_some_and(|t| forgets(&t.st, !t.waiters.is_empty())) {
            self.pub_end(id);
        }
        let next = self.pubs.get_mut(&id).filter(|t| !t.st.dset).map(|t| std::mem::take(&mut t.dup_next)).unwrap_or_default();
        for (half, tx) in next {
            self.set_duplex(id, half, tx);
        }
    }

    fn pub_end(&mut self, id: u64) {
        let why = self.pubs.get(&id).and_then(|t| t.fault.clone()).unwrap_or_else(|| Error::closed("CLOSED"));
        self.pub_forget(id, &why);
    }

    fn send_publish(&mut self, id: u64) {
        let Some(t) = self.pubs.get(&id) else { return };
        let Some(join_id) = self.rooms.get(&t.room).and_then(|r| self.jids.str(r.st.jid)).map(str::to_string) else { return };
        let video = t.kind == Kind::Video;
        let x = ext_ids(video, t.simulcast);
        let some = |id: u8| (id != 0).then_some(id);
        let (mid_ext, level_ext, rid_ext, rrid_ext, twcc_ext) = (some(x.mid), some(x.audio_level), some(x.rid), some(x.rrid), some(x.twcc));
        let track = PublishTrack {
            kind: t.kind,
            ssrc: t.ssrc,
            mid: t.slot.map(|m| m.to_string()).unwrap_or_default(),
            codec: Some(t.codec.clone()),
            fmtp: t.fmtp.clone(),
            pt: t.pt,
            rtx_pt: t.rtx.map(|r| r.1),
            red_pt: None,
            rtx_ssrc: if t.simulcast { None } else { t.rtx.map(|r| r.0) },
            source: if video { Some(Source::Camera) } else { None },
            duplex: Some(if t.half { Duplex::Half } else { Duplex::Full }),
            simulcast: if video { Some(t.simulcast) } else { None },
        };
        let body = PublishTracksReq::Add {
            action: Some(PublishTracksReqAddAction::Add),
            join_id: join_id.clone(),
            room_id: t.room.clone(),
            tracks: vec![track],
            twcc_extmap_id: twcc_ext,
            rid_extmap_id: rid_ext,
            repair_rid_extmap_id: rrid_ext,
            mid_extmap_id: mid_ext,
            audio_level_extmap_id: level_ext,
            dd_extmap_id: None,
        };
        let pid = t.st.req;
        let at = PubAt { join: Some(join_id), ..standing(t) };
        if let Ok(v) = serde_json::to_value(&body) {
            self.request(Op::PublishTracks, v, Purpose::Publish { track: id, pid, at });
        }
    }

    fn send_unpublish(&mut self, id: u64) {
        let Some(t) = self.pubs.get_mut(&id) else { return };
        let Some((tid, at)) = t.undo.take().or_else(|| t.track_id.clone().map(|x| (x, standing(t)))) else { return };
        self.unpublish_at(tid, at);
    }

    fn unpublish_at(&mut self, track_id: String, at: PubAt) {
        let joined: Vec<&str> = self.rooms.values().filter(|r| !r.closed && r.st.rs == crate::generated::room_client::RoomSt::JOINED && r.sfu.as_deref() == Some(at.server.as_str())).map(|r| r.id.as_str()).collect();
        let join_of = |room: &str| self.rooms.get(room).and_then(|r| self.jids.str(r.st.jid)).map(str::to_string);
        let stayed = joined.contains(&at.room.as_str()) && (at.join.is_none() || at.join == join_of(&at.room));
        let Some(room) = remove_room(&at, stayed).map(str::to_string) else {
            self.strand(track_id, at);
            return;
        };
        let Some(join_id) = join_of(&room) else { return };
        let body = PublishTracksReq::Remove { action: PublishTracksReqRemoveAction::Remove, room_id: room, join_id, track_ids: vec![track_id.clone()] };
        if let Ok(v) = serde_json::to_value(&body) {
            self.request(Op::PublishTracks, v, Purpose::Unpublish { track_id, at });
        }
    }

    fn strand(&mut self, track_id: String, at: PubAt) {
        if self.aff.wait != ac::AffWait::NONE {
            self.stranded.push((track_id, at));
        }
    }

    fn unpublish_stranded(&mut self, to: &str) {
        let server = self.rooms.get(to).and_then(|r| r.sfu.clone());
        for (track_id, at) in std::mem::take(&mut self.stranded) {
            if server.as_ref() == Some(&at.server) && !self.claimed(&track_id, &at) {
                self.unpublish_at(track_id, PubAt { room: to.to_string(), join: None, ..at });
            }
        }
    }

    fn claimed(&self, track_id: &str, at: &PubAt) -> bool {
        self.pubs.values().any(|t| t.track_id.as_deref() == Some(track_id))
            || self.sig.pending().any(|q| match q {
                Purpose::Publish { at: sent, .. } => sent.mid == at.mid && sent.server == at.server,
                Purpose::Unpublish { track_id: x, .. } => x == track_id,
                _ => false,
            })
    }

    pub(super) fn unpublish_reply(&mut self, track_id: String, at: PubAt, o: &Outcome) {
        if matches!(o, Outcome::Expired) {
            self.unpublish_at(track_id, at);
        }
    }

    fn send_track_set(&mut self, id: u64, d: pc::Duplex) {
        let Some(t) = self.pubs.get(&id) else { return };
        let Some(tid) = t.track_id.clone() else { return };
        let Some(join_id) = self.rooms.get(&t.room).and_then(|r| self.jids.str(r.st.jid)).map(str::to_string) else { return };
        let req = TrackSetReq { room_id: t.room.clone(), join_id, track_id: Some(tid), ssrc: None, muted: None, duplex: Some(if d == pc::Duplex::half { Duplex::Half } else { Duplex::Full }) };
        self.request(Op::TrackSet, super::to_body(&req), Purpose::TrackSet { track: id });
    }

    pub(super) fn publish_reply(&mut self, id: u64, pid: i64, at: PubAt, o: Outcome) {
        let m = match o {
            Outcome::Ok(b) => {
                let stood = b.get("tracks").and_then(Value::as_array).and_then(|a| a.iter().find(|x| x.get("mid").and_then(Value::as_str) == Some(at.mid.as_str()))).and_then(|x| x.get("track_id")).and_then(Value::as_str).map(str::to_string);
                let Some(t) = self.pubs.get_mut(&id) else {
                    if let Some(x) = stood {
                        self.unpublish_at(x, at);
                    }
                    return;
                };
                if t.st.ps == pc::PubSt::STAGED && !t.st.nego && t.st.want && t.st.req == pid {
                    t.mute.fresh();
                    t.track_id = stood;
                } else {
                    t.undo = stood.map(|x| (x, at));
                }
                pc::PubResMsg { action: Some(pc::PubAction::add), code: 0, part: pc::Part::res, pid }
            }
            Outcome::Fail(b) => {
                let code = b.get("code").and_then(Value::as_i64).unwrap_or(5003);
                let Some(t) = self.pubs.get_mut(&id) else { return };
                let current = t.st.ps == pc::PubSt::STAGED && !t.st.nego && t.st.req == pid;
                if current && on_pub_fail(code, t.tried, t.simulcast) == OnPubFail::Reissue && self.pub_reissue(id) {
                    return;
                }
                if let Some(t) = self.pubs.get_mut(&id) {
                    t.fault = Some(Error::from_failure(&b));
                }
                pc::PubResMsg { action: None, code, part: pc::Part::fail, pid }
            }
            Outcome::Expired => {
                let Some(t) = self.pubs.get_mut(&id).filter(|t| t.st.req == pid) else { return };
                t.fault = Some(Error::closed(REQ_EXPIRED));
                self.pub_enter(id, "reqExpired", pc::req_expired, "T-req");
                return;
            }
            Outcome::Transport | Outcome::Closed => return,
        };
        let (nowhere, waiting) = (self.nowhere(), self.pubs.get(&id).is_some_and(|t| !t.waiters.is_empty()));
        self.pub_enter(id, "pubRes", |s| Some(pc::pub_res(s, &m, nowhere, waiting)), if m.part == pc::Part::res { "PUBLISH_TRACKS.res" } else { "PUBLISH_TRACKS.fail" });
        if let Some(t) = self.pubs.get_mut(&id) {
            t.undo = None;
        }
        self.mute_tell(id);
    }

    pub(super) fn track_set_reply(&mut self, id: u64, o: Outcome) {
        let same_session = !matches!(o, Outcome::Transport);
        let m = match o {
            Outcome::Ok(b) => pc::SetDuplexResMsg {
                duplex: b.get("duplex").and_then(Value::as_str).and_then(pc::Duplex::parse),
                noop: b.get("noop").and_then(Value::as_bool).unwrap_or(false),
                part: pc::Part::res,
            },
            Outcome::Fail(b) => {
                if let Some(t) = self.pubs.get_mut(&id) {
                    t.dup_fault = Some(Error::from_failure(&b));
                }
                pc::SetDuplexResMsg { duplex: None, noop: false, part: pc::Part::fail }
            }
            Outcome::Expired => {
                if let Some(t) = self.pubs.get_mut(&id) {
                    t.dup_fault = Some(Error::closed(REQ_EXPIRED));
                }
                self.pub_enter(id, "reqExpired", pc::req_expired, "T-req");
                self.mute_tell(id);
                return;
            }
            Outcome::Transport => {
                let why = self.drop_fault();
                if let Some(t) = self.pubs.get_mut(&id) {
                    t.dup_fault = Some(why);
                }
                pc::SetDuplexResMsg { duplex: None, noop: false, part: pc::Part::fail }
            }
            Outcome::Closed => return,
        };
        self.pub_enter(id, "setDuplexRes", |s| Some(pc::set_duplex_res(s, &m)), "TRACK_SET");
        if same_session {
            self.mute_tell(id);
        }
    }

    pub(super) fn set_muted(&mut self, id: u64, muted: bool, tx: oneshot::Sender<Result<(), Error>>) {
        let refused = match self.pubs.get(&id) {
            None => Some("NO_TRACK"),
            Some(t) if t.half => Some("STATE_HALF_DUPLEX_NO_MUTE"),
            Some(t) if t.track_id.is_none() => Some("NOT_PUBLISHED"),
            Some(_) => None,
        };
        if let Some(name) = refused {
            let _ = tx.send(Err(Error::sdk(name, Category::State)));
        } else if muted {
            self.mute_now(id);
            let _ = tx.send(Ok(()));
        } else {
            self.unmute(id, tx);
        }
    }

    fn mute_now(&mut self, id: u64) {
        if let Some(t) = self.pubs.get_mut(&id) {
            t.mute.presses += 1;
            t.io.muted.store(true, Ordering::Release);
        }
        self.mute_tell(id);
    }

    fn unmute(&mut self, id: u64, tx: oneshot::Sender<Result<(), Error>>) {
        let Some(seq) = self.mute_send(id, false) else {
            let _ = tx.send(Err(Error::sdk("NOT_PUBLISHED", Category::State)));
            return;
        };
        if let Some(t) = self.pubs.get_mut(&id) {
            t.mute.waits.insert(seq, Unmute { presses: t.mute.presses, tx });
        }
    }

    fn mute_tell(&mut self, id: u64) {
        let Some(t) = self.pubs.get(&id) else { return };
        let want = t.io.muted.load(Ordering::Acquire);
        let published = matches!(t.st.ps, pc::PubSt::REGISTERED | pc::PubSt::SENDING);
        let opening = t.mute.waits.values().any(|w| w.presses == t.mute.presses);
        if published && !t.half && !t.st.dset && !opening && t.mute.told != Some(want) {
            self.mute_send(id, want);
        }
    }

    fn mute_send(&mut self, id: u64, muted: bool) -> Option<u64> {
        let t = self.pubs.get(&id)?;
        let track_id = t.track_id.clone()?;
        let join_id = self.rooms.get(&t.room).and_then(|r| self.jids.str(r.st.jid)).map(str::to_string)?;
        let req = TrackSetReq { room_id: t.room.clone(), join_id, track_id: Some(track_id), ssrc: None, muted: Some(muted), duplex: None };
        let t = self.pubs.get_mut(&id)?;
        t.mute.seq += 1;
        t.mute.told = Some(muted);
        let seq = t.mute.seq;
        self.request(Op::TrackSet, super::to_body(&req), Purpose::Mute { track: id, seq });
        Some(seq)
    }

    pub(super) fn mute_reply(&mut self, id: u64, seq: u64, o: Outcome) {
        let r = match o {
            Outcome::Ok(_) => Ok(()),
            Outcome::Fail(b) => Err(Error::from_failure(&b)),
            Outcome::Expired => Err(Error::closed(REQ_EXPIRED)),
            Outcome::Transport | Outcome::Closed => Err(self.drop_fault()),
        };
        let Some(t) = self.pubs.get_mut(&id) else { return };
        if r.is_err() && seq == t.mute.seq {
            t.mute.told = None;
        }
        if let Err(e) = &r {
            self.log.emit(crate::log::Line::new(crate::log::Kind::Diag).spec("SD-IMPL-PUB-API").key("in.publish", id).key("in.name", &e.name).msg("mute notice failed - told again after the session is back"));
        }
        let Some(w) = t.mute.waits.remove(&seq) else { return };
        if r.is_ok() && w.presses == t.mute.presses {
            t.io.muted.store(false, Ordering::Release);
        }
        let _ = w.tx.send(r);
    }

    pub(super) fn set_duplex(&mut self, id: u64, half: bool, tx: oneshot::Sender<Result<(), Error>>) {
        let Some(t) = self.pubs.get_mut(&id) else {
            let _ = tx.send(Err(Error::sdk("NO_TRACK", Category::State)));
            return;
        };
        if t.st.dset {
            t.dup_next.push((half, tx));
            return;
        }
        t.dup_waiters.push(tx);
        t.dup_fault = None;
        let d = if half { pc::Duplex::half } else { pc::Duplex::full };
        self.pub_enter(id, "setDuplex", |s| pc::set_duplex(s, d), "app");
    }

    pub(super) fn floor_to_pub(&mut self, room: &str, open: bool) {
        let ids: Vec<u64> = self.pubs.values().filter(|t| t.room == room && t.half).map(|t| t.id).collect();
        for id in ids {
            if open {
                self.pub_enter(id, "floorOpen", |s| Some(pc::floor_open(s)), "mic.open");
            } else {
                self.pub_enter(id, "floorClose", |s| Some(pc::floor_close(s)), "mic.close");
            }
        }
    }

    fn floor_half_away(&mut self, id: u64) {
        let Some(server) = self.pubs.get(&id).and_then(|t| t.io.server.lock().ok().map(|s| s.clone())) else { return };
        let rooms: Vec<String> = self.rooms.iter().filter(|(_, r)| r.sfu.as_deref() == Some(server.as_str()) && floor_engaged(r.flr.cs)).map(|(k, _)| k.clone()).collect();
        for room in rooms {
            self.floor_enter(&room, "release", fc::release, "half_away");
        }
    }

    pub(super) fn rtp_tx(&mut self, id: u64) {
        let Some(t) = self.pubs.get(&id) else { return };
        if t.half {
            let room = t.room.clone();
            self.floor_enter(&room, "rtpTx", |s| Some(fc::rtp_tx(s)), "pacer");
        }
    }

    pub(super) fn pub_room_gone(&mut self, room: &str, again: bool, cause: &str) {
        let gone: Vec<(u64, Option<(String, PubAt)>)> = self
            .pubs
            .values()
            .filter(|t| t.room == room)
            .map(|t| {
                let stood = !again && matches!(t.st.ps, pc::PubSt::REGISTERED | pc::PubSt::SENDING);
                (t.id, t.track_id.clone().filter(|_| stood).map(|x| (x, standing(t))))
            })
            .collect();
        for (id, stood) in gone {
            self.pub_nowhere(id, |s| Some(pc::room_gone(s, again)), "roomGone", cause);
            if let Some((track_id, at)) = stood {
                self.strand(track_id, at);
            }
        }
    }

    fn pub_route(&mut self, to: &str) {
        let Some(server) = self.rooms.get(to).and_then(|r| r.sfu.clone()) else { return };
        for t in self.pubs.values_mut().filter(|t| !t.st.mv) {
            if t.io.server.lock().is_ok_and(|s| *s == server) {
                t.room = to.to_string();
            }
        }
    }

    fn pub_no_room(&mut self) {
        self.stranded.clear();
        let ids: Vec<u64> = self.pubs.keys().copied().collect();
        for id in ids {
            self.pub_nowhere(id, |s| Some(pc::no_room(s)), "noRoom", "affiliation");
        }
    }

    fn pub_nowhere(&mut self, id: u64, f: impl Fn(&pc::St) -> Option<pc::Step>, entry: &'static str, cause: &str) {
        if let Some(t) = self.pubs.get_mut(&id) {
            t.fault = Some(Error::sdk(NO_SPEAKING_ROOM, Category::State));
        }
        self.pub_enter(id, entry, f, cause);
        if let Some(t) = self.pubs.get_mut(&id) {
            t.fault = None;
        }
    }

    fn nowhere(&self) -> bool {
        self.aff.r#pub == "NONE" && self.aff.want == "NONE" && self.aff.back == "NONE"
    }

    pub(super) fn pub_reregister_all(&mut self) {
        let ids: Vec<u64> = self.pubs.keys().copied().collect();
        let nowhere = self.nowhere();
        for id in ids {
            self.pub_enter(id, "reregister", |s| Some(pc::reregister(s, nowhere)), "rebuild");
        }
    }

    pub(super) fn pub_room_joined(&mut self, room: &str) {
        let ids: Vec<u64> = self.pubs.values().filter(|t| t.room == room && t.nego_wait).map(|t| t.id).collect();
        for id in ids {
            if let Some(t) = self.pubs.get_mut(&id) {
                t.nego_wait = false;
            }
            let seated = self.pub_seat(id);
            self.pub_enter(id, "nego", |s| pc::nego(s, seated), "room_joined");
        }
    }

    fn pub_seat(&mut self, id: u64) -> bool {
        let Some(t) = self.pubs.get(&id) else { return false };
        let Some(server) = self.rooms.get(&t.room).and_then(|r| r.sfu.clone()) else { return t.slot.is_some() };
        let old = t.io.server.lock().map(|s| s.clone()).unwrap_or_default();
        if old == server && t.slot.is_some() {
            return true;
        }
        let (kind, simulcast, held, codec) = (t.kind, t.simulcast, t.slot, t.codec.clone());
        let recv = self.recv_mids(&server);
        let slot = reseat(&mut self.pub_mids, &old, held, &server, Want { kind, simulcast, codec: &codec }, &recv);
        let Some(t) = self.pubs.get_mut(&id) else { return false };
        t.slot = slot;
        if let Ok(mut g) = t.io.server.lock() {
            g.clone_from(&server);
        }
        let Some(mid) = slot.map(|m| m.to_string()) else {
            t.fault = Some(mid_exhausted());
            return false;
        };
        let senders = self.sink.senders.read().map(|g| t.ssrcs.iter().filter_map(|x| g.get(x).cloned()).collect::<Vec<_>>()).unwrap_or_default();
        for st in senders {
            if let Ok(mut st) = st.lock() {
                st.rebind(mid.clone());
            }
        }
        if old == server {
            return true;
        }
        let twcc = ext_id(URI_TWCC).unwrap_or(0);
        if twcc != 0
            && let Some(o) = self.pub_outs.read().ok().and_then(|g| g.get(&server).and_then(|s| s.get().cloned()))
        {
            o.set_twcc(twcc);
        }
        self.log.emit(crate::log::Line::new(crate::log::Kind::Diag).spec("SD-IMPL-PUB-API").key("in.publish", id).key("in.from_server", &old).key("in.to_server", &server).key("in.mid", &mid).msg("publish rebound to another server"));
        true
    }

    pub(super) fn pub_server(&mut self, server: &str, up: bool) {
        let ids: Vec<u64> = self.pubs.values().filter(|t| t.io.server.lock().is_ok_and(|s| *s == server)).map(|t| t.id).collect();
        for id in ids {
            if up {
                let nowhere = self.nowhere();
                self.pub_enter(id, "reregister", |s| Some(pc::reregister(s, nowhere)), "rebuild_server");
            } else {
                let why = self.drop_fault();
                let Some(t) = self.pubs.get_mut(&id) else { continue };
                let waiting = !t.waiters.is_empty();
                t.fault = Some(why);
                self.pub_enter(id, "dropServer", |s| Some(pc::drop_server(s, waiting)), "drop_server");
                if let Some(t) = self.pubs.get_mut(&id) {
                    t.fault = None;
                }
            }
        }
    }

    pub(super) fn pub_link_lost(&mut self, server: &str) {
        let ids: Vec<u64> = self.pubs.values().filter(|t| t.io.server.lock().is_ok_and(|s| *s == server)).map(|t| t.id).collect();
        for id in ids {
            if let Some(t) = self.pubs.get_mut(&id) {
                t.fault = Some(Error::closed(LINK_LOST));
            }
            self.pub_enter(id, "linkLost", |s| Some(pc::link_lost(s)), "link_lost");
        }
    }

    pub(super) fn pub_resume_check(&mut self, body: &Value) {
        let list: Vec<crate::generated::ws_wire::Publication> = body.get("publications").cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        let ids: Vec<(u64, bool, bool)> = self
            .pubs
            .values()
            .map(|t| {
                let p = t.track_id.as_ref().and_then(|x| list.iter().find(|p| &p.track_id == x));
                (t.id, p.is_some(), p.is_some_and(|p| p.duplex == Duplex::Half))
            })
            .collect();
        for (id, listed, shalf) in ids {
            self.pub_enter(id, "resumeCheck", |s| Some(pc::resume_check(s, listed, shalf)), "RESUME");
            self.mute_tell(id);
        }
        for p in list {
            let Some(server) = self.rooms.get(&p.room_id).and_then(|r| r.sfu.clone()) else { continue };
            let at = PubAt { server, room: p.room_id, join: None, mid: p.mid };
            if !self.claimed(&p.track_id, &at) {
                self.unpublish_at(p.track_id, at);
            }
        }
    }

    pub(super) fn pub_revoked(&mut self, track_ids: &[String]) {
        let ids: Vec<u64> = self.pubs.values().filter(|t| t.track_id.as_ref().is_some_and(|x| track_ids.contains(x))).map(|t| t.id).collect();
        for id in ids {
            self.pub_enter(id, "revoked", |s| Some(pc::revoked(s, &pc::RevokedMsg {})), "TRACK_EVENT.remove");
        }
    }

    pub(super) fn pli_in(&mut self, ssrc: u32) {
        if let Some(t) = self.pubs.values().find(|t| t.ssrcs.contains(&ssrc)) {
            let layer = if t.simulcast { t.ssrcs.iter().position(|x| *x == ssrc).map(|k| k as u8) } else { None };
            self.emit(Event::KeyframeRequested { room: t.room.clone(), track_id: t.track_id.clone().unwrap_or_default(), layer });
        }
    }


    pub(super) fn ptt_press(&mut self, room: &str, priority: u8) -> Result<(), Error> {
        let Some(r) = self.rooms.get(room) else {
            return Err(Error::sdk("NOT_JOINED", Category::State));
        };
        let link = r.sfu.as_ref().and_then(|s| self.links.get(s));
        if link.is_some_and(super::Link::lost) {
            return Err(Error::closed(LINK_LOST));
        }
        if r.rebuilding || link.is_some_and(super::Link::recovering) {
            return Err(Error::sdk("STATE_RECOVERING", Category::State));
        }
        self.floor_enter(room, "press", |s| Some(fc::press(s, i64::from(priority))), "app");
        Ok(())
    }

    pub(super) fn ptt_release(&mut self, room: &str) -> Result<(), Error> {
        if !self.rooms.contains_key(room) {
            return Err(Error::sdk("NOT_JOINED", Category::State));
        }
        self.floor_enter(room, "release", fc::release, "app");
        Ok(())
    }


    pub(super) fn aff_enter(&mut self, entry: &'static str, f: impl Fn(&ac::St) -> Option<ac::Step>, cause: &str) {
        let Some(step) = f(&self.aff) else {
            self.impossible("AFF", "session", &self.aff.r#pub, entry);
            return;
        };
        let prev = self.aff.r#pub.clone();
        let plan = ab::plan(step);
        let check = matches!(entry, "resumeCheck" | "implicit");
        self.aff = plan.state.clone();
        self.record("AFF", "session", &prev, &self.aff.r#pub.clone(), plan.label, cause);
        for tx in &plan.send {
            match tx {
                ac::Tx::Affiliation { pub_select, pub_deselect } => self.send_affiliation(pub_select.clone(), pub_deselect.clone(), check && pub_select.is_none()),
            }
        }
        for sm in &plan.seams {
            match sm.fx {
                ac::SeamFx::floor_pub_select => {
                    let r = self.aff.r#pub.clone();
                    if self.rooms.contains_key(&r) {
                        self.floor_enter(&r, "pubSelect", |s| Some(fc::pub_select(s)), "affiliation");
                    }
                }
                ac::SeamFx::floor_pub_away => {
                    if self.rooms.contains_key(&prev) {
                        self.floor_enter(&prev, "pubAway", |s| Some(fc::pub_away(s)), "affiliation");
                    }
                }
                ac::SeamFx::pub_move_out => {
                    let tgt = if self.aff.want != "NONE" { self.aff.want.clone() } else { self.aff.r#pub.clone() };
                    let tsfu = self.rooms.get(&tgt).and_then(|r| r.sfu.clone());
                    let ids: Vec<u64> = self
                        .pubs
                        .values()
                        .filter(|t| move_out_here(self.rooms.get(&t.room).and_then(|r| r.sfu.as_deref()), tsfu.as_deref()))
                        .map(|t| t.id)
                        .collect();
                    for id in ids {
                        self.pub_enter(id, "moveOut", |s| Some(pc::move_out(s, true)), "affiliation");
                    }
                }
                ac::SeamFx::pub_move_in => {
                    let to = self.aff.r#pub.clone();
                    let ids: Vec<u64> = self.pubs.values().filter(|t| t.st.mv || awaits_room(&t.st)).map(|t| t.id).collect();
                    for id in ids {
                        if self.rooms.contains_key(&to)
                            && let Some(t) = self.pubs.get_mut(&id)
                        {
                            t.room = to.clone();
                        }
                        self.pub_seat(id);
                        let gone = self.pub_link_gone(id);
                        self.pub_enter(id, "moveIn", |s| Some(pc::move_in(s, gone)), "affiliation");
                    }
                    self.unpublish_stranded(&to);
                }
                ac::SeamFx::pub_no_room => self.pub_no_room(),
            }
        }
        for e in &plan.events {
            match e {
                ab::AffEvent::SpeakingRoom => {
                    let room = (self.aff.r#pub != "NONE").then(|| self.aff.r#pub.clone());
                    if let Some(to) = &room {
                        self.pub_route(to);
                    }
                    self.emit(Event::SpeakingRoom { room });
                }
                ab::AffEvent::SpeakingRoomFailed => {
                    let why = self.aff_fault.take().unwrap_or_else(|| Error::sdk("AFFILIATION_FAILED", Category::State));
                    for w in self.aff_waiters.drain(..) {
                        let _ = w.send(Err(why.clone()));
                    }
                }
            }
        }
        if self.aff.wait == ac::AffWait::NONE {
            for w in self.aff_waiters.drain(..) {
                let _ = w.send(Ok(()));
            }
        }
    }

    fn send_affiliation(&mut self, sel: Option<String>, desel: Option<String>, stray: bool) {
        let jid = |c: &Core, r: &Option<String>| r.as_ref().and_then(|r| c.rooms.get(r)).and_then(|x| c.jids.str(x.st.jid)).map(str::to_string);
        let body = AffiliationReq { pub_select_join_id: jid(self, &sel), pub_deselect_join_id: jid(self, &desel), pub_select: sel.clone(), pub_deselect: desel.clone(), change_id: None };
        let server = sel.as_ref().or(desel.as_ref()).and_then(|r| self.rooms.get(r)).and_then(|r| r.sfu.clone());
        if let Ok(v) = serde_json::to_value(&body) {
            self.request(Op::Affiliation, v, Purpose::Affiliation { server, stray });
        }
    }

    pub(super) fn affiliation_reply(&mut self, server: Option<String>, stray: bool, o: Outcome) {
        let (ok, p) = match &o {
            Outcome::Ok(b) => (true, serde_json::from_value::<AffiliationRes>(b.clone()).ok().and_then(|x| x.pub_room)),
            Outcome::Fail(_) | Outcome::Expired | Outcome::Transport | Outcome::Closed => (false, None),
        };
        self.aff_fault = match &o {
            Outcome::Ok(_) => None,
            Outcome::Fail(b) => Some(Error::from_failure(b)),
            Outcome::Expired => Some(Error::closed(REQ_EXPIRED)),
            Outcome::Transport | Outcome::Closed => Some(self.drop_fault()),
        };
        let p = str_or_none(p.as_deref());
        let sfu_of = |c: &Core, r: &str| c.rooms.get(r).and_then(|x| x.sfu.clone());
        let on_pub = server.is_some() && sfu_of(self, &self.aff.r#pub) == server;
        let on_want = server.is_some() && sfu_of(self, &self.aff.want) == server;
        let p_in = self.rooms.contains_key(&p);
        self.aff_enter("res", |s| Some(ac::res(s, ok, &p, on_pub, on_want, p_in, stray)), if ok { "AFFILIATION.res" } else { "AFFILIATION.fail" });
        self.aff_fault = None;
    }

    pub(super) fn aff_resume_check(&mut self, body: &Value) {
        let Some(listed) = body.get("pub_rooms").cloned().and_then(|v| serde_json::from_value::<Vec<String>>(v).ok()) else { return };
        let servers: std::collections::BTreeSet<String> = self.rooms.values().filter(|r| !r.closed && r.st.rs == crate::generated::room_client::RoomSt::JOINED).filter_map(|r| r.sfu.clone()).collect();
        for server in servers {
            let on = |c: &Core, r: &str| c.rooms.get(r).is_some_and(|x| x.sfu.as_ref() == Some(&server));
            let p = str_or_none(listed.iter().find(|r| on(self, r)).map(String::as_str));
            let on_pub = on(self, &self.aff.r#pub);
            self.aff_enter("resumeCheck", |s| Some(ac::resume_check(s, &p, on_pub)), "RESUME");
        }
    }

    pub(super) fn join_speaking(&mut self, room: String, tx: oneshot::Sender<Result<(), Error>>) {
        if self.rooms.get(&room).is_some_and(|r| !r.closed) {
            return self.set_speaking_room(room, tx);
        }
        let r = room.clone();
        if self.aff.r#pub == "NONE" && ac::join_select(&self.aff, &r).is_some() {
            self.aff_enter("joinSelect", |s| ac::join_select(s, &r), "app");
            self.join_mode = Some((room.clone(), true));
        } else {
            self.join_mode = Some((room.clone(), false));
        }
        self.join(room, tx);
    }

    pub(super) fn set_speaking_room(&mut self, room: String, tx: oneshot::Sender<Result<(), Error>>) {
        if !self.rooms.contains_key(&room) {
            let _ = tx.send(Err(Error::sdk("NOT_JOINED", Category::State)));
            return;
        }
        if self.aff.r#pub == room {
            let _ = tx.send(Ok(()));
            return;
        }
        let same = self.rooms.get(&room).and_then(|r| r.sfu.clone()) == self.rooms.get(&self.aff.r#pub).and_then(|r| r.sfu.clone());
        self.aff_waiters.push(tx);
        self.aff_enter("select", |s| ac::select(s, &room, same), "app");
    }

    pub(super) fn aff_implicit(&mut self, room: &str, sel: bool, pub_room: Option<String>) {
        let p = str_or_none(pub_room.as_deref());
        let server = self.rooms.get(room).and_then(|r| r.sfu.clone());
        let on_pub = server.is_some() && self.rooms.get(&self.aff.r#pub).and_then(|r| r.sfu.clone()) == server;
        let p_in = self.rooms.contains_key(&p);
        let r = room.to_string();
        self.aff_enter("implicit", |s| Some(ac::implicit(s, &r, sel, &p, on_pub, p_in)), "ROOM_JOIN.res");
    }


    pub(super) fn send_chat(&mut self, space: String, content: String, msg_id: Option<String>, tx: oneshot::Sender<Result<u64, Error>>) {
        let Some(user) = self.user_id.clone() else {
            let _ = tx.send(Err(Error::sdk("NOT_BOUND", Category::State)));
            return;
        };
        let msg_id = msg_id.unwrap_or_else(|| crate::api::new_msg_id(&user));
        self.msg_seq += 1;
        let id = self.msg_seq;
        self.msg_waiters.insert(id, tx);
        if let Ok(v) = serde_json::to_value(MessageReq { space_id: space, msg_id, kind: None, ref_: None, content: Some(content), file: None, keys: None, ext: None }) {
            self.request(Op::Message, v, Purpose::Message { id });
        }
    }

    pub(super) fn message_reply(&mut self, id: u64, o: Outcome) {
        let Some(tx) = self.msg_waiters.remove(&id) else { return };
        let r = match o {
            Outcome::Ok(b) => Ok(b.get("t").and_then(Value::as_u64).unwrap_or_default()),
            Outcome::Fail(b) => Err(Error::from_failure(&b)),
            _ => Err(Error::closed("CLOSED")),
        };
        let _ = tx.send(r);
    }

    pub(super) fn chat_catchup(&mut self, space: Option<String>, t: Option<u64>, tx: oneshot::Sender<Result<u64, Error>>) {
        self.msg_seq += 1;
        let id = self.msg_seq;
        self.msg_waiters.insert(id, tx);
        let mut v = serde_json::Map::new();
        if let Some(s) = space {
            v.insert("space_id".into(), Value::from(s));
        }
        if let Some(t) = t {
            v.insert("t".into(), Value::from(t));
        }
        self.request(Op::Catchup, Value::Object(v), Purpose::Message { id });
    }

    pub(super) fn message_in(&mut self, body: Value) {
        if let Some(e) = chat_event(body, ChatSource::Live) {
            self.emit(e);
        }
    }

    pub(super) fn messages_in(&mut self, body: Value) {
        for e in bundle_events(body) {
            self.emit(e);
        }
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        let rooms = self
            .rooms
            .values()
            .map(|r| RoomView {
                room: r.id.clone(),
                joined: r.st.rs == crate::generated::room_client::RoomSt::JOINED,
                server: r.sfu.clone(),
                speaker: r.flr.shown.clone(),
                ptt: super::room::ptt_info(r),
                permission: r.me.as_ref().and_then(|m| m.permission.clone()),
                published: self.pubs.values().filter(|t| t.room == r.id).filter_map(|t| t.track_id.clone()).collect(),
            })
            .collect();
        Snapshot {
            session: self.last_info.clone(),
            speaking_room: (self.aff.r#pub != "NONE").then(|| self.aff.r#pub.clone()),
            rooms,
            gated: self.pubs.values().map(|t| t.io.gated.load(Ordering::Relaxed)).sum(),
            sent: self.pubs.values().map(|t| t.io.sent.load(Ordering::Relaxed)).sum(),
        }
    }
}

fn chat_event(mut v: Value, source: ChatSource) -> Option<Event> {
    let kind = v.get("kind").and_then(Value::as_str).map(str::to_string);
    if let Some(o) = v.as_object_mut() {
        o.remove("kind");
    }
    let m = serde_json::from_value::<ChatMessage>(v).ok()?;
    Some(Event::Chat {
        space: m.space_id,
        msg_id: m.msg_id,
        user_id: m.user_id,
        t: m.t,
        content: m.content,
        kind,
        target: m.target,
        reply_to: m.ref_,
        keys: m.keys,
        ext: m.ext,
        source,
    })
}

fn bundle_events(body: Value) -> Vec<Event> {
    let source = if body.get("live").and_then(Value::as_bool) == Some(true) { ChatSource::Live } else { ChatSource::Catchup };
    let list = body.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    list.into_iter().filter_map(|m| chat_event(m, source)).collect()
}

pub(crate) fn move_out_here(track_sfu: Option<&str>, target_sfu: Option<&str>) -> bool {
    matches!((track_sfu, target_sfu), (Some(a), Some(b)) if a != b)
}

fn left_half(prev: &pc::St, plan: &pbd::Plan) -> bool {
    prev.half && !plan.state.half && plan.events.contains(&pbd::PubEvent::DuplexApplied)
}

fn floor_engaged(cs: fc::CState) -> bool {
    matches!(cs, fc::CState::PREQ | fc::CState::PERM | fc::CState::QUEUED)
}

#[cfg(test)]
mod half_away_test {
    use super::{fc, floor_engaged, left_half, pbd, pc};

    fn sending(half: bool) -> pc::St {
        pc::St { ps: if half { pc::PubSt::REGISTERED } else { pc::PubSt::SENDING }, half, ..pc::initial() }
    }

    fn leaves(from: &pc::St, to: pc::Duplex, part: pc::Part) -> bool {
        let asked = pc::set_duplex(from, to).unwrap_or_else(|| panic!("받는 상태 밖: {:?}", from.ps)).s;
        let res = pc::set_duplex_res(&asked, &pc::SetDuplexResMsg { duplex: Some(to), noop: false, part });
        left_half(&asked, &pbd::plan(res))
    }

    #[test]
    fn only_an_applied_half_to_full_switch_leaves_the_floor() {
        assert!(leaves(&sending(true), pc::Duplex::full, pc::Part::res), "반이중 → 전이중이 적용되면 서버는 통지 없이 거둔다(연:FLR.S.ws.half_away)");
        assert!(!leaves(&sending(true), pc::Duplex::full, pc::Part::fail), "거절된 전환은 발언권을 그대로 둔다");
        assert!(!leaves(&sending(false), pc::Duplex::half, pc::Part::res), "전이중 → 반이중은 발언권과 상관없다");
        let resumed = pc::resume_check(&sending(true), true, false);
        let sent = resumed.out.clone();
        assert!(!left_half(&sending(true), &pbd::plan(resumed)), "이어받아 보니 서버만 전이중이면 단말의 반이중이 남는다(연:RULE-SES-RESUME-APP-VALUE)");
        assert_eq!(sent, vec![pc::Tx::TrackSet { duplex: pc::Duplex::half }], "서버를 단말 값으로 맞춘다");
    }

    #[test]
    fn a_floor_already_idle_or_releasing_is_left_alone() {
        let engaged: Vec<_> = fc::CState::ALL.iter().copied().filter(|c| floor_engaged(*c)).collect();
        assert_eq!(engaged, vec![fc::CState::PREQ, fc::CState::PERM, fc::CState::QUEUED]);
    }
}

#[cfg(test)]
mod silent_test {
    use super::*;

    #[test]
    fn a_mute_holds_only_while_the_track_is_full_duplex() {
        for (gate, muted, half, silent) in [(true, false, false, false), (true, true, false, true), (true, true, true, false), (true, false, true, false), (false, false, true, true), (false, true, true, true), (false, false, false, true)] {
            let io = TrackIo { gate: AtomicBool::new(gate), muted: AtomicBool::new(muted), half: AtomicBool::new(half), fresh: AtomicBool::new(false), gated: AtomicU64::new(0), sent: AtomicU64::new(0), qa_dropped: AtomicU64::new(0), server: Mutex::new(String::new()) };
            assert_eq!(io.silent(), silent, "게이트 {gate} · 음소거 {muted} · 반이중 {half}");
        }
    }
}

#[cfg(test)]
mod move_out_test {
    #[test]
    fn move_out_takes_tracks_off_other_servers_only() {
        assert!(super::move_out_here(Some("sfu-a"), Some("sfu-b")));
        assert!(!super::move_out_here(Some("sfu-b"), Some("sfu-b")), "고른 방의 서버 트랙은 그대로 — 반이중이 둘이 되지 않는다");
        assert!(!super::move_out_here(None, Some("sfu-b")), "서버를 모르는 트랙은 내리지 않는다");
        assert!(!super::move_out_here(Some("sfu-a"), None), "고른 방의 서버를 모르면 내리지 않는다");
    }
}

#[cfg(test)]
mod chat_source_test {
    use super::*;
    use serde_json::json;

    fn msg(id: &str, t: u64) -> Value {
        json!({ "space_id": "S", "msg_id": id, "user_id": "u2", "t": t, "content": "x" })
    }

    fn sources(es: &[Event]) -> Vec<(String, ChatSource)> {
        es.iter()
            .filter_map(|e| match e {
                Event::Chat { msg_id, source, .. } => Some((msg_id.clone(), *source)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn bundle_source_follows_live_field() {
        let live = bundle_events(json!({ "live": true, "messages": [msg("a", 1), msg("b", 2)] }));
        assert_eq!(sources(&live), vec![("a".into(), ChatSource::Live), ("b".into(), ChatSource::Live)], "혼잡할 때 묶인 실시간은 Live");
        let catchup = bundle_events(json!({ "messages": [msg("c", 3)] }));
        assert_eq!(sources(&catchup), vec![("c".into(), ChatSource::Catchup)], "live 칸 없는 묶음은 Catchup");
        let off = bundle_events(json!({ "live": false, "messages": [msg("d", 4)] }));
        assert_eq!(sources(&off), vec![("d".into(), ChatSource::Catchup)], "live:false 도 따라잡기(칸은 true 만 뜻이 있다)");
        let one = chat_event(msg("e", 5), ChatSource::Live).into_iter().collect::<Vec<_>>();
        assert_eq!(sources(&one), vec![("e".into(), ChatSource::Live)], "실시간 MESSAGE 는 Live");
    }

    #[test]
    fn talk_records_pass_through_unfolded() {
        let talk = json!({ "state": "talking", "room_id": "S", "start": 1, "deadline": 2 });
        let mut t = msg("T1", 8);
        t["kind"] = json!("talk");
        t["content"] = json!("");
        t["talk"] = talk.clone();
        let mut u = msg("T1-end", 9);
        u["kind"] = json!("talk_update");
        u["content"] = json!("");
        u["ref"] = json!("T1");
        u["talk"] = json!({ "state": "ok", "room_id": "S", "start": 1, "deadline": 2, "duration_ms": 900, "rec": { "path": "rec/S/S-T1-u2.ogg", "size": 9, "mime": "audio/ogg", "duration_ms": 900 } });
        let es = bundle_events(json!({ "messages": [t, u, msg("h", 10)] }));
        let got: Vec<(String, Option<String>, Option<String>)> = es
            .iter()
            .filter_map(|e| match e {
                Event::Chat { msg_id, kind, reply_to, .. } => Some((msg_id.clone(), kind.clone(), reply_to.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            got,
            vec![("T1".into(), Some("talk".into()), None), ("T1-end".into(), Some("talk_update".into()), Some("T1".into())), ("h".into(), None, None)],
            "발언 기록 · 갱신이 접히지 않고 그대로 · 묶음의 다른 글도 남는다"
        );
    }

    #[test]
    fn unknown_kind_keeps_the_bundle() {
        let mut odd = msg("f", 6);
        odd["kind"] = json!("poll");
        let es = bundle_events(json!({ "live": true, "messages": [odd, msg("g", 7)] }));
        assert_eq!(sources(&es).len(), 2, "모르는 종류도 사건으로 · 묶음은 그대로");
    }
}

#[cfg(test)]
mod ssrc_collision_test {
    use super::*;
    use serde_json::json;

    #[test]
    fn first_3008_reissues_and_the_second_fails() {
        assert_eq!(on_pub_fail(3008, SsrcTry::First, false), OnPubFail::Reissue, "SDK:RULE-PLAT-SERVER 3008 이면 새 SSRC 로 한 번 다시 낸다");
        assert_eq!(on_pub_fail(3008, SsrcTry::Reissued, false), OnPubFail::Fail, "다시 낸 것도 3008 이면 앱에");
        assert_eq!(on_pub_fail(3008, SsrcTry::First, true), OnPubFail::Fail, "시뮬캐스트 발행은 ssrc:0 이라 이 갈래가 없다");
        for code in [1003, 1005, 2006, 3002, 4002] {
            assert_eq!(on_pub_fail(code, SsrcTry::First, false), OnPubFail::Fail, "{code} 는 다시 내지 않는다");
        }
    }

    #[test]
    fn the_second_3008_reaches_the_app_as_negotiation_with_the_wire_failure_kept() {
        let wire = Error::from_failure(&json!({ "code": 3008, "name": "SSRC_COLLISION", "permanent": true, "details": { "ssrc": 7 } }));
        let e = publish_fault(wire.clone(), SsrcTry::Reissued);
        assert_eq!((e.code, e.name.as_str(), e.category, e.permanent), (0, "NEGOTIATION_SSRC_COLLISION", Category::Negotiation, true), "SDK:RULE-PLAT-SERVER 두 번째 3008 은 negotiation 으로 앱에(웹 local.ts 와 같은 모양)");
        let c = e.cause.as_deref().expect("원 3008 실패를 cause 로 보존");
        assert_eq!(c, &wire);
        assert_eq!((c.code, c.name.as_str(), c.category), (3008, "SSRC_COLLISION", Category::State));
        assert_eq!(c.details.as_ref().and_then(|d| d.get("ssrc")).and_then(Value::as_u64), Some(7), "details.ssrc 보존");
        assert!(e.details.is_none());
    }

    #[test]
    fn a_3008_without_reissue_and_other_failures_reach_the_app_unchanged() {
        let first = Error::from_failure(&json!({ "code": 3008, "name": "SSRC_COLLISION", "permanent": true, "details": { "ssrc": 7 } }));
        assert_eq!(publish_fault(first.clone(), SsrcTry::First), first, "SDK:IMPL-ERR-TYPE 다시 내지 않고 진 3008 은 wire 코드 그대로");
        for tried in [SsrcTry::First, SsrcTry::Reissued] {
            for (code, name) in [(1003, "MISSING_FIELD"), (3002, "NOT_IN_ROOM"), (4002, "LIMIT_EXCEEDED"), (5003, "INTERNAL_ERROR")] {
                let wire = Error::from_failure(&json!({ "code": code, "name": name }));
                assert_eq!(publish_fault(wire.clone(), tried), wire, "{code} 는 wire 그대로");
            }
            let sdk = Error::sdk("PUBLISH_FAILED", Category::State);
            assert_eq!(publish_fault(sdk.clone(), tried), sdk);
        }
    }

    #[test]
    fn publish_extension_ids_are_the_table_numbers() {
        let a = ext_ids(false, false);
        assert_eq!((a.mid, a.audio_level, a.rid, a.rrid, a.twcc), (1, 4, 0, 0, 6), "오디오 — 음량을 싣는다");
        let v = ext_ids(true, true);
        assert_eq!((v.mid, v.audio_level, v.rid, v.rrid, v.twcc), (1, 0, 10, 11, 6), "시뮬캐스트 영상 — 층 이름 둘");
    }
}

#[cfg(test)]
mod slot_life_test {
    use super::*;

    fn step(s: &pc::St, f: impl Fn(&pc::St) -> Option<pc::Step>) -> pc::Step {
        f(s).unwrap_or_else(|| panic!("받는 상태 밖: {:?}", s.ps))
    }

    fn removes(st: &pc::Step) -> bool {
        st.out.iter().any(|t| matches!(t, pc::Tx::PublishTracks { action: pc::PublishTracksAction::remove, .. }))
    }

    fn sending() -> pc::St {
        let s = step(&pc::initial(), |s| pc::on(s, false)).s;
        let s = step(&s, |s| pc::nego(s, true)).s;
        step(&s, |s| Some(pc::pub_res(s, &pc::PubResMsg { action: Some(pc::PubAction::add), code: 0, part: pc::Part::res, pid: s.req }, false, true))).s
    }

    #[test]
    fn off_after_registration_sends_remove_then_the_slot_returns() {
        let s = sending();
        assert_eq!(s.ps, pc::PubSt::REGISTERED);
        assert!(!forgets(&s, false));
        let off = step(&s, |s| Some(pc::off(s)));
        assert!(removes(&off), "연:RULE-PUB-OFF remove 를 보낸다");
        assert!(forgets(&off.s, false), "remove 를 보낸 걸음에서 자리를 돌려준다(웹 stop → releaseSlot 과 같은 때 · hub 가 한 연결의 요청을 차례로 처리해 서버는 remove 를 먼저 본다)");
    }

    #[test]
    fn off_while_the_add_is_in_flight_holds_the_slot_until_the_reply_sends_remove() {
        let s = step(&pc::initial(), |s| pc::on(s, false)).s;
        let s = step(&s, |s| pc::nego(s, true)).s;
        assert_eq!((s.ps, s.nego), (pc::PubSt::STAGED, false), "add 가 나갔다");
        let off = step(&s, |s| Some(pc::off(s)));
        assert!(!removes(&off), "track_id 가 없어 아직 remove 를 못 보낸다");
        assert!(!forgets(&off.s, false), "서버가 곧 그 mid 로 스트림을 만든다 — 자리를 쥐고 있는다");
        let reply = step(&off.s, |s| Some(pc::pub_res(s, &pc::PubResMsg { action: Some(pc::PubAction::add), code: 0, part: pc::Part::res, pid: s.req }, false, true)));
        assert_eq!(reply.label, "PUB.C.STAGED.pub_ok_unwanted");
        assert!(removes(&reply), "응답 뒤 remove");
        assert!(forgets(&reply.s, false), "그때 돌려준다");
    }

    #[test]
    fn a_slot_is_kept_only_while_the_sdk_will_publish_again() {
        let s = sending();
        let revoked = step(&s, |s| Some(pc::revoked(s, &pc::RevokedMsg {})));
        assert!(forgets(&revoked.s, false), "연:RULE-PUB-ONE-ROLLBACK 앱에 끝을 알렸으면 재구축이 다시 내지 않는다");
        let cut = step(&s, |s| Some(pc::drop_server(s, false)));
        assert!(!forgets(&cut.s, false), "스스로 다시 올리는 동안은 쥔다");
        assert!(!forgets(&pc::initial(), true), "첫 발행을 기다리는 쪽이 있으면 쥔다");
    }

    #[test]
    fn a_remove_names_the_room_of_its_own_add_and_is_not_sent_after_losing_it() {
        let at = PubAt { server: "x".into(), room: "a".into(), join: Some("J".into()), mid: "0".into() };
        assert_eq!(remove_room(&at, true), Some("a"), "연:RULE-PUB-REMOVE-FORM 트랙의 방에 들어가 있으면 그 방");
        assert_eq!(remove_room(&at, false), None, "연:RULE-AFF-NO-ROOM 그 방을 잃었으면 서버가 반이중도 함께 지웠다");
    }

    #[test]
    fn running_out_of_slots_is_an_app_bug_refused_before_the_wire() {
        let e = mid_exhausted();
        assert_eq!((e.code, e.name.as_str(), e.category, e.permanent), (0, "MID_EXHAUSTED", Category::Bug, true), "SDK:IMPL-ERR-TYPE bug — 서버 상한(활성 16)이 맞으면 정상 사용으로는 32 칸이 차지 않는다");
        let s = step(&pc::initial(), |s| pc::on(s, false)).s;
        let failed = step(&s, |s| pc::nego(s, false));
        assert_eq!(failed.label, "PUB.C.STAGED.nego_fail", "옮겨 간 서버에 자리가 없으면 add 를 보내지 않고 앱에");
        assert!(failed.out.is_empty(), "요청이 나가지 않는다");
        assert_eq!(publish_fault(e.clone(), SsrcTry::First), e);
        assert_eq!(publish_fault(e.clone(), SsrcTry::Reissued), e);
    }
}
