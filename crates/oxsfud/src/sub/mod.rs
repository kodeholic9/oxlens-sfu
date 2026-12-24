// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:IMPL-SUB-PIPELINE · 정:IMPL-SUB-TABLE · 정:IMPL-SUB-SUBSCRIBER-TABLE · 정:IMPL-SUB-READY-GATE · 정:RULE-SUB-STATE · 연:SUB.type.MlineTable · 연:RULE-SUB-FILL · 연:RULE-ROOM-BUDGET-SPLIT · 정:RULE-SUB-SERVER-SCOPE · 정:CAND-SUB-ROW-CLASS · 정:CAND-SUB-PAUSED-FREES-ROW · 정:CAND-SUB-REASSIGN-TICK · 연:RULE-SUB-TABLE-ONE-SOURCE · model: claude-opus-5-5
//! 구독 — 연결마다 배정표 하나(줄 = 구독 m-line · 다운링크 SSRC 는 줄 수명 동안 고정 · `since` ≤ ack 만 송신) · 구독자 표(튜플 → PT 짝 · 확장 번호) · 빈 줄은 같은 부류 · kind · 튜플의 가장 작은 mid 부터 · 상한이면 순위로 재배정 · READY 게이트.

pub mod ext;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use oxsig::msg::{ExtMap, JoinCodec, Kind, MlineEntry, MlineTable, PcMode, SubCodec, SubCodecs};

use crate::fwd::DownRow;
use crate::link::Transport;
use ext::ExtTable;

pub const START_1PC: u16 = 32;
pub const START_2PC: u16 = 0;
pub const RED_PT_2PC: u8 = 63;
pub const SUB_1PC: usize = 96;
pub const SUB_2PC: usize = 128;
pub const FULL_AUDIO: usize = 25;
pub const FULL_VIDEO: usize = 25;
pub const T_GATE_MS: u64 = 5_000;
pub const PRIORITY_DEFAULT: u8 = 128;
pub const VOICE_DELAY_MS: u64 = 200;
pub const VOICE_GAP_MS: u64 = 100;
pub const VOICE_HOLD_MS: u64 = 1_000;
pub const VOICE_RETRY_MS: u64 = VOICE_HOLD_MS;
pub const SLOT_STREAM: &str = "ox-ptt";

pub const URI_MID: &str = "urn:ietf:params:rtp-hdrext:sdes:mid";
pub const URI_AUDIO_LEVEL: &str = "urn:ietf:params:rtp-hdrext:ssrc-audio-level";
pub const URI_ABS_SEND_TIME: &str = "http://www.webrtc.org/experiments/rtp-hdrext/abs-send-time";
pub const URI_TWCC: &str = "http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01";
pub const URI_RID: &str = "urn:ietf:params:rtp-hdrext:sdes:rtp-stream-id";
pub const URI_REPAIR_RID: &str = "urn:ietf:params:rtp-hdrext:sdes:repaired-rtp-stream-id";
pub const URI_DD: &str = "https://aomediacodec.github.io/av1-rtp-spec/#dependency-descriptor-rtp-header-extension";

pub fn server_extmap() -> Vec<ExtMap> {
    [(1, URI_MID), (4, URI_AUDIO_LEVEL), (5, URI_ABS_SEND_TIME), (6, URI_TWCC), (10, URI_RID), (11, URI_REPAIR_RID), (12, URI_DD)]
        .into_iter()
        .map(|(id, uri)| ExtMap { id, uri: uri.to_string() })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Class {
    Full,
    Slot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubState {
    Created,
    Active,
}

impl SubState {
    pub fn name(self) -> &'static str {
        match self {
            SubState::Created => "Created",
            SubState::Active => "Active",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Tuple(pub String);

pub fn tuple_of(kind: Kind, codec: &str) -> Tuple {
    let name = codec.to_ascii_lowercase();
    let t = match kind {
        Kind::Audio => format!("{name}/48000/2"),
        Kind::Video if name == "h264" => "h264/90000/pm1/42e0".to_string(),
        Kind::Video => format!("{name}/90000"),
    };
    Tuple(t)
}

fn join_tuple(c: &JoinCodec) -> Option<Tuple> {
    let name = c.name.to_ascii_lowercase();
    match c.kind {
        Kind::Audio if name == "opus" => {
            let st = crate::trk::fmtp_param(c.fmtp.as_deref(), "sprop-stereo").unwrap_or_else(|| "0".into());
            if st == "1" { Some(Tuple("opus/48000/2/stereo".into())) } else { Some(tuple_of(Kind::Audio, "opus")) }
        }
        Kind::Video if name == "h264" => {
            let pm = crate::trk::fmtp_param(c.fmtp.as_deref(), "packetization-mode").unwrap_or_else(|| "0".into());
            let pr = crate::trk::h264_profile(c.fmtp.as_deref()).unwrap_or_default();
            Some(Tuple(format!("h264/90000/pm{pm}/{pr}")))
        }
        Kind::Video => Some(tuple_of(Kind::Video, &name)),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct Cand {
    pub track_id: String,
    pub room: String,
    pub kind: Kind,
    pub class: Class,
    pub codec: String,
    pub rank: i64,
    pub paused: bool,
}

pub struct Row {
    pub mid: u16,
    pub kind: Kind,
    pub class: Class,
    pub ssrc: u32,
    pub rtx_ssrc: Option<u32>,
    pub track: Option<(String, String)>,
    pub since: u64,
    pub loaded_at: u64,
    pub shut_at: u64,
    pub state: SubState,
    pub down: Arc<DownRow>,
}

impl Row {
    pub fn entry(&self) -> MlineEntry {
        MlineEntry {
            mid: self.mid.to_string(),
            kind: self.kind,
            track_id: self.track.as_ref().map(|t| t.0.clone()),
            room_id: self.track.as_ref().map(|t| t.1.clone()),
            ssrc: self.ssrc,
            rtx_ssrc: self.rtx_ssrc,
            stream_id: match self.class {
                Class::Full => format!("ox-m{}", self.mid),
                Class::Slot => SLOT_STREAM.to_string(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pref {
    pub priority: u8,
    pub paused: bool,
    pub spatial: u8,
    pub temporal: u8,
}

impl Default for Pref {
    fn default() -> Pref {
        Pref { priority: PRIORITY_DEFAULT, paused: false, spatial: crate::fwd::LAYER_TOP, temporal: crate::sim::temporal::TL_NONE }
    }
}

impl Pref {
    pub fn put(&self, row: &DownRow) {
        row.priority.store(self.priority, Ordering::Release);
        row.paused.store(self.paused, Ordering::Release);
        row.cap.store(self.spatial, Ordering::Release);
        row.t_cap.store(self.temporal, Ordering::Release);
    }
}

#[derive(Debug, Default)]
pub struct GateRelease {
    pub released: Vec<(String, u64)>,
    pub became: Vec<(String, String)>,
}

#[derive(Clone)]
pub struct Change {
    pub down: Arc<DownRow>,
    pub class: Class,
    pub old: Option<(String, String)>,
    pub was: SubState,
    pub new: Option<(String, String)>,
    pub rev: u64,
}

#[derive(Default)]
pub struct SyncOut {
    pub changes: Vec<Change>,
    pub changed: bool,
    pub mid_limit: bool,
    pub budget: Option<(usize, usize)>,
    pub unplaced_add: Vec<String>,
    pub unplaced_del: Vec<String>,
}

pub type CodecPt = (crate::trk::CodecId, u8, Option<u8>);

#[derive(Default, Clone)]
pub struct ConnCodecs {
    pub audio: Vec<CodecPt>,
    pub video: Vec<CodecPt>,
    pub red_pt: Option<u8>,
}

impl ConnCodecs {
    pub fn of(&self, kind: Kind) -> &[CodecPt] {
        match kind {
            Kind::Audio => &self.audio,
            Kind::Video => &self.video,
        }
    }

    pub fn takes(&self, kind: Kind, codec: &str) -> bool {
        crate::trk::CodecId::of(kind, Some(codec)).is_some_and(|id| self.of(kind).iter().any(|(c, _, _)| *c == id))
    }

    pub fn wire(&self) -> SubCodecs {
        let one = |l: &[CodecPt]| {
            l.iter()
                .map(|(c, pt, rtx)| SubCodec {
                    codec: c.name().to_string(),
                    pt: *pt,
                    fmtp: crate::trk::row_fmtp(c.name()),
                    rtx_pt: *rtx,
                    red_pt: if *c == crate::trk::CodecId::Opus { self.red_pt } else { None },
                })
                .collect()
        };
        SubCodecs { audio: one(&self.audio), video: one(&self.video) }
    }
}

#[derive(Default)]
pub struct State {
    pub rows: Vec<Row>,
    pub arev: u64,
    pub codecs: Option<ConnCodecs>,
    pts: BTreeMap<Tuple, (u8, Option<u8>)>,
    reserved: BTreeSet<u8>,
    ssrcs: BTreeSet<u32>,
    pub uplink: BTreeSet<u32>,
    pub waiting: HashMap<String, u64>,
    pub gates: HashMap<String, (Arc<AtomicBool>, u64, bool)>,
    pub ready_at: HashMap<String, u64>,
    pub seeded: bool,
    pub red_want: bool,
    red_tags: Vec<(u8, Option<String>)>,
    pub prefs: HashMap<String, Pref>,
    pub unplaced: BTreeSet<String>,
}

pub struct Table {
    pub conn: Arc<Transport>,
    pub pc_mode: PcMode,
    pub ext: arc_swap::ArcSwap<ExtTable>,
    pub acked: Arc<AtomicU64>,
    pub st: Mutex<State>,
    pub slot_budget: usize,
    pub cap: usize,
    pub turn: Mutex<()>,
}

fn start_of(pc_mode: PcMode) -> u16 {
    if pc_mode == PcMode::One { START_1PC } else { START_2PC }
}

fn rand_u32() -> u32 {
    common::random_bytes(4).iter().fold(0u32, |a, b| (a << 8) | *b as u32)
}

impl Table {
    pub fn new(conn: Arc<Transport>, pc_mode: PcMode, slot_budget: usize) -> Arc<Table> {
        let cap = if pc_mode == PcMode::One { SUB_1PC } else { SUB_2PC };
        Self::with_caps(conn, pc_mode, slot_budget, cap)
    }

    fn with_caps(conn: Arc<Transport>, pc_mode: PcMode, slot_budget: usize, cap: usize) -> Arc<Table> {
        Arc::new(Table {
            conn,
            pc_mode,
            ext: arc_swap::ArcSwap::from_pointee(ext_table(&server_extmap())),
            acked: Arc::new(AtomicU64::new(0)),
            st: Mutex::new(State::default()),
            slot_budget,
            cap,
            turn: Mutex::new(()),
        })
    }

    fn start(&self) -> u16 {
        start_of(self.pc_mode)
    }

    pub fn limit(&self) -> usize {
        self.cap
    }

    pub fn seed(&self, codecs: &[JoinCodec], extmap: &[ExtMap], audio_red: bool) -> Vec<String> {
        let Ok(mut s) = self.st.lock() else { return Vec::new() };
        if s.seeded {
            let mut differs: Vec<String> = codecs
                .iter()
                .filter_map(|c| {
                    let t = join_tuple(c)?;
                    match s.pts.get(&t) {
                        Some(&(pt, rtx)) if pt == c.pt && rtx == c.rtx_pt => None,
                        Some(&(pt, _)) => Some(format!("{}:{pt}>{}", t.0, c.pt)),
                        None => Some(format!("{}:new>{}", t.0, c.pt)),
                    }
                })
                .collect();
            let (cur, want) = (**self.ext.load(), ext_table(extmap));
            for (uri, have, got) in [
                (URI_MID, cur.mid, want.mid),
                (URI_AUDIO_LEVEL, cur.audio_level, want.audio_level),
                (URI_ABS_SEND_TIME, cur.abs_send_time, want.abs_send_time),
                (URI_TWCC, cur.twcc, want.twcc),
            ] {
                if let Some(g) = got
                    && have != Some(g)
                {
                    differs.push(format!("{uri}:{}>{g}", have.map(|h| h.to_string()).unwrap_or_else(|| "-".into())));
                }
            }
            if audio_red != s.red_want {
                differs.push(format!("audio_red:{}>{audio_red}", s.red_want));
            }
            return differs;
        }
        s.seeded = true;
        s.red_want = audio_red;
        s.red_tags = codecs.iter().filter(|c| c.kind == Kind::Audio && c.name.eq_ignore_ascii_case("red")).map(|c| (c.pt, c.fmtp.clone())).collect();
        for c in codecs {
            s.reserved.insert(c.pt);
            if let Some(r) = c.rtx_pt {
                s.reserved.insert(r);
            }
            if let Some(t) = join_tuple(c) {
                s.pts.entry(t).or_insert((c.pt, c.rtx_pt));
            }
        }
        if !extmap.is_empty() {
            let mut merged = server_extmap();
            for m in &mut merged {
                if let Some(x) = extmap.iter().find(|e| e.uri == m.uri) {
                    m.id = x.id;
                }
            }
            self.ext.store(Arc::new(ext_table(&merged)));
        }
        self.fill(&mut s);
        Vec::new()
    }

    pub fn mark_seeded(&self, audio_red: bool) -> Option<String> {
        let Ok(mut s) = self.st.lock() else { return None };
        if s.seeded {
            return (audio_red != s.red_want).then(|| format!("audio_red:{}>{audio_red}", s.red_want));
        }
        s.seeded = true;
        s.red_want = audio_red;
        self.fill(&mut s);
        None
    }

    fn red_pt_for(&self, s: &mut State, opus_pt: Option<u8>) -> Option<u8> {
        if !s.red_want || !crate::ops::red_policy() {
            return None;
        }
        let opus = opus_pt?;
        if self.pc_mode == PcMode::One {
            return s.red_tags.iter().find(|(_, f)| f.as_deref().is_some_and(|f| red_fmtp_points_at(f, opus))).map(|(pt, _)| *pt);
        }
        let used: BTreeSet<u8> = s.pts.values().flat_map(|(a, b)| [Some(*a), *b]).flatten().chain(s.reserved.iter().copied()).collect();
        let pt = if used.contains(&RED_PT_2PC) { (96u8..=127).chain(35u8..=63).find(|x| !used.contains(x))? } else { RED_PT_2PC };
        s.reserved.insert(pt);
        Some(pt)
    }

    fn fill(&self, s: &mut State) -> ConnCodecs {
        if let Some(c) = &s.codecs {
            return c.clone();
        }
        let from_tags = self.pc_mode == PcMode::One && !s.reserved.is_empty();
        let mut out = ConnCodecs::default();
        for kind in [Kind::Audio, Kind::Video] {
            for id in crate::trk::CodecId::of_kind(kind) {
                let t = tuple_of(kind, id.name());
                if from_tags && kind == Kind::Video && !s.pts.contains_key(&t) {
                    continue;
                }
                let (pt, rtx) = self.pt_for(s, kind, &t, id.name());
                let item = (*id, pt, if kind == Kind::Video { rtx } else { None });
                match kind {
                    Kind::Audio => out.audio.push(item),
                    Kind::Video => out.video.push(item),
                }
            }
        }
        let opus_pt = out.audio.iter().find(|(c, _, _)| *c == crate::trk::CodecId::Opus).map(|(_, pt, _)| *pt);
        out.red_pt = self.red_pt_for(s, opus_pt);
        s.codecs = Some(out.clone());
        out
    }

    pub fn codecs(&self) -> ConnCodecs {
        self.st.lock().map(|mut s| self.fill(&mut s)).unwrap_or_default()
    }

    pub fn snapshot(&self, sfu_id: &str) -> MlineTable {
        let s = self.st.lock();
        match s {
            Ok(mut s) => {
                let codecs = self.fill(&mut s).wire();
                MlineTable { sfu_id: sfu_id.to_string(), arev: s.arev, codecs, mlines: s.rows.iter().map(|r| r.entry()).collect() }
            }
            Err(_) => MlineTable { sfu_id: sfu_id.to_string(), arev: 0, codecs: SubCodecs::default(), mlines: Vec::new() },
        }
    }

    pub fn arev(&self) -> u64 {
        self.st.lock().map(|s| s.arev).unwrap_or(0)
    }

    pub fn carry(&self, arev: u64) {
        if let Ok(mut s) = self.st.lock()
            && s.arev < arev
        {
            s.arev = arev;
        }
    }

    pub fn down_ssrcs(&self) -> BTreeSet<u32> {
        self.st.lock().map(|s| s.ssrcs.clone()).unwrap_or_default()
    }

    pub fn add_uplink(&self, ssrcs: &[u32]) {
        if let Ok(mut s) = self.st.lock() {
            s.uplink.extend(ssrcs.iter().copied());
        }
    }

    pub fn remove_uplink(&self, ssrcs: &[u32]) {
        if let Ok(mut s) = self.st.lock() {
            for x in ssrcs {
                s.uplink.remove(x);
            }
        }
    }

    pub fn rows(&self) -> Vec<Arc<DownRow>> {
        self.st.lock().map(|s| s.rows.iter().map(|r| r.down.clone()).collect()).unwrap_or_default()
    }

    pub fn row_by_ssrc(&self, ssrc: u32) -> Option<(Arc<DownRow>, bool)> {
        let s = self.st.lock().ok()?;
        s.rows.iter().find_map(|r| {
            if r.ssrc == ssrc {
                Some((r.down.clone(), false))
            } else if r.rtx_ssrc == Some(ssrc) {
                Some((r.down.clone(), true))
            } else {
                None
            }
        })
    }

    pub fn loaded(&self) -> Vec<(String, String, Arc<DownRow>)> {
        self.st
            .lock()
            .map(|s| s.rows.iter().filter_map(|r| r.track.as_ref().map(|t| (t.0.clone(), t.1.clone(), r.down.clone()))).collect())
            .unwrap_or_default()
    }

    fn fresh_ssrc(s: &mut State) -> u32 {
        loop {
            let v = rand_u32() | 0x8000_0000;
            if !s.ssrcs.contains(&v) && !s.uplink.contains(&v) {
                s.ssrcs.insert(v);
                return v;
            }
        }
    }

    fn pt_for(&self, s: &mut State, kind: Kind, t: &Tuple, codec: &str) -> (u8, Option<u8>) {
        if let Some(p) = s.pts.get(t) {
            return *p;
        }
        let used: BTreeSet<u8> = s.pts.values().flat_map(|(a, b)| [Some(*a), *b]).flatten().chain(s.reserved.iter().copied()).collect();
        let seed: Option<(u8, Option<u8>)> = if self.pc_mode == PcMode::Two {
            match (kind, codec.to_ascii_lowercase().as_str()) {
                (Kind::Audio, "opus") => Some((111, None)),
                (Kind::Video, "vp8") => Some((96, Some(97))),
                (Kind::Video, "h264") => Some((102, Some(103))),
                _ => None,
            }
        } else {
            None
        };
        let p = match seed.filter(|(a, b)| !used.contains(a) && b.map(|b| !used.contains(&b)).unwrap_or(true)) {
            Some(p) => p,
            None => {
                let free: Vec<u8> = (96u8..=127).chain(35u8..=63).filter(|x| !used.contains(x)).collect();
                if kind == Kind::Audio {
                    (free.first().copied().unwrap_or(127), None)
                } else {
                    let a = free.first().copied().unwrap_or(126);
                    let b = free.get(1).copied().unwrap_or(127);
                    (a, Some(b))
                }
            }
        };
        s.pts.insert(t.clone(), p);
        p
    }

    fn new_row(&self, s: &mut State, kind: Kind, class: Class) -> usize {
        let codecs = self.fill(s);
        let list = codecs.of(kind);
        let ssrc = Self::fresh_ssrc(s);
        let rtx_ssrc = if kind == Kind::Video && list.iter().any(|(_, _, r)| r.is_some()) { Some(Self::fresh_ssrc(s)) } else { None };
        let mid = self.start() + s.rows.len() as u16;
        let down = Arc::new(DownRow::create(self.conn.clone(), mid.to_string(), kind, class == Class::Slot, ssrc, rtx_ssrc, self.acked.clone()));
        down.set_codecs(list);
        if kind == Kind::Audio {
            down.set_red_pt(codecs.red_pt);
        }
        down.ext.store(self.ext.load_full());
        s.rows.push(Row {
            mid,
            kind,
            class,
            ssrc,
            rtx_ssrc,
            track: None,
            since: 0,
            loaded_at: 0,
            shut_at: 0,
            state: SubState::Created,
            down,
        });
        s.rows.len() - 1
    }

    fn gate(s: &mut State, room: &str, now: u64) -> Arc<AtomicBool> {
        s.gates.entry(room.to_string()).or_insert_with(|| (Arc::new(AtomicBool::new(false)), now, false)).0.clone()
    }

    fn load(s: &mut State, i: usize, c: &Cand, rev: u64, now: u64, out: &mut Vec<Change>) {
        let gate = if c.class == Class::Full && c.kind == Kind::Video { Some(Self::gate(s, &c.room, now)) } else { None };
        let pref = s.prefs.get(&c.track_id).copied().unwrap_or_default();
        let r = &mut s.rows[i];
        pref.put(&r.down);
        let old = r.track.replace((c.track_id.clone(), c.room.clone()));
        let was = r.state;
        r.since = rev;
        r.loaded_at = now;
        r.shut_at = now;
        r.state = SubState::Created;
        r.down.since.store(rev, Ordering::Release);
        r.down.room.store(Some(Arc::new(c.room.clone())));
        r.down.src.store(Some(Arc::new((c.track_id.clone(), c.room.clone()))));
        r.down.gate.store(gate);
        r.down.loaded_at.store(now, Ordering::Release);
        out.push(Change { down: r.down.clone(), class: r.class, old, was, new: Some((c.track_id.clone(), c.room.clone())), rev });
    }

    fn rehome(s: &mut State, i: usize, c: &Cand, rev: u64, now: u64, out: &mut Vec<Change>) {
        let gate = if c.kind == Kind::Video { Some(Self::gate(s, &c.room, now)) } else { None };
        let r = &mut s.rows[i];
        let old = r.track.replace((c.track_id.clone(), c.room.clone()));
        let was = r.state;
        r.since = rev;
        r.shut_at = now;
        r.down.since.store(rev, Ordering::Release);
        r.down.room.store(Some(Arc::new(c.room.clone())));
        r.down.src.store(Some(Arc::new((c.track_id.clone(), c.room.clone()))));
        r.down.gate.store(gate);
        out.push(Change { down: r.down.clone(), class: r.class, old, was, new: Some((c.track_id.clone(), c.room.clone())), rev });
    }

    fn unload(s: &mut State, i: usize, rev: u64, out: &mut Vec<Change>) {
        let r = &mut s.rows[i];
        let Some(old) = r.track.take() else { return };
        let was = r.state;
        r.since = rev;
        r.state = SubState::Created;
        r.down.since.store(rev, Ordering::Release);
        r.down.src.store(None);
        r.down.room.store(None);
        r.down.gate.store(None);
        out.push(Change { down: r.down.clone(), class: r.class, old: Some(old), was, new: None, rev });
    }

    fn fresh_slot_rows(s: &State, cands: &[Cand], want_slot: &BTreeSet<(String, Kind)>) -> usize {
        let unwanted = |r: &Row| r.class == Class::Slot && r.track.as_ref().map(|t| !want_slot.contains(&(t.1.clone(), r.kind))).unwrap_or(false);
        let free = |r: &Row| r.class == Class::Slot && (r.track.is_none() || unwanted(r));
        let mut claimed: BTreeSet<usize> = BTreeSet::new();
        let mut fresh = 0;
        for c in cands.iter().filter(|c| c.class == Class::Slot) {
            if s.rows.iter().any(|r| r.class == Class::Slot && r.kind == c.kind && r.track.as_ref().map(|t| t.1 == c.room).unwrap_or(false)) {
                continue;
            }
            match (0..s.rows.len()).find(|&i| !claimed.contains(&i) && free(&s.rows[i]) && s.rows[i].kind == c.kind) {
                Some(i) => {
                    claimed.insert(i);
                }
                None => fresh += 1,
            }
        }
        fresh
    }

    pub(crate) fn sync(&self, all: &[Cand], now: u64) -> SyncOut {
        let mut out = SyncOut::default();
        let Ok(mut s) = self.st.lock() else { return out };
        let codecs = self.fill(&mut s);
        let kept: Vec<Cand> = all.iter().filter(|c| codecs.takes(c.kind, &c.codec)).cloned().collect();
        let cands = &kept[..];
        let rev = s.arev + 1;
        let mut ch = Vec::new();
        let rows_before = s.rows.len();
        let want_slot: BTreeSet<(String, Kind)> = cands.iter().filter(|c| c.class == Class::Slot).map(|c| (c.room.clone(), c.kind)).collect();
        let slot_rows = s.rows.iter().filter(|r| r.class == Class::Slot).count();
        let fresh = Self::fresh_slot_rows(&s, cands, &want_slot);
        if fresh > 0 && (slot_rows + fresh > self.slot_budget || s.rows.len() + fresh > self.limit()) {
            out.mid_limit = true;
            out.budget = Some(if slot_rows + fresh > self.slot_budget { (self.slot_budget, slot_rows) } else { (self.limit(), s.rows.len()) });
            return out;
        }
        for i in 0..s.rows.len() {
            let r = &s.rows[i];
            if r.class == Class::Slot && r.track.as_ref().map(|t| !want_slot.contains(&(t.1.clone(), r.kind))).unwrap_or(false) {
                Self::unload(&mut s, i, rev, &mut ch);
            }
        }
        let slots_needed: Vec<&Cand> = cands
            .iter()
            .filter(|c| c.class == Class::Slot)
            .filter(|c| !s.rows.iter().any(|r| r.class == Class::Slot && r.kind == c.kind && r.track.as_ref().map(|t| t.1 == c.room).unwrap_or(false)))
            .collect();
        for c in slots_needed {
            let free = (0..s.rows.len()).find(|&i| {
                let r = &s.rows[i];
                r.class == Class::Slot && r.kind == c.kind && r.track.is_none()
            });
            let i = match free {
                Some(i) => i,
                None => {
                    let slot_rows = s.rows.iter().filter(|r| r.class == Class::Slot).count();
                    if slot_rows >= self.slot_budget || s.rows.len() >= self.limit() {
                        out.mid_limit = true;
                        out.budget = Some(if slot_rows >= self.slot_budget { (self.slot_budget, slot_rows) } else { (self.limit(), s.rows.len()) });
                        break;
                    }
                    self.new_row(&mut s, c.kind, Class::Slot)
                }
            };
            Self::load(&mut s, i, c, rev, now, &mut ch);
        }
        if out.mid_limit {
            drop(s);
            return out;
        }
        for kind in [Kind::Audio, Kind::Video] {
            for i in 0..s.rows.len() {
                let r = &s.rows[i];
                if r.class != Class::Full || r.kind != kind {
                    continue;
                }
                let Some((tid, room)) = r.track.clone() else { continue };
                if cands.iter().any(|c| c.class == Class::Full && c.track_id == tid && c.room == room) {
                    continue;
                }
                if let Some(c) = cands.iter().find(|c| c.class == Class::Full && c.kind == kind && c.track_id == tid && !c.paused) {
                    Self::rehome(&mut s, i, c, rev, now, &mut ch);
                }
            }
            let cap = if kind == Kind::Audio { FULL_AUDIO } else { FULL_VIDEO };
            let mut desired: Vec<&Cand> = cands.iter().filter(|c| c.class == Class::Full && c.kind == kind && !c.paused).collect();
            let loaded_at: HashMap<(String, String), u64> = s
                .rows
                .iter()
                .filter(|r| r.class == Class::Full && r.kind == kind)
                .filter_map(|r| r.track.clone().map(|t| (t, r.loaded_at)))
                .collect();
            for c in &desired {
                if !loaded_at.contains_key(&(c.track_id.clone(), c.room.clone())) {
                    s.waiting.entry(c.track_id.clone()).or_insert(now);
                }
            }
            desired.sort_by(|a, b| {
                let ka = (a.track_id.clone(), a.room.clone());
                let kb = (b.track_id.clone(), b.room.clone());
                let ta = loaded_at.get(&ka).map(|t| (0u8, u64::MAX - t)).unwrap_or((1, s.waiting.get(&a.track_id).copied().unwrap_or(now)));
                let tb = loaded_at.get(&kb).map(|t| (0u8, u64::MAX - t)).unwrap_or((1, s.waiting.get(&b.track_id).copied().unwrap_or(now)));
                b.rank.cmp(&a.rank).then(ta.cmp(&tb))
            });
            let target: Vec<&Cand> = if kind == Kind::Audio {
                let held: Vec<&Cand> = desired
                    .iter()
                    .copied()
                    .filter(|c| {
                        c.rank > 0 && now.saturating_sub(c.rank as u64) < VOICE_HOLD_MS && loaded_at.contains_key(&(c.track_id.clone(), c.room.clone()))
                    })
                    .collect();
                let mut t = held.clone();
                for c in desired {
                    if t.len() >= cap {
                        break;
                    }
                    if !held.iter().any(|h| std::ptr::eq(*h, c)) {
                        t.push(c);
                    }
                }
                t
            } else {
                desired.into_iter().take(cap).collect()
            };
            let tset: BTreeSet<(String, String)> = target.iter().map(|c| (c.track_id.clone(), c.room.clone())).collect();
            for i in 0..s.rows.len() {
                let r = &s.rows[i];
                if r.class == Class::Full && r.kind == kind && r.track.as_ref().map(|t| !tset.contains(t)).unwrap_or(false) {
                    Self::unload(&mut s, i, rev, &mut ch);
                }
            }
            for c in target {
                let key = (c.track_id.clone(), c.room.clone());
                if s.rows.iter().any(|r| r.track.as_ref() == Some(&key) && r.class == Class::Full) {
                    s.waiting.remove(&c.track_id);
                    continue;
                }
                let free = (0..s.rows.len())
                    .filter(|&i| {
                        let r = &s.rows[i];
                        r.class == Class::Full && r.kind == kind && r.track.is_none()
                    })
                    .min_by_key(|&i| s.rows[i].mid);
                let full_rows = s.rows.iter().filter(|r| r.class == Class::Full && r.kind == kind).count();
                let i = match free {
                    Some(i) => Some(i),
                    None if full_rows < cap && s.rows.len() < self.limit() => Some(self.new_row(&mut s, kind, Class::Full)),
                    None => None,
                };
                if let Some(i) = i {
                    s.waiting.remove(&c.track_id);
                    Self::load(&mut s, i, c, rev, now, &mut ch);
                }
            }
        }
        let live: BTreeSet<String> = all.iter().map(|c| c.track_id.clone()).collect();
        let waits: BTreeSet<&str> = cands.iter().map(|c| c.track_id.as_str()).collect();
        s.waiting.retain(|k, _| waits.contains(k.as_str()));
        s.prefs.retain(|k, _| live.contains(k));
        let placed: BTreeSet<(String, String)> =
            s.rows.iter().filter(|r| r.class == Class::Full && r.kind == Kind::Audio).filter_map(|r| r.track.clone()).collect();
        let unplaced: BTreeSet<String> = cands
            .iter()
            .filter(|c| c.class == Class::Full && c.kind == Kind::Audio && !c.paused && !placed.contains(&(c.track_id.clone(), c.room.clone())))
            .map(|c| c.track_id.clone())
            .collect();
        let rooms: BTreeSet<&str> = all.iter().map(|c| c.room.as_str()).collect();
        s.gates.retain(|r, _| rooms.contains(r.as_str()));
        s.ready_at.retain(|r, _| rooms.contains(r.as_str()));
        out.unplaced_add = unplaced.difference(&s.unplaced).cloned().collect();
        out.unplaced_del = s.unplaced.difference(&unplaced).cloned().collect();
        s.unplaced = unplaced;
        if !ch.is_empty() || s.rows.len() != rows_before {
            s.arev = rev;
            out.changed = true;
        }
        out.changes = one_per_row(ch);
        out
    }

    fn ack_to(s: &mut State, acked: &AtomicU64, to: u64) -> Vec<(String, String)> {
        if to > acked.load(Ordering::Acquire) {
            acked.store(to, Ordering::Release);
        }
        let acked = acked.load(Ordering::Acquire);
        let mut became = Vec::new();
        for r in s.rows.iter_mut() {
            if r.state == SubState::Created && r.since <= acked
                && let Some(t) = &r.track
            {
                r.state = SubState::Active;
                became.push(t.clone());
            }
        }
        became
    }

    pub fn ready(&self, room: &str, arev: u64, now: u64) -> (bool, Vec<(String, String)>) {
        let Ok(mut s) = self.st.lock() else { return (false, Vec::new()) };
        let first = !s.ready_at.contains_key(room);
        if first {
            s.ready_at.insert(room.to_string(), now);
        }
        for g in s.gates.values() {
            g.0.store(true, Ordering::Release);
        }
        let to = s.arev.min(arev);
        let became = Self::ack_to(&mut s, &self.acked, to);
        (first, became)
    }

    pub fn ready_at(&self, room: &str) -> Option<u64> {
        self.st.lock().ok().and_then(|s| s.ready_at.get(room).copied())
    }

    pub fn gate_timeouts(&self, now: u64) -> GateRelease {
        let Ok(mut s) = self.st.lock() else { return GateRelease::default() };
        let mut out = Vec::new();
        let mut released = false;
        for (room, (g, since, latched)) in s.gates.iter_mut() {
            if !g.load(Ordering::Acquire) && now.saturating_sub(*since) >= T_GATE_MS {
                g.store(true, Ordering::Release);
                released = true;
                if !*latched {
                    let _ = std::mem::replace(latched, true);
                    out.push((room.clone(), now.saturating_sub(*since)));
                }
            }
        }
        let acked = self.acked.load(Ordering::Acquire);
        for r in s.rows.iter().filter(|r| r.since > acked && now.saturating_sub(r.shut_at) >= T_GATE_MS) {
            let Some((_, room)) = &r.track else { continue };
            released = true;
            if !out.iter().any(|(x, _)| x == room) {
                out.push((room.clone(), now.saturating_sub(r.shut_at)));
            }
        }
        let became = if released {
            let to = s.arev;
            Self::ack_to(&mut s, &self.acked, to)
        } else {
            Vec::new()
        };
        GateRelease { released: out, became }
    }

    pub fn pref(&self, track: &str) -> (u8, bool) {
        let p = self.st.lock().ok().and_then(|s| s.prefs.get(track).copied()).unwrap_or_default();
        (p.priority, p.paused)
    }

    pub fn layer_pref(&self, track: &str) -> Pref {
        self.st.lock().ok().and_then(|s| s.prefs.get(track).copied()).unwrap_or_default()
    }

    pub fn set_pref(&self, track: &str, priority: Option<u8>, paused: Option<bool>) -> bool {
        let Ok(mut s) = self.st.lock() else { return false };
        let e = s.prefs.entry(track.to_string()).or_default();
        let before = *e;
        if let Some(p) = priority {
            e.priority = p;
        }
        if let Some(p) = paused {
            e.paused = p;
        }
        (before.priority, before.paused) != (e.priority, e.paused)
    }

    pub fn set_caps(&self, track: &str, spatial: Option<u8>, temporal: Option<u8>) {
        let Ok(mut s) = self.st.lock() else { return };
        let e = s.prefs.entry(track.to_string()).or_default();
        if let Some(sp) = spatial {
            e.spatial = sp.min(crate::fwd::LAYER_TOP);
        }
        if let Some(t) = temporal {
            e.temporal = t.min(crate::sim::temporal::TL_TOP);
        }
    }

    pub fn row_of_track(&self, track: &str) -> Option<Arc<DownRow>> {
        self.st.lock().ok().and_then(|s| s.rows.iter().find(|r| r.track.as_ref().map(|t| t.0 == track).unwrap_or(false)).map(|r| r.down.clone()))
    }

    pub fn forget_room(&self, room: &str) {
        if let Ok(mut s) = self.st.lock() {
            s.gates.remove(room);
            s.ready_at.remove(room);
        }
    }
}

pub fn one_per_row(ch: Vec<Change>) -> Vec<Change> {
    let mut out: Vec<Change> = Vec::with_capacity(ch.len());
    for c in ch {
        match out.iter_mut().find(|x| Arc::ptr_eq(&x.down, &c.down)) {
            Some(x) => {
                x.new = c.new;
                x.rev = c.rev;
            }
            None => out.push(c),
        }
    }
    out
}

pub fn ext_table(m: &[ExtMap]) -> ExtTable {
    let id = |u: &str| m.iter().find(|e| e.uri == u).map(|e| e.id);
    ExtTable { mid: id(URI_MID), audio_level: id(URI_AUDIO_LEVEL), abs_send_time: id(URI_ABS_SEND_TIME), twcc: id(URI_TWCC) }
}

#[derive(Default)]
pub struct Tables {
    pub map: Mutex<HashMap<u64, Arc<Table>>>,
    pub floors: Mutex<HashMap<String, u64>>,
}

impl Tables {
    pub fn get(&self, conn: u64) -> Option<Arc<Table>> {
        self.map.lock().ok().and_then(|g| g.get(&conn).cloned())
    }

    pub fn insert(&self, t: Arc<Table>) {
        if let Ok(mut g) = self.map.lock() {
            g.insert(t.conn.id, t);
        }
    }

    pub fn remove(&self, conn: u64) -> Option<Arc<Table>> {
        self.map.lock().ok().and_then(|mut g| g.remove(&conn))
    }

    pub fn keep(&self, sid: &str, arev: u64) {
        if let Ok(mut g) = self.floors.lock() {
            let v = g.get(sid).copied().unwrap_or(0).max(arev);
            g.insert(sid.to_string(), v);
        }
    }

    pub fn floor(&self, sid: &str) -> u64 {
        self.floors.lock().ok().and_then(|g| g.get(sid).copied()).unwrap_or(0)
    }

    pub fn forget(&self, sid: &str) {
        if let Ok(mut g) = self.floors.lock() {
            g.remove(sid);
        }
    }
}


pub fn red_fmtp_points_at(fmtp: &str, opus: u8) -> bool {
    let tokens = fmtp.trim().split('/');
    let n = tokens.clone().count();
    (2..=32).contains(&n) && tokens.into_iter().all(|t| t.parse::<u8>() == Ok(opus))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::Role;

    fn cand(id: &str, room: &str, kind: Kind, class: Class, rank: i64) -> Cand {
        Cand { track_id: id.into(), room: room.into(), kind, class, codec: if kind == Kind::Audio { "opus".into() } else { "H264".into() }, rank, paused: false }
    }

    #[test]
    fn arev_carries_across_peers_of_a_session() {
        let ts = Tables::default();
        let a = Table::new(Transport::new(1, "u", "", Role::Both, 0, false), PcMode::Two, 40);
        let c = vec![cand("ptt-a-audio", "a", Kind::Audio, Class::Slot, 0)];
        a.sync(&c, 1);
        a.sync(&[], 2);
        let before = a.arev();
        assert!(before > 0);
        ts.keep("s1", before);
        let b = Table::new(Transport::new(2, "u", "", Role::Both, 0, false), PcMode::Two, 40);
        b.carry(ts.floor("s1") + 1);
        assert_eq!(b.arev(), before + 1, "연:SUB.type.MlineTable arev continues per session across a new Peer · the new Peer's table is a change");
        b.sync(&c, 3);
        assert!(b.arev() > before, "연:SUB.type.MlineTable the next table of the new Peer is newer than any the session saw");
        ts.forget("s1");
        assert_eq!(ts.floor("s1"), 0);
    }

    #[test]
    fn later_join_tags_are_ignored_and_only_a_difference_is_reported() {
        let t = Table::new(Transport::new(1, "u", "", Role::Both, 0, false), PcMode::One, 40);
        let opus = |pt| JoinCodec { kind: Kind::Audio, pt, name: "opus".into(), fmtp: None, rtx_pt: None };
        let h264 =
            JoinCodec { kind: Kind::Video, pt: 102, name: "H264".into(), fmtp: Some("packetization-mode=1;profile-level-id=42e01f".into()), rtx_pt: Some(103) };
        let mid = |id| vec![ExtMap { id, uri: URI_MID.into() }];
        assert!(t.seed(&[opus(111), h264.clone()], &mid(1), false).is_empty(), "first join seeds the table");
        assert!(t.seed(&[opus(111), h264.clone()], &mid(1), false).is_empty(), "정:IMPL-SUB-SUBSCRIBER-TABLE same tags on a later join are not an exception");
        let d = t.seed(&[opus(109), h264], &mid(3), false);
        assert_eq!(d.len(), 2, "{d:?}");
        assert!(d[0].ends_with(":111>109") && d[1].ends_with(":1>3"), "정:IMPL-SUB-SUBSCRIBER-TABLE a later join that differs is ignored and reported {d:?}");
        assert_eq!(t.ext.load().mid, Some(1), "ignored — the seeded table stays");
    }

    #[test]
    fn slot_rows_and_reuse() {
        let tr = Transport::new(1, "u", "", Role::Both, 0, false);
        let t = Table::new(tr, PcMode::Two, 40);
        let c = vec![cand("ptt-a-audio", "a", Kind::Audio, Class::Slot, 0), cand("ptt-a-video", "a", Kind::Video, Class::Slot, 0)];
        let o = t.sync(&c, 1);
        assert!(o.changed && !o.mid_limit);
        assert_eq!(t.snapshot("e").mlines.len(), 2);
        assert_eq!(t.snapshot("e").codecs.audio[0].pt, 111);
        let o = t.sync(&[], 2);
        assert_eq!(o.changes.len(), 2);
        let c2 = vec![cand("ptt-b-audio", "b", Kind::Audio, Class::Slot, 0), cand("ptt-b-video", "b", Kind::Video, Class::Slot, 0)];
        t.sync(&c2, 3);
        let snap = t.snapshot("e");
        assert_eq!(snap.mlines.len(), 2);
        assert_eq!(snap.mlines[0].room_id.as_deref(), Some("b"));
        assert_eq!(snap.arev, 3);
    }

    #[test]
    fn slot_budget_mid_limit() {
        let tr = Transport::new(1, "u", "", Role::Both, 0, false);
        let t = Table::new(tr, PcMode::One, 2);
        assert!(!t.sync(&[cand("ptt-a-audio", "a", Kind::Audio, Class::Slot, 0), cand("ptt-a-video", "a", Kind::Video, Class::Slot, 0)], 1).mid_limit);
        let more = vec![
            cand("ptt-a-audio", "a", Kind::Audio, Class::Slot, 0),
            cand("ptt-a-video", "a", Kind::Video, Class::Slot, 0),
            cand("ptt-b-audio", "b", Kind::Audio, Class::Slot, 0),
        ];
        assert!(t.sync(&more, 2).mid_limit);
        assert_eq!(t.snapshot("e").mlines[0].mid, "32");
    }

    #[test]
    fn slot_budget_is_all_or_nothing() {
        let tr = Transport::new(1, "u", "", Role::Both, 0, false);
        let t = Table::new(tr, PcMode::Two, 3);
        let a = vec![cand("ptt-a-audio", "a", Kind::Audio, Class::Slot, 0), cand("ptt-a-video", "a", Kind::Video, Class::Slot, 0)];
        assert!(!t.sync(&a, 1).mid_limit);
        let before = t.snapshot("e");
        let mut ab = a.clone();
        ab.push(cand("ptt-b-audio", "b", Kind::Audio, Class::Slot, 0));
        ab.push(cand("ptt-b-video", "b", Kind::Video, Class::Slot, 0));
        let o = t.sync(&ab, 2);
        assert!(o.mid_limit && o.changes.is_empty(), "정:IMPL-ROOM-JOIN ⑤ budget short loads nothing");
        assert_eq!(o.budget, Some((3, 2)));
        let after = t.snapshot("e");
        assert_eq!((after.arev, after.mlines.len()), (before.arev, before.mlines.len()), "정:IMPL-ROOM-JOIN ⑤ no row made · arev unchanged");
        assert!(!t.sync(&a, 3).changed, "정:IMPL-ROOM-JOIN ⑤ rollback resync changes nothing");
    }

    #[test]
    fn sync_ends_and_stays_bounded_on_extreme_inputs() {
        for budget in [0usize, 1, 2, 40, usize::MAX] {
            let t = Table::new(Transport::new(1, "u", "", Role::Both, 0, false), PcMode::Two, budget);
            let mut big: Vec<Cand> = (0..2_000)
                .map(|i| cand(&format!("t{i}"), &format!("r{}", i % 7), if i % 2 == 0 { Kind::Audio } else { Kind::Video }, Class::Full, [i64::MIN, -1, 0, 1, i64::MAX][i % 5]))
                .collect();
            big.extend((0..50).map(|i| cand(&format!("ptt-r{i}-audio"), &format!("r{i}"), Kind::Audio, Class::Slot, 0)));
            big.push(cand("t0", "r0", Kind::Audio, Class::Full, 0));
            let mut paused = big.clone();
            for c in &mut paused {
                c.paused = true;
            }
            for (k, c) in [&big[..], &[], &paused[..], &big[..1], &big[..]].iter().enumerate() {
                let _ = t.sync(c, 1 + k as u64);
                let snap = t.snapshot("e");
                let full_rows = snap.mlines.len();
                assert!(full_rows <= FULL_AUDIO + FULL_VIDEO + budget.min(1_000), "줄 수가 상한을 넘는다 — 예산 {budget} · {full_rows}");
                let mut ssrcs: Vec<u32> = snap.mlines.iter().map(|m| m.ssrc).collect();
                ssrcs.sort_unstable();
                ssrcs.dedup();
                assert_eq!(ssrcs.len(), snap.mlines.len(), "줄 SSRC 가 겹친다");
            }
        }
    }

    fn vid(id: &str, codec: &str, rank: i64) -> Cand {
        Cand { codec: codec.into(), ..cand(id, "r", Kind::Video, Class::Full, rank) }
    }

    fn loaded(t: &Table) -> Vec<String> {
        t.snapshot("e").mlines.iter().filter_map(|m| m.track_id.clone()).collect()
    }

    #[test]
    fn rehome_waits_for_ack() {
        let tr = Transport::new(1, "u", "", Role::Both, 0, false);
        let t = Table::new(tr, PcMode::Two, 40);
        t.sync(&[cand("a", "r1", Kind::Audio, Class::Full, 0)], 1);
        t.ready("r1", t.snapshot("e").arev, 2);
        let row = t.rows()[0].clone();
        assert!(row.open(), "정:IMPL-SUB-TABLE loaded and acked row sends");
        let o = t.sync(&[cand("a", "r2", Kind::Audio, Class::Full, 0)], 3);
        assert!(o.changed);
        assert_eq!(t.rows()[0].mid, row.mid, "정:IMPL-AFF-PUB-MOVE same row after the move");
        assert!(!row.open(), "정:IMPL-SUB-TABLE S-sym-IMPL-SUB-TABLE-3 since = the arev that moved the row · the send path drops a closed row · not sent before ack");
        t.ready("r2", t.snapshot("e").arev, 4);
        assert!(row.open(), "정:IMPL-SUB-TABLE S-sym-IMPL-SUB-TABLE-3 sends again once the new arev is acked");
    }

    #[test]
    fn ready_gate_opens_at_timeout() {
        let tr = Transport::new(1, "u", "", Role::Both, 0, false);
        let t = Table::new(tr, PcMode::Two, 40);
        t.sync(&[vid("v", "H264", 0)], 1_000);
        let g = t.rows()[0].gate.load_full().expect("video row has a gate");
        assert!(!g.load(Ordering::Acquire));
        let row = t.rows()[0].clone();
        assert!(t.gate_timeouts(1_000 + T_GATE_MS - 1).released.is_empty(), "정:IMPL-SUB-READY-GATE not before T-gate");
        assert!(!row.open(), "연:RULE-SUB-EGRESS-ACKED the row stays shut before T-gate");
        let GateRelease { released, became } = t.gate_timeouts(1_000 + T_GATE_MS);
        assert_eq!(released, vec![("r".to_string(), T_GATE_MS)], "정:IMPL-SUB-READY-GATE released at T-gate");
        assert!(g.load(Ordering::Acquire), "정:IMPL-SUB-READY-GATE gate open without READY");
        assert!(row.open(), "연:RULE-SUB-TGATE the safety net also confirms the turn — the row flows after T-gate");
        assert_eq!(became, vec![("v".to_string(), "r".to_string())], "정:RULE-SUB-STATE the row confirmed by T-gate becomes Active");
        assert!(t.gate_timeouts(1_000 + 2 * T_GATE_MS).released.is_empty(), "정:IMPL-SUB-READY-GATE observed once");
    }

    #[test]
    fn another_codec_takes_an_empty_row_and_the_table_material_stays() {
        let tr = Transport::new(1, "u", "", Role::Both, 0, false);
        let t = Table::new(tr, PcMode::Two, 40);
        let h: Vec<Cand> = (0..FULL_VIDEO).map(|i| vid(&format!("h{i}"), "H264", 0)).collect();
        for i in 0..h.len() {
            t.sync(&h[..=i], 10 + i as u64);
        }
        assert_eq!(loaded(&t).len(), FULL_VIDEO);
        let before = t.snapshot("e");
        t.sync(&[], 100);
        let o = t.sync(&[vid("p", "VP8", 0)], 200);
        assert!(o.changed);
        let snap = t.snapshot("e");
        assert_eq!(snap.mlines.len(), before.mlines.len(), "연:RULE-SUB-FILL no new row — an empty row of the same kind takes another codec");
        assert_eq!(snap.codecs, before.codecs, "연:RULE-SUB-TABLE-SERVER the codec list is the connection's and does not change");
        let names: Vec<&str> = snap.codecs.video.iter().map(|c| c.codec.as_str()).collect();
        assert_eq!(names, vec!["VP8", "H264"], "연:SUB.type.MlineTable 2pc video rows carry every supported video codec");
        let row = snap.mlines.iter().find(|m| m.track_id.as_deref() == Some("p")).expect("연:RULE-SUB-FILL VP8 gets an empty row");
        assert_eq!(row.mid, snap.mlines.iter().filter(|m| m.kind == Kind::Video).map(|m| m.mid.clone()).min_by_key(|m| m.parse::<u32>().unwrap_or(0)).unwrap(), "정:IMPL-SUB-TABLE the smallest empty mid first");
    }

    #[test]
    fn a_codec_the_connection_cannot_take_gets_no_row_and_no_cap_seat() {
        let t = Table::new(Transport::new(1, "u", "", Role::Both, 0, false), PcMode::One, 40);
        let h264 = JoinCodec { kind: Kind::Video, pt: 102, name: "H264".into(), fmtp: Some("packetization-mode=1;profile-level-id=42e01f".into()), rtx_pt: Some(103) };
        let opus = JoinCodec { kind: Kind::Audio, pt: 111, name: "opus".into(), fmtp: None, rtx_pt: None };
        t.seed(&[opus, h264], &[], false);
        let names: Vec<String> = t.snapshot("e").codecs.video.iter().map(|c| c.codec.clone()).collect();
        assert_eq!(names, vec!["H264".to_string()], "연:SUB.type.MlineTable 1pc video list = join tags ∩ supported");
        let mut c: Vec<Cand> = (0..FULL_VIDEO).map(|i| vid(&format!("h{i}"), "H264", 0)).collect();
        c.push(vid("v", "VP8", 255));
        t.sync(&c, 10);
        let l = loaded(&t);
        assert!(!l.contains(&"v".to_string()), "연:RULE-SUB-NO-ASSIGN-NO-SDP a codec outside the list gets no row");
        assert_eq!(l.len(), FULL_VIDEO, "정:IMPL-SUB-TABLE the untakeable track does not take a cap seat even at top priority");
        t.sync(&[slot_v("x", "VP8")], 20);
        assert!(t.snapshot("e").mlines.iter().all(|m| m.room_id.as_deref() != Some("x")), "정:IMPL-SUB-TABLE no slot video row for a room codec the connection cannot take");
    }

    #[test]
    fn victim_tie_is_least_recently_loaded() {
        let tr = Transport::new(1, "u", "", Role::Both, 0, false);
        let t = Table::new(tr, PcMode::Two, 40);
        let mut c: Vec<Cand> = Vec::new();
        for i in 0..FULL_VIDEO {
            c.push(vid(&format!("v{i}"), "H264", 0));
            t.sync(&c, 10 + i as u64);
        }
        c.push(vid("hot", "H264", 5));
        t.sync(&c, 100);
        let l = loaded(&t);
        assert!(l.contains(&"hot".to_string()));
        assert!(!l.contains(&"v0".to_string()), "정:IMPL-SUB-TABLE tie victim = least recently loaded (v0) · loaded {l:?}");
    }

    fn full_then_waiters(waiters: &[(&str, i64, u64)]) -> (Table, Vec<Cand>) {
        let tr = Transport::new(1, "u", "", Role::Both, 0, false);
        let t = Arc::try_unwrap(Table::new(tr, PcMode::Two, 40)).ok().expect("one owner");
        let mut c: Vec<Cand> = (0..FULL_VIDEO).map(|i| vid(&format!("v{i}"), "H264", 1)).collect();
        t.sync(&c, 1);
        for (id, rank, at) in waiters {
            c.push(vid(id, "H264", *rank));
            t.sync(&c, *at);
        }
        (t, c)
    }

    #[test]
    fn refill_tie_is_longest_wait() {
        let (t, mut c) = full_then_waiters(&[("late", 0, 20), ("early", 0, 10)]);
        assert!(!loaded(&t).contains(&"early".to_string()) && !loaded(&t).contains(&"late".to_string()));
        c.retain(|x| x.track_id != "v0");
        t.sync(&c, 30);
        let l = loaded(&t);
        assert!(l.contains(&"early".to_string()) && !l.contains(&"late".to_string()), "정:IMPL-SUB-TABLE tie at refill = longest wait · {l:?}");
    }

    #[test]
    fn refill_rank_beats_wait() {
        let (t, mut c) = full_then_waiters(&[("old", 0, 10), ("hi", 1, 20)]);
        c.retain(|x| x.track_id != "v0");
        t.sync(&c, 30);
        let l = loaded(&t);
        assert!(l.contains(&"hi".to_string()) && !l.contains(&"old".to_string()), "정:IMPL-SUB-TABLE refill order = rank first · {l:?}");
    }

    fn aud(id: &str, rank: i64) -> Cand {
        cand(id, "r", Kind::Audio, Class::Full, rank)
    }

    #[test]
    fn audio_hold_keeps_recent_speaker() {
        let tr = Transport::new(1, "u", "", Role::Both, 0, false);
        let t = Table::new(tr, PcMode::Two, 40);
        let mut c: Vec<Cand> = (0..FULL_AUDIO).map(|i| aud(&format!("a{i}"), 10_000 + i as i64)).collect();
        t.sync(&c, 10_000);
        c[0].rank = 10_500;
        for x in c.iter_mut().skip(1) {
            x.rank = 10_900;
        }
        c.push(aud("x", 10_950));
        let o = t.sync(&c, 11_000);
        let l = loaded(&t);
        assert!(!l.contains(&"x".to_string()) && l.contains(&"a0".to_string()), "정:IMPL-SUB-TABLE audio 비우기 유지 H — a0 가 말한 지 500 ms · {l:?}");
        assert_eq!(o.unplaced_add, vec!["x".to_string()], "정:IMPL-SUB-TABLE 줄 밖 표지 — x 가 줄 밖");
        let o = t.sync(&c, 10_500 + VOICE_HOLD_MS);
        let l = loaded(&t);
        assert!(l.contains(&"x".to_string()) && !l.contains(&"a0".to_string()), "정:IMPL-SUB-TABLE H 를 넘은 a0 를 비우고 x 를 싣는다 · {l:?}");
        assert_eq!(o.unplaced_del, vec!["x".to_string()]);
        assert_eq!(o.unplaced_add, vec!["a0".to_string()]);
    }

    #[test]
    fn audio_hold_does_not_touch_video() {
        let tr = Transport::new(1, "u", "", Role::Both, 0, false);
        let t = Table::new(tr, PcMode::Two, 40);
        let mut c: Vec<Cand> = (0..FULL_VIDEO).map(|i| vid(&format!("v{i}"), "H264", 1)).collect();
        t.sync(&c, 10_000);
        c.push(vid("hot", "H264", 5));
        let o = t.sync(&c, 10_001);
        assert!(loaded(&t).contains(&"hot".to_string()));
        assert!(o.unplaced_add.is_empty() && o.unplaced_del.is_empty(), "줄 밖 표지는 audio 만");
    }

    #[test]
    fn full_cap_reassigns_by_rank() {
        let tr = Transport::new(1, "u", "", Role::Both, 0, false);
        let t = Table::new(tr, PcMode::Two, 40);
        let mut c: Vec<Cand> = (0..FULL_VIDEO).map(|i| cand(&format!("v{i}"), "r", Kind::Video, Class::Full, 0)).collect();
        t.sync(&c, 1);
        c.push(cand("hot", "r", Kind::Video, Class::Full, 5));
        let o = t.sync(&c, 2);
        assert_eq!(o.changes.len(), 1, "정:IMPL-SUB-TABLE one row command per row per turn — the emptied row reloaded in the same turn is one change");
        let ch = &o.changes[0];
        assert!(ch.old.is_some() && ch.new.as_ref().map(|n| n.0.as_str()) == Some("hot"), "정:IMPL-SUB-TABLE the one change carries the evicted track out and the new track in");
        let snap = t.snapshot("e");
        assert_eq!(snap.mlines.len(), FULL_VIDEO);
        assert!(snap.mlines.iter().any(|m| m.track_id.as_deref() == Some("hot")));
    }

    fn room_cands(room: &str) -> Vec<Cand> {
        vec![cand(&format!("ptt-{room}-audio"), room, Kind::Audio, Class::Slot, 0), cand(&format!("ptt-{room}-video"), room, Kind::Video, Class::Slot, 0)]
    }

    fn gate_open(t: &Table, track: &str) -> Option<bool> {
        t.row_of_track(track).and_then(|r| r.gate.load_full()).map(|g| g.load(Ordering::Acquire))
    }

    fn remembers(t: &Table, room: &str) -> (bool, bool) {
        t.st.lock().map(|s| (s.gates.contains_key(room), s.ready_at.contains_key(room))).unwrap_or((true, true))
    }

    #[test]
    fn a_resync_that_loses_a_room_forgets_its_gate_and_first_ready() {
        let t = Table::new(Transport::new(1, "u", "", Role::Both, 0, false), PcMode::Two, 40);
        let mut x = room_cands("x");
        x.push(cand("v", "x", Kind::Video, Class::Full, 0));
        t.sync(&x, 1);
        assert_eq!(gate_open(&t, "v"), Some(false), "정:IMPL-SUB-READY-GATE a loaded full video row starts behind a closed gate");
        t.ready("x", t.arev(), 2);
        assert_eq!(gate_open(&t, "v"), Some(true));
        assert_eq!(remembers(&t, "x"), (true, true));
        let mut y = room_cands("y");
        y.push(cand("w", "y", Kind::Video, Class::Full, 0));
        t.sync(&y, 3);
        assert_eq!(remembers(&t, "x"), (false, false), "정:IMPL-SUB-READY-GATE the resync that loses room x forgets its gate and its first READY time");
        assert_eq!(remembers(&t, "y"), (true, false), "정:IMPL-SUB-READY-GATE the room that is among the targets keeps the gate this resync built");
        t.sync(&x, 4);
        assert_eq!(gate_open(&t, "v"), Some(false), "정:IMPL-SUB-READY-GATE coming back to room x builds a new closed gate — the opened one is not reused");
        assert!(t.ready_at("x").is_none(), "정:IMPL-SUB-READY-GATE the first READY time of the earlier stay is gone");
    }

    #[test]
    fn a_resync_refused_at_the_row_limit_forgets_nothing() {
        let t = Table::new(Transport::new(1, "u", "", Role::Both, 0, false), PcMode::Two, 2);
        let mut x = room_cands("x");
        x.push(cand("v", "x", Kind::Video, Class::Full, 0));
        t.sync(&x, 1);
        t.ready("x", t.arev(), 2);
        let mut more = room_cands("y");
        more.extend(room_cands("z"));
        assert!(t.sync(&more, 3).mid_limit);
        assert_eq!(remembers(&t, "x"), (true, true), "정:IMPL-SUB-READY-GATE a resync that returns at the row limit judges nothing and forgets nothing");
        assert_eq!(gate_open(&t, "v"), Some(true));
    }

    fn slot_v(room: &str, codec: &str) -> Cand {
        Cand { track_id: format!("ptt-{room}-video"), room: room.into(), kind: Kind::Video, class: Class::Slot, codec: codec.into(), rank: 0, paused: false }
    }

    fn slot_lines(t: &Table) -> Vec<(u16, Option<String>)> {
        t.snapshot("l1").mlines.iter().map(|m| (m.mid.parse().unwrap_or(u16::MAX), m.room_id.clone())).collect()
    }

    #[test]
    fn slot_rows_serve_rooms_of_other_codecs_without_a_new_row() {
        let t = Table::new(Transport::new(1, "u", "", Role::Both, 0, false), PcMode::Two, 2);
        t.sync(&[slot_v("a", "H264")], 10);
        t.sync(&[slot_v("a", "H264"), slot_v("b", "VP8")], 20);
        let before = t.snapshot("l1");
        t.sync(&[], 30);
        assert_eq!(slot_lines(&t), vec![(0, None), (1, None)], "stand check — the share of two is full and both slot rows are empty");
        let out = t.sync(&[slot_v("c", "VP8"), slot_v("d", "H264")], 40);
        assert!(!out.mid_limit, "연:RULE-SUB-FILL two empty slot rows serve two rooms whatever their codecs");
        assert_eq!(slot_lines(&t), vec![(0, Some("c".into())), (1, Some("d".into()))], "정:IMPL-SUB-TABLE the smallest empty mid first — no codec matching");
        assert_eq!(t.snapshot("l1").codecs, before.codecs, "연:RULE-SUB-TABLE-SERVER the material stays — no SDP change");
    }
}
