// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-OPS-MATRIX · 운영:RULE-READ-ROOM-MATRIX · 정:RULE-CONC-HOT-PATH · model: claude-opus-5-6
//! 방 행렬 — 읽는 동안만 도는 방마다의 1초 판단. 줄의 원자값 · 업링크 계수의 앞 값과 차로 사람 · 트랙 · 칸의 상태 bit 를 내고(순수 함수), 바뀐 것만 변경 기록에 남긴다. 마지막 읽기에서 10초가 지나면 스스로 멈추고 기억을 버린다. 미디어 경로에는 아무것도 더하지 않는다(적는 것은 `fwd::KeyWait` 하나).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use oxsig::msg::{Kind, MemberInfo, Source};
use oxsig::{Code, Failure};
use serde::Serialize;
use serde_json::{Value, json};

use crate::fwd::{DownRow, LAYER_PAUSE, LAYER_TOP};
use crate::link::{Peer, PeerState, Transport};
use crate::r#pub::{PubStream, PubTrack};
use crate::room::Room;
use crate::sim::LayerState;

pub const PERIOD_MS: u64 = 1_000;
pub const LEASE_MS: u64 = 10_000;
pub const LINK_QUIET_MS: u64 = 8_000;
pub const PUB_QUIET_MS: u64 = 3_000;
pub const STARVE_MS: u64 = 2_000;
pub const LAYER_HOLD_MS: u64 = 2_000;
pub const REPEAT_WINDOW: usize = 10;
pub const REPEAT_MIN: u64 = 3;
pub const ZERO_MIN: u64 = 2;
pub const RATIO_MIN: u64 = 20;
pub const CELLS_MAX: usize = 10_000;
pub const CHANGES_MAX: usize = 4_096;
pub const CHANGES_AGE_MS: u64 = 300_000;

pub const SUB_DOWN: u32 = 1;
pub const PUB_DOWN: u32 = 1 << 1;
pub const CONNECTING: u32 = 1 << 2;
pub const PUB_SILENT: u32 = 1 << 8;
pub const NO_FLOOR: u32 = 1 << 9;
pub const PUB_MUTED: u32 = 1 << 10;
pub const CODEC_UNABLE: u32 = 1 << 16;
pub const SUB_PAUSED: u32 = 1 << 17;
pub const UNPLACED: u32 = 1 << 18;
pub const NOT_READY: u32 = 1 << 19;
pub const GATE_LEAK: u32 = 1 << 20;
pub const KEY_REPEAT: u32 = 1 << 21;
pub const KEY_STARVED: u32 = 1 << 22;
pub const KEY_WAIT: u32 = 1 << 23;
pub const BWE_PAUSE: u32 = 1 << 24;
pub const LAYER_GONE: u32 = 1 << 25;
pub const LAYER_LOW: u32 = 1 << 26;
pub const SENT_ZERO: u32 = 1 << 27;
pub const DEGRADED: u32 = 1 << 28;
pub const FLOW: u32 = 1 << 29;

fn bit(on: bool, b: u32) -> u32 {
    if on { b } else { 0 }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinkIn {
    pub had_path: bool,
    pub usable: bool,
    pub closed: bool,
    pub suspect: bool,
    pub heard: u64,
}

pub fn link_down(l: &LinkIn, now: u64) -> bool {
    l.had_path && (l.closed || l.suspect || now.saturating_sub(l.heard) > LINK_QUIET_MS)
}

pub fn people_bits(sub: &LinkIn, publish: &LinkIn, now: u64) -> u32 {
    bit(link_down(sub, now), SUB_DOWN) | bit(link_down(publish, now), PUB_DOWN) | bit(!(sub.had_path && sub.usable), CONNECTING)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackIn {
    pub half: bool,
    pub floor: bool,
    pub muted: bool,
    pub last_rtp: u64,
    pub since: u64,
}

pub fn track_bits(t: &TrackIn, now: u64) -> u32 {
    let listening = !t.half || t.floor;
    bit(listening && now.saturating_sub(t.last_rtp.max(t.since)) > PUB_QUIET_MS, PUB_SILENT) | bit(t.half && !t.floor, NO_FLOOR) | bit(t.muted, PUB_MUTED)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerIn {
    pub cur: u8,
    pub cap: u8,
    pub live: u8,
    pub ever: u8,
}

pub fn layer_low(l: &LayerIn) -> bool {
    l.cur <= LAYER_TOP && l.cap <= LAYER_TOP && l.live & (1 << l.cur) != 0 && crate::sim::fit(l.cap, l.live) > l.cur
}

pub fn layer_gone(l: &LayerIn) -> bool {
    l.cur <= LAYER_TOP && l.live & (1 << l.cur) != 0 && (l.cur + 1..=l.cap.min(LAYER_TOP)).any(|x| l.ever & (1 << x) != 0 && l.live & (1 << x) == 0)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flow {
    pub sent: u64,
    pub expected: u64,
    pub steady: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CellIn {
    pub not_ready: bool,
    pub leak: bool,
    pub waited: Option<u64>,
    pub again: u64,
    pub bwe_pause: bool,
    pub low_for: Option<u64>,
    pub gone_for: Option<u64>,
    pub flow: Option<Flow>,
}

pub fn cell_bits(c: &CellIn) -> u32 {
    let held = |x: Option<u64>| x.is_some_and(|ms| ms > LAYER_HOLD_MS);
    let mut b = bit(c.not_ready, NOT_READY)
        | bit(c.leak, GATE_LEAK)
        | bit(c.waited.is_some(), KEY_WAIT)
        | bit(c.waited.is_some_and(|ms| ms > STARVE_MS), KEY_STARVED)
        | bit(c.again >= REPEAT_MIN, KEY_REPEAT)
        | bit(c.bwe_pause, BWE_PAUSE)
        | bit(held(c.low_for), LAYER_LOW)
        | bit(held(c.gone_for), LAYER_GONE);
    if let Some(f) = c.flow {
        b |= bit(f.sent > 0, FLOW)
            | bit(f.expected >= ZERO_MIN && f.sent == 0, SENT_ZERO)
            | bit(f.steady && f.expected >= RATIO_MIN && f.sent * 10 < f.expected * 9, DEGRADED);
    }
    b
}

pub fn starve_why(wait_from: u64, last_key: u64, last_pli: u64) -> u8 {
    if last_key > wait_from {
        3
    } else if last_pli >= wait_from {
        2
    } else {
        1
    }
}

pub fn absent_bits(codec_ok: bool, paused: bool) -> u32 {
    bit(!codec_ok, CODEC_UNABLE) | bit(paused, SUB_PAUSED) | bit(codec_ok && !paused, UNPLACED)
}

fn zero(v: &u64) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Serialize)]
pub struct Person {
    pub user_id: String,
    pub participant_type: u8,
    pub bits: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub_heard_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pub_heard_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Layer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<u8>,
    pub ssrc: u32,
    #[serde(skip_serializing_if = "zero")]
    pub packets: u64,
    #[serde(skip_serializing_if = "zero")]
    pub bytes: u64,
    #[serde(skip_serializing_if = "zero")]
    pub plis: u64,
    #[serde(skip_serializing_if = "zero")]
    pub last_rtp_at: u64,
    #[serde(skip_serializing_if = "zero")]
    pub last_keyframe_at: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Track {
    pub track_id: String,
    pub user_id: String,
    pub kind: Kind,
    pub duplex: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    pub codec: String,
    pub pt: u8,
    pub ssrc: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rtx_ssrc: Option<u32>,
    pub simulcast: bool,
    pub bits: u32,
    pub layers: Vec<Layer>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Cell {
    pub u: usize,
    pub t: usize,
    pub bits: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssrc: Option<u32>,
    #[serde(skip_serializing_if = "zero")]
    pub sent: u64,
    #[serde(skip_serializing_if = "zero")]
    pub bytes: u64,
    #[serde(skip_serializing_if = "zero")]
    pub expected: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waited_ms: Option<u64>,
    #[serde(skip_serializing_if = "zero")]
    pub plis: u64,
    #[serde(skip_serializing_if = "zero")]
    pub keys: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cap: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Change {
    pub seq: u64,
    pub at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_id: Option<String>,
    pub from: Option<u32>,
    pub to: Option<u32>,
}

type Key = (Option<String>, Option<String>);

#[derive(Debug, Default)]
pub struct Changes {
    pub ring: VecDeque<Change>,
    pub seq: u64,
    dropped: u64,
}

impl Changes {
    pub fn push(&mut self, at: u64, key: Key, from: Option<u32>, to: Option<u32>) {
        self.seq += 1;
        self.ring.push_back(Change { seq: self.seq, at, user_id: key.0, track_id: key.1, from, to });
        while self.ring.len() > CHANGES_MAX || self.ring.front().is_some_and(|c| at.saturating_sub(c.at) > CHANGES_AGE_MS) {
            self.dropped = self.ring.pop_front().map(|c| c.seq).unwrap_or(self.dropped);
        }
    }

    pub fn after(&self, since: Option<u64>) -> (Vec<Change>, bool) {
        let from = since.unwrap_or(0);
        (self.ring.iter().filter(|c| c.seq > from).cloned().collect(), since.is_some_and(|s| s < self.dropped))
    }
}

pub fn parse_cursor(cursor: Option<&str>, watch: u64) -> (Option<u64>, bool) {
    let Some(c) = cursor.filter(|c| !c.is_empty()) else { return (None, false) };
    match c.split_once('-').and_then(|(w, s)| Some((w.parse::<u64>().ok()?, s.parse::<u64>().ok()?))) {
        Some((w, s)) if w == watch => (Some(s), false),
        _ => (None, true),
    }
}

#[derive(Default, Clone, Copy)]
struct RowMem {
    row: usize,
    rev: u64,
    ep: u64,
    layer: u8,
    sent: u64,
    bytes: u64,
    skip: u64,
    asks: u64,
    keys: u64,
    again: u64,
    window: [u64; REPEAT_WINDOW],
    low_from: u64,
    gone_from: u64,
}

#[derive(Default)]
struct Memory {
    ticks: u64,
    uplink: HashMap<u32, (u64, u64, u64)>,
    cells: HashMap<(String, String), RowMem>,
    slots: HashMap<usize, (u64, u64)>,
    first_seen: HashMap<String, u64>,
    bits: HashMap<Key, u32>,
    changes: Changes,
    view: Option<View>,
}

#[derive(Clone)]
struct View {
    now: u64,
    settled: bool,
    hidden: u32,
    omitted: usize,
    floor: [Option<String>; 2],
    people: Vec<Person>,
    tracks: Vec<Track>,
    cells: Vec<Cell>,
}

pub struct Watch {
    id: u64,
    read_at: AtomicU64,
    mem: Mutex<Memory>,
}

pub fn watched(room: &Room) -> bool {
    room.watch.lock().is_ok_and(|g| g.is_some())
}

fn watch(room: &Room) -> Result<(Arc<Watch>, bool), Failure> {
    let now = common::clock::steady_ms();
    let mut g = room.watch.lock().map_err(|_| Code::InternalError.failure())?;
    if let Some(w) = g.as_ref() {
        w.read_at.store(now, Ordering::Release);
        return Ok((w.clone(), false));
    }
    let w = Arc::new(Watch { id: now, read_at: AtomicU64::new(now), mem: Mutex::new(Memory::default()) });
    *g = Some(w.clone());
    Ok((w, true))
}

fn step(room: &Weak<Room>) -> bool {
    let Some(room) = room.upgrade().filter(|r| !r.closed()) else { return false };
    let w = {
        let Ok(mut g) = room.watch.lock() else { return false };
        if g.as_ref().is_none_or(|w| common::clock::steady_ms().saturating_sub(w.read_at.load(Ordering::Acquire)) > LEASE_MS) {
            *g = None;
            return false;
        }
        g.clone()
    };
    if let Some(w) = w {
        tick(&room, &w);
    }
    true
}

async fn run(room: Weak<Room>) {
    let mut t = tokio::time::interval(Duration::from_millis(PERIOD_MS));
    t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    t.tick().await;
    loop {
        t.tick().await;
        if !step(&room) {
            return;
        }
    }
}

pub fn read(rid: &str, since: Option<&str>) -> Result<Value, Failure> {
    let s = super::sfu().ok_or_else(|| Code::InternalError.failure())?;
    let room = s.rooms.get(rid).ok_or_else(|| Code::RoomNotFound.failure())?;
    let (w, fresh) = watch(&room)?;
    if fresh {
        super::spawn(run(Arc::downgrade(&room)));
    }
    let mut m = w.mem.lock().map_err(|_| Code::InternalError.failure())?;
    if m.view.is_none() {
        judge(&room, &mut m);
    }
    let v = m.view.clone().ok_or_else(|| Code::InternalError.failure())?;
    let (from, foreign) = parse_cursor(since, w.id);
    let (changes, missed) = m.changes.after(from);
    let cursor = format!("{}-{}", w.id, m.changes.seq);
    drop(m);
    Ok(json!({
        "room_id": rid,
        "sfu_id": s.epoch,
        "now": v.now,
        "period_ms": PERIOD_MS,
        "lease_ms": LEASE_MS,
        "settled": v.settled,
        "hidden_count": v.hidden,
        "omitted": v.omitted,
        "floor": { "audio": v.floor[0], "video": v.floor[1] },
        "people": v.people,
        "tracks": v.tracks,
        "cells": v.cells,
        "changes": changes,
        "truncated": foreign || missed,
        "cursor": cursor,
    }))
}

fn tick(room: &Arc<Room>, w: &Watch) {
    if let Ok(mut m) = w.mem.lock() {
        judge(room, &mut m);
    }
}

fn judge(room: &Arc<Room>, m: &mut Memory) {
    let started = common::clock::mono_us();
    let Some(v) = look(room, m, common::clock::steady_ms()) else { return };
    let cells = v.cells.len();
    m.view = Some(v);
    m.ticks += 1;
    tracing::debug!(kind = "diag", spec = "SV-RULE-OPS-MATRIX", room = %room.id, "in.cells" = cells, "in.took_us" = common::clock::mono_us().saturating_sub(started), "room matrix judged");
}

pub fn tick_now(room: &Arc<Room>) {
    let w = room.watch.lock().ok().and_then(|g| g.clone());
    if let Some(w) = w {
        tick(room, &w);
    }
}

struct Lane {
    st: Arc<PubStream>,
    phys: Vec<Arc<PubTrack>>,
    delta: Vec<u64>,
    open: bool,
}

struct Who {
    info: MemberInfo,
    peer: Option<Arc<Peer>>,
    rr: u64,
    rtp: u64,
}

fn link_in(tr: &Transport, usable: bool, heard: u64) -> LinkIn {
    LinkIn {
        had_path: tr.path.load().is_some(),
        usable,
        closed: tr.closed.load(Ordering::Acquire),
        suspect: tr.peer_state() == PeerState::Suspect,
        heard: heard.max(tr.path_ms.load(Ordering::Acquire)),
    }
}

fn lanes_of(room: &Room, who: &[Who]) -> Vec<Lane> {
    let mut full: BTreeMap<String, Vec<Arc<PubStream>>> = BTreeMap::new();
    for st in super::media::room_streams(&room.id).into_iter().filter(|s| !s.is_half()) {
        full.entry(st.user.clone()).or_default().push(st);
    }
    let mut out = Vec::new();
    for w in who {
        let mut mine = full.remove(&w.info.user_id).unwrap_or_default();
        mine.extend(super::media::half_in(&room.id, &w.info.user_id));
        mine.sort_by(|a, b| (a.kind == Kind::Video, &a.track_id).cmp(&(b.kind == Kind::Video, &b.track_id)));
        let here = w.peer.as_ref().and_then(|p| p.publish.pub_room.load_full());
        for st in mine {
            let open = crate::fwd::pub_gate(&st, here.as_deref().map(|r| r.as_str())).is_none();
            let mut phys = st.physical();
            phys.sort_by_key(|t| t.rid);
            out.push(Lane { st, phys, delta: Vec::new(), open });
        }
    }
    out
}

fn wall(steady: u64) -> u64 {
    common::clock::wall_of(steady)
}

fn seen_wall(steady: u64) -> Option<u64> {
    (steady != 0).then(|| wall(steady))
}

fn uplink(m: &mut Memory, lane: &mut Lane, live: &mut HashSet<u32>) -> Vec<Layer> {
    let mut out = Vec::with_capacity(lane.phys.len());
    for t in &lane.phys {
        let (packets, bytes) = t.recv.lock().map(|r| (r.packets, r.bytes)).unwrap_or((0, 0));
        let plis = t.pli.lock().map(|p| p.sent).unwrap_or(0);
        let prev = m.uplink.insert(t.ssrc, (packets, bytes, plis)).unwrap_or((packets, bytes, plis));
        live.insert(t.ssrc);
        let d = packets.saturating_sub(prev.0);
        lane.delta.push(d);
        out.push(Layer {
            layer: t.rid.filter(|_| lane.st.simulcast),
            ssrc: t.ssrc,
            packets: d,
            bytes: bytes.saturating_sub(prev.1),
            plis: plis.saturating_sub(prev.2),
            last_rtp_at: wall(t.last_rtp_ms.load(Ordering::Acquire)),
            last_keyframe_at: wall(t.last_keyframe_ms.load(Ordering::Acquire)),
        });
    }
    out
}

fn granted_at(room: &Room) -> u64 {
    let rf = &room.exec;
    let wall = rf.running().then(|| rf.clock.lock().ok().map(|c| c.granted_at)).flatten().unwrap_or(0);
    if wall == 0 { 0 } else { super::timers::mono_to_steady(wall) }
}

fn since_of(on: bool, from: &mut u64, now: u64) -> Option<u64> {
    if !on {
        *from = 0;
        return None;
    }
    if *from == 0 {
        *from = now;
    }
    Some(now.saturating_sub(*from))
}

struct Judge<'a> {
    now: u64,
    m: &'a mut Memory,
}

impl Judge<'_> {
    fn cell(&mut self, row: &Arc<DownRow>, lane: &Lane, ep: Option<(u64, u64)>, idx: (usize, usize)) -> Cell {
        let now = self.now;
        let layered = crate::fwd::layered(row, &lane.st);
        let ls = crate::sim::layer_state(row);
        let video = row.kind == Kind::Video;
        let not_ready = if row.slot { !row.open() } else { crate::fwd::row_gate(&lane.st, row).is_some() };
        let aim = if ls.layer == LAYER_PAUSE { ls.target } else { ls.layer };
        let src = if layered { lane.phys.iter().position(|t| t.rid == Some(aim)) } else { (!lane.phys.is_empty()).then_some(0) };
        let ep_id = ep.map(|e| e.0).unwrap_or(0);
        let id = Arc::as_ptr(row) as usize;
        let k = (row.user.clone(), lane.st.track_id.clone());
        let old = self.m.cells.get(&k).copied().filter(|c| c.row == id && c.rev == row.rev());
        let mut c = old.unwrap_or_default();
        let sent = row.sent.load(Ordering::Relaxed);
        let bytes = row.bytes.load(Ordering::Relaxed);
        let skip = row.tskip.load(Ordering::Relaxed);
        let (asks, keys, again) = (row.key.asks.load(Ordering::Relaxed), row.key.keys.load(Ordering::Relaxed), row.key.again.load(Ordering::Relaxed));
        let d = |new: u64, prev: u64| if old.is_some() { new.saturating_sub(prev) } else { 0 };
        let (d_sent, d_bytes, d_skip, d_asks, d_keys, d_again) = (d(sent, c.sent), d(bytes, c.bytes), d(skip, c.skip), d(asks, c.asks), d(keys, c.keys), d(again, c.again));
        let same = old.is_some() && c.ep == ep_id && c.layer == ls.layer;
        let resting = not_ready || !lane.open || (layered && crate::sim::held(row)) || (row.slot && c.ep != ep_id);
        let expected = if resting { 0 } else { src.and_then(|i| lane.delta.get(i)).copied().unwrap_or(0).saturating_sub(d_skip) };
        c.window.rotate_left(1);
        c.window[REPEAT_WINDOW - 1] = d_again;
        let track = src.and_then(|i| lane.phys.get(i));
        let first = ep.map(|e| e.1).unwrap_or(0);
        let from = video.then(|| wait_from(row, layered.then_some(ls), track, first, now)).flatten();
        let waited = from.map(|f| now.saturating_sub(f));
        let layers = layered.then(|| {
            let at: Vec<u64> = lane.st.layer_at.iter().map(|x| x.load(Ordering::Acquire)).collect();
            LayerIn { cur: ls.layer, cap: row.cap.load(Ordering::Acquire), live: crate::sim::live_layers(&at, now), ever: at.iter().enumerate().filter(|(_, t)| **t != 0).fold(0u8, |m, (i, _)| m | (1 << i)) }
        });
        let low_for = since_of(layers.as_ref().is_some_and(layer_low), &mut c.low_from, now);
        let gone_for = since_of(layers.as_ref().is_some_and(layer_gone), &mut c.gone_from, now);
        let bits = cell_bits(&CellIn {
            not_ready,
            leak: false,
            waited,
            again: c.window.iter().sum(),
            bwe_pause: layered && row.auto_cap.load(Ordering::Acquire) == LAYER_PAUSE,
            low_for,
            gone_for,
            flow: old.is_some().then_some(Flow { sent: d_sent, expected, steady: same }),
        });
        let why = (bits & KEY_STARVED != 0).then(|| {
            let key = track.map(|t| t.last_keyframe_ms.load(Ordering::Acquire)).unwrap_or(0);
            let pli = track.and_then(|t| t.pli.lock().ok().map(|p| p.last_ms)).unwrap_or(0);
            starve_why(from.unwrap_or(now), key, pli)
        });
        self.m.cells.insert(k, RowMem { row: id, rev: row.rev(), ep: ep_id, layer: ls.layer, sent, bytes, skip, asks, keys, again, ..c });
        Cell {
            u: idx.0,
            t: idx.1,
            bits,
            why,
            mid: Some(row.mid.clone()),
            ssrc: Some(row.ssrc),
            sent: d_sent,
            bytes: d_bytes,
            expected,
            waited_ms: waited,
            plis: d_asks,
            keys: d_keys,
            layer: (layered && ls.layer <= LAYER_TOP).then_some(ls.layer),
            cap: layered.then(|| row.cap.load(Ordering::Acquire)).filter(|c| *c <= LAYER_TOP),
        }
    }
}

fn wait_from(row: &DownRow, ls: Option<LayerState>, track: Option<&Arc<PubTrack>>, first: u64, now: u64) -> Option<u64> {
    if row.slot && first == 0 {
        return None;
    }
    let kept = row.key.waiting_since(now).map(|s| s.max(first));
    let flowing = track.is_some_and(|t| now.saturating_sub(t.last_rtp_ms.load(Ordering::Acquire)) <= crate::fwd::KEY_RENEW_MS);
    let aiming = ls.filter(|l| l.layer == LAYER_PAUSE && l.target != LAYER_PAUSE && flowing && !crate::sim::held(row)).map(|l| l.since);
    match (kept, aiming) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

fn look(room: &Arc<Room>, m: &mut Memory, now: u64) -> Option<View> {
    let s = super::sfu()?;
    let mut who: Vec<Who> = room.participants().into_iter().map(|info| Who { peer: s.peer(&info.user_id).filter(|p| p.in_room(&room.id)), info, rr: 0, rtp: 0 }).collect();
    who.sort_by(|a, b| a.info.user_id.cmp(&b.info.user_id));
    let mut lanes = lanes_of(room, &who);
    let at: HashMap<String, usize> = who.iter().enumerate().map(|(i, w)| (w.info.user_id.clone(), i)).collect();
    let speakers = [room.slot(Kind::Audio).ep.load_full(), room.slot(Kind::Video).ep.load_full()];
    let granted = granted_at(room);
    let settled = m.ticks > 0;
    let mut live_ssrc = HashSet::new();
    let mut tracks = Vec::with_capacity(lanes.len());
    for lane in &mut lanes {
        let layers = uplink(m, lane, &mut live_ssrc);
        let st = &lane.st;
        let half = st.is_half();
        let floor = half && speakers[usize::from(st.kind == Kind::Video)].speaker_is(&st.user);
        let seen = *m.first_seen.entry(st.track_id.clone()).or_insert(now);
        let last_rtp = lane.phys.iter().map(|t| t.last_rtp_ms.load(Ordering::Acquire)).max().unwrap_or(0);
        if let Some(w) = at.get(&st.user).and_then(|i| who.get_mut(*i)) {
            w.rtp = w.rtp.max(last_rtp);
        }
        let since = if half { seen.max(granted) } else { seen };
        tracks.push(Track {
            track_id: st.track_id.clone(),
            user_id: st.user.clone(),
            kind: st.kind,
            duplex: if half { "half" } else { "full" },
            source: st.source,
            codec: st.codec_name().to_string(),
            pt: st.pt,
            ssrc: st.ssrc,
            rtx_ssrc: st.rtx_ssrc,
            simulcast: st.simulcast,
            bits: track_bits(&TrackIn { half, floor, muted: st.muted.load(Ordering::Acquire), last_rtp, since }, now),
            layers,
        });
    }
    m.uplink.retain(|k, _| live_ssrc.contains(k));

    let mut cells = Vec::new();
    let mut have: HashSet<(usize, usize)> = HashSet::new();
    let mut slots = HashMap::new();
    let mut j = Judge { now, m };
    for (t, lane) in lanes.iter().enumerate() {
        let ep = &speakers[usize::from(lane.st.kind == Kind::Video)];
        if lane.st.is_half() {
            if !ep.speaker_is(&lane.st.user) {
                continue;
            }
            let first = super::timers::mono_to_steady_opt(ep.first_rtp_us.load(Ordering::Acquire) / 1_000);
            for row in room.slot(lane.st.kind).rows.load().iter().filter(|r| r.user != lane.st.user) {
                let Some(&u) = at.get(&row.user) else { continue };
                who[u].rr = who[u].rr.max(row.rr_at.load(Ordering::Relaxed));
                cells.push(j.cell(row, lane, Some((ep.id, first)), (u, t)));
            }
            continue;
        }
        for row in lane.st.rows.load().iter() {
            let Some(&u) = at.get(&row.user) else { continue };
            have.insert((u, t));
            who[u].rr = who[u].rr.max(row.rr_at.load(Ordering::Relaxed));
            cells.push(j.cell(row, lane, None, (u, t)));
        }
    }
    for (i, ep) in speakers.iter().enumerate() {
        for row in room.slots[i].rows.load().iter() {
            let id = Arc::as_ptr(row) as usize;
            let sent = row.sent.load(Ordering::Relaxed);
            let old = j.m.slots.get(&id).copied();
            slots.insert(id, (ep.id, sent));
            if ep.speaker.is_some() || !old.is_some_and(|(e, n)| e == ep.id && sent > n) {
                continue;
            }
            let Some(src) = row.src_track.load_full() else { continue };
            let (Some(&u), Some(t)) = (at.get(&row.user), lanes.iter().position(|l| Arc::ptr_eq(&l.st, &src.stream))) else { continue };
            let n = sent.saturating_sub(old.map(|o| o.1).unwrap_or(sent));
            let bits = cell_bits(&CellIn { leak: true, flow: Some(Flow { sent: n, expected: 0, steady: false }), ..Default::default() });
            cells.push(Cell { u, t, bits, mid: Some(row.mid.clone()), ssrc: Some(row.ssrc), sent: n, ..Default::default() });
        }
    }
    m.slots = slots;

    let full: Vec<usize> = lanes.iter().enumerate().filter(|(_, l)| !l.st.is_half()).map(|(i, _)| i).collect();
    let mut left = CELLS_MAX;
    let mut omitted = 0usize;
    for (u, w) in who.iter().enumerate() {
        let Some(t) = w.peer.as_ref().and_then(|p| s.table(p)) else { continue };
        let gaps: Vec<usize> = full.iter().copied().filter(|&i| lanes[i].st.user != w.info.user_id && !have.contains(&(u, i))).collect();
        if gaps.is_empty() {
            continue;
        }
        let take = gaps.len().min(left);
        left -= take;
        omitted += gaps.len() - take;
        let Ok(st) = t.st.lock() else { continue };
        let Some(codecs) = st.codecs.as_ref() else { continue };
        for &i in gaps.iter().take(take) {
            let l = &lanes[i].st;
            let paused = st.prefs.get(&l.track_id).is_some_and(|p| p.paused);
            cells.push(Cell { u, t: i, bits: absent_bits(codecs.takes(l.kind, l.codec_name()), paused), ..Default::default() });
        }
    }

    let people: Vec<Person> = who
        .iter()
        .map(|w| {
            let Some(p) = &w.peer else {
                return Person { user_id: w.info.user_id.clone(), participant_type: w.info.participant_type, bits: CONNECTING, sub_heard_at: None, pub_heard_at: None };
            };
            let one = Arc::ptr_eq(&p.publish, &p.subscribe);
            let seated = p.subscribe.ready.load(Ordering::Acquire) && s.table(p).is_some();
            let sub = link_in(&p.subscribe, seated, if one { w.rr.max(w.rtp) } else { w.rr });
            let publish = link_in(&p.publish, true, if one { w.rr.max(w.rtp) } else { w.rtp });
            Person {
                user_id: w.info.user_id.clone(),
                participant_type: w.info.participant_type,
                bits: people_bits(&sub, &publish, now),
                sub_heard_at: sub.had_path.then(|| seen_wall(sub.heard)).flatten(),
                pub_heard_at: publish.had_path.then(|| seen_wall(publish.heard)).flatten(),
            }
        })
        .collect();

    remember(m, &people, &tracks, &cells, wall(now));
    if cells.len() > CELLS_MAX {
        cells.sort_by_key(|c| (c.bits == FLOW, c.u, c.t));
        omitted += cells.len() - CELLS_MAX;
        cells.truncate(CELLS_MAX);
    }
    Some(View {
        now: wall(now),
        settled,
        hidden: room.hidden_count(),
        omitted,
        floor: speakers.each_ref().map(|e| e.speaker.as_ref().map(|x| x.as_str().to_string())),
        people,
        tracks,
        cells,
    })
}

fn remember(m: &mut Memory, people: &[Person], tracks: &[Track], cells: &[Cell], at: u64) {
    let mut now: HashMap<Key, u32> = HashMap::with_capacity(people.len() + tracks.len() + cells.len());
    now.extend(people.iter().map(|p| ((Some(p.user_id.clone()), None), p.bits)));
    now.extend(tracks.iter().map(|t| ((None, Some(t.track_id.clone())), t.bits)));
    now.extend(cells.iter().map(|c| ((Some(people[c.u].user_id.clone()), Some(tracks[c.t].track_id.clone())), c.bits)));
    if m.ticks > 1 {
        let mut turned: Vec<(Key, Option<u32>, Option<u32>)> = now.iter().filter(|(k, b)| m.bits.get(*k) != Some(*b)).map(|(k, b)| (k.clone(), m.bits.get(k).copied(), Some(*b))).collect();
        turned.extend(m.bits.iter().filter(|(k, _)| !now.contains_key(*k)).map(|(k, b)| (k.clone(), Some(*b), None)));
        turned.sort_by(|a, b| a.0.cmp(&b.0));
        for (k, from, to) in turned {
            m.changes.push(at, k, from, to);
        }
    }
    m.cells.retain(|(u, t), _| now.contains_key(&(Some(u.clone()), Some(t.clone()))));
    m.first_seen.retain(|t, _| now.contains_key(&(None, Some(t.clone()))));
    m.bits = now;
}
