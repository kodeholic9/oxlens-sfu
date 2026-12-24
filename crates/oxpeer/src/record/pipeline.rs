// author: kodeholic (powered by Claude)
// spec: v1.14 · SDK:RULE-PLAT-REC-PIPE · SDK:RULE-PLAT-REC-SPLIT · model: claude-opus-5-5
//! 녹음 파이프라인(SDK:RULE-PLAT-REC-PIPE · REC-SPLIT) — 레코드 하나를 받아 출력 열을 돌려주는 ★순수 상태기.
//! 분기(줄 → 트랙 · CSRC → 출처) → 조립(차례가 선 패킷 · `gap` 은 깨진 프레임 · 영상은 키프레임부터) → 시간축(SR → UTC) → 분할 정책.
//! ★시스템 시계를 읽지 않는다 — 시간은 레코드의 `log_time` 과 RTP · SR 뿐이다. 그래서 라이브 레코드열과 파일 레코드열이 같으면 출력도 같다.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde_json::Value;

use super::{Channel, Record};
use crate::link::depack::{self, Codec};
use crate::link::transport::rtp_header;

const NTP_UNIX: u64 = 2_208_988_800;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    Utterance,
    Span { time_ns: u64, bytes: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub segment: Option<u64>,
    pub room: String,
    pub track_id: String,
    pub owner: Option<String>,
    pub kind: String,
    pub codec: String,
    pub ssrc: u32,
    pub source: Option<u32>,
    pub user_id: Option<String>,
    pub keyframe: bool,
    pub rtp_ts: u32,
    pub utc_ns: Option<u64>,
    pub log_time: u64,
    pub seq_first: u16,
    pub seq_last: u16,
    pub rec_first: u32,
    pub rec_last: u32,
    pub data: Vec<u8>,
    pub filled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentKind {
    Opened,
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub event: SegmentKind,
    pub id: u64,
    pub room: String,
    pub track_id: String,
    pub owner: Option<String>,
    pub kind: String,
    pub codec: String,
    pub source: Option<u32>,
    pub user_id: Option<String>,
    pub first_utc_ns: Option<u64>,
    pub last_utc_ns: Option<u64>,
    pub first_log_time: u64,
    pub last_log_time: u64,
    pub frames: u64,
    pub bytes: u64,
    pub filled: u64,
    pub reason: Option<&'static str>,
    pub utterance: Option<u64>,
    pub talk: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Frame(Frame),
    Segment(Segment),
    Orphan(Frame),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    room: String,
    track_id: String,
    kind: String,
    codec: String,
    codecs: Vec<(u8, String)>,
}

struct Asm {
    ts: u32,
    data: Vec<u8>,
    key: bool,
    broken: bool,
    source: Option<u32>,
    log_time: u64,
    seq_first: u16,
    seq_last: u16,
    rec_first: u32,
    rec_last: u32,
}

#[derive(Default)]
struct Line {
    asm: Option<Asm>,
    need_key: bool,
    codec: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub records: u64,
    pub packets: u64,
    pub unrouted: u64,
    pub frames: u64,
    pub broken: u64,
    pub before_key: u64,
    pub filled: u64,
    pub late: u64,
    pub other_speaker: u64,
    pub unheld: u64,
}

#[derive(Clone)]
struct Speaker {
    seq: Option<u64>,
    sources: Vec<u32>,
    utt: u64,
    talk: Option<String>,
}

struct Ending {
    old: Speaker,
    deadline: u64,
    reason: &'static str,
}

impl Speaker {
    fn owns(&self, src: Option<u32>) -> bool {
        match src {
            Some(c) => self.sources.is_empty() || self.sources.contains(&c),
            None => false,
        }
    }
}

const HOLD_BEFORE_TAKEN_NS: u64 = 1_000_000_000;
const ENDING_GRACE_NS: u64 = 200_000_000;

#[derive(Clone, Copy)]
struct Tail {
    end_ts: u32,
    toc: u8,
    carry: u64,
    utc_end: Option<u64>,
    ssrc: u32,
    end_log: u64,
}

const GAP_MAX_SAMPLES: u64 = 5 * 60 * 48_000;

pub struct Pipeline {
    policy: Policy,
    gap_max: u64,
    tails: HashMap<String, Tail>,
    rows: HashMap<u32, Row>,
    owners: HashMap<String, Option<String>>,
    sources: HashMap<u32, String>,
    src_tracks: HashMap<u32, String>,
    listed: HashMap<String, BTreeSet<String>>,
    present: HashMap<String, BTreeSet<String>>,
    lines: HashMap<u32, Line>,
    sr: HashMap<u32, (u64, u32)>,
    open: BTreeMap<String, Segment>,
    next_id: u64,
    counts: Counts,
    speaking: HashMap<String, Speaker>,
    held: HashMap<String, Vec<Frame>>,
    ending: BTreeMap<String, Ending>,
    next_utt: u64,
    last_at: u64,
}

impl Pipeline {
    pub fn new(policy: Policy) -> Pipeline {
        Pipeline { policy, gap_max: GAP_MAX_SAMPLES, tails: HashMap::new(), rows: HashMap::new(), owners: HashMap::new(), sources: HashMap::new(), src_tracks: HashMap::new(), listed: HashMap::new(), present: HashMap::new(), lines: HashMap::new(), sr: HashMap::new(), open: BTreeMap::new(), next_id: 0, counts: Counts::default(), speaking: HashMap::new(), held: HashMap::new(), ending: BTreeMap::new(), next_utt: 0, last_at: 0 }
    }

    pub fn with_gap_max(mut self, d: std::time::Duration) -> Pipeline {
        self.gap_max = (d.as_millis() as u64) * 48;
        self
    }

    pub fn counts(&self) -> &Counts {
        &self.counts
    }

    pub fn push(&mut self, r: &Record) -> Vec<Output> {
        self.counts.records += 1;
        self.last_at = self.last_at.max(r.log_time);
        let mut out = Vec::new();
        let due: Vec<String> = self.ending.iter().filter(|(_, e)| r.log_time > e.deadline).map(|(k, _)| k.clone()).collect();
        for room in due {
            self.end_utterance(&room, r.log_time, &mut out);
        }
        match &r.channel {
            Channel::Rtp(ssrc) => self.rtp(*ssrc, r, &mut out),
            Channel::Track => self.track(&r.data, &mut out),
            Channel::Floor => self.floor(&r.data, r.log_time, &mut out),
            Channel::Sr => {
                if let Ok(v) = serde_json::from_slice::<Value>(&r.data)
                    && let (Some(s), Some(n), Some(t)) = (v["ssrc"].as_u64(), v["ntp"].as_u64(), v["rtp"].as_u64())
                {
                    self.sr.insert(s as u32, (n, t as u32));
                }
            }
            Channel::Gap => {
                if let Ok(v) = serde_json::from_slice::<Value>(&r.data)
                    && let Some(s) = v["ssrc"].as_u64()
                {
                    let video = self.rows.get(&(s as u32)).is_some_and(|x| x.kind == "video");
                    let codec = self.rows.get(&(s as u32)).map(|x| x.codec.clone()).unwrap_or_default();
                    let line = self.lines.entry(s as u32).or_insert_with(|| Line { asm: None, need_key: video, codec });
                    if let Some(a) = line.asm.as_mut() {
                        a.broken = true;
                    }
                    if video {
                        line.need_key = true;
                    }
                }
            }
            Channel::Session | Channel::Tick => {}
        }
        out
    }

    pub fn finish(&mut self) -> Vec<Output> {
        let mut out = Vec::new();
        let ending: Vec<String> = self.ending.keys().cloned().collect();
        for room in ending {
            self.end_utterance(&room, self.last_at, &mut out);
        }
        let mut rooms: Vec<String> = self.held.keys().cloned().collect();
        rooms.sort();
        for r in rooms {
            for f in self.held.remove(&r).unwrap_or_default() {
                self.counts.unheld += 1;
                out.push(Output::Orphan(f));
            }
        }
        let mut segs: Vec<Segment> = std::mem::take(&mut self.open).into_values().collect();
        segs.sort_by_key(|s| s.id);
        out.extend(segs.into_iter().map(|mut s| {
            s.event = SegmentKind::Closed;
            s.reason = Some("end");
            Output::Segment(s)
        }));
        out
    }

    fn track(&mut self, data: &[u8], out: &mut Vec<Output>) {
        let Ok(v) = serde_json::from_slice::<Value>(data) else { return };
        let Some(room) = v["room"].as_str() else { return };
        let mut personal: BTreeSet<String> = BTreeSet::new();
        let mut all: BTreeSet<String> = BTreeSet::new();
        for t in v["tracks"].as_array().into_iter().flatten() {
            let Some(tid) = t["track_id"].as_str() else { continue };
            all.insert(tid.to_string());
            self.owners.insert(tid.to_string(), t["user_id"].as_str().map(str::to_string));
            if let (Some(c), Some(u)) = (t["csrc"].as_u64(), t["user_id"].as_str()) {
                self.sources.insert(c as u32, u.to_string());
                self.src_tracks.insert(c as u32, tid.to_string());
            }
            if t["user_id"].as_str().is_some() {
                personal.insert(tid.to_string());
            }
        }
        self.present.insert(room.to_string(), all);
        let before = self.listed.insert(room.to_string(), personal.clone()).unwrap_or_default();
        for tid in before.difference(&personal) {
            self.close(&format!("track/{tid}"), "track", out);
        }
        let mut now: HashMap<u32, Row> = HashMap::new();
        for (k, x) in v["rows"].as_object().into_iter().flatten() {
            let Ok(ssrc) = k.parse::<u32>() else { continue };
            let row = match x {
                Value::String(tid) => Row { room: room.to_string(), track_id: tid.clone(), kind: String::new(), codec: String::new(), codecs: Vec::new() },
                o => {
                    let codecs: Vec<(u8, String)> = o["codecs"].as_array().into_iter().flatten().filter_map(|c| Some((u8::try_from(c["pt"].as_u64()?).ok()?, c["codec"].as_str()?.to_string()))).collect();
                    let codec = codecs.first().map(|c| c.1.clone()).or_else(|| o["codec"].as_str().map(str::to_string)).unwrap_or_default();
                    Row {
                        room: room.to_string(),
                        track_id: o["track_id"].as_str().unwrap_or_default().to_string(),
                        kind: o["kind"].as_str().unwrap_or_default().to_string(),
                        codec,
                        codecs,
                    }
                }
            };
            now.insert(ssrc, row);
        }
        let mut gone: Vec<u32> = self.rows.iter().filter(|(k, r)| r.room == room && now.get(k) != Some(r)).map(|(k, _)| *k).collect();
        gone.sort_unstable();
        let carried: HashSet<&str> = now.values().map(|r| r.track_id.as_str()).collect();
        let mut slots: BTreeSet<String> = BTreeSet::new();
        for k in gone {
            if let Some(old) = self.rows.remove(&k) {
                self.lines.remove(&k);
                if self.owners.get(&old.track_id).cloned().flatten().is_none() && !carried.contains(old.track_id.as_str()) {
                    slots.insert(old.track_id);
                }
            }
        }
        for tid in slots {
            self.close(&format!("track/{tid}"), "track", out);
        }
        for (k, r) in now {
            self.rows.entry(k).or_insert(r);
        }
    }

    fn floor(&mut self, data: &[u8], at: u64, out: &mut Vec<Output>) {
        let Ok(v) = serde_json::from_slice::<Value>(data) else { return };
        let Some(room) = v["room"].as_str().map(str::to_string) else { return };
        let (taken, opens) = match v["event"].as_str() {
            Some("taken") => (true, true),
            Some("granted") => (true, false),
            Some("idle") => (false, false),
            _ => return,
        };
        let sources: Vec<u32> = v["sources"].as_array().into_iter().flatten().filter_map(Value::as_u64).map(|c| c as u32).collect();
        if let Some(u) = v["user_id"].as_str() {
            for c in &sources {
                self.sources.insert(*c, u.to_string());
            }
        }
        if self.policy != Policy::Utterance {
            return;
        }
        let seq = v["seq"].as_u64();
        let talk = v["talk"].as_str().filter(|t| !t.is_empty());
        if opens && let Some(sp) = self.speaking.get_mut(&room).filter(|sp| same_talk(sp, seq, talk)) {
            sp.seq = seq;
            if !sources.is_empty() {
                sp.sources = sources;
            }
            return;
        }
        if let Some(old) = self.speaking.remove(&room) {
            if self.ending.contains_key(&room) {
                self.end_utterance(&room, at, out);
            }
            let open = self.open.values().any(|s| s.room == room && s.owner.is_none());
            if open {
                self.ending.insert(room.clone(), Ending { old, deadline: at.saturating_add(ENDING_GRACE_NS), reason: if taken { "taken" } else { "idle" } });
            }
        }
        if opens {
            let sp = Speaker { seq, sources, utt: self.next_utt, talk: v["talk"].as_str().filter(|t| !t.is_empty()).map(str::to_string) };
            self.next_utt += 1;
            self.speaking.insert(room.clone(), sp);
        }
        if !self.ending.contains_key(&room) {
            self.release_held(&room, at, out);
        }
    }

    fn end_utterance(&mut self, room: &str, at: u64, out: &mut Vec<Output>) {
        let Some(e) = self.ending.remove(room) else { return };
        let slots: Vec<String> = self.open.iter().filter(|(_, s)| s.room == room && s.owner.is_none()).map(|(k, _)| k.clone()).collect();
        for k in slots {
            self.close(&k, e.reason, out);
        }
        self.release_held(room, at, out);
    }

    fn release_held(&mut self, room: &str, at: u64, out: &mut Vec<Output>) {
        let held = self.held.remove(room).unwrap_or_default();
        let sp = self.speaking.get(room).cloned();
        for mut f in held {
            if f.user_id.is_none() {
                f.user_id = f.source.and_then(|c| self.sources.get(&c).cloned());
            }
            let fresh = at.saturating_sub(f.log_time) <= HOLD_BEFORE_TAKEN_NS;
            match &sp {
                Some(sp) if fresh && sp.owns(f.source) => self.split(f, out),
                Some(_) if fresh => {
                    self.counts.other_speaker += 1;
                    out.push(Output::Orphan(f));
                }
                None if fresh => self.held.entry(room.to_string()).or_default().push(f),
                _ => {
                    self.counts.unheld += 1;
                    out.push(Output::Orphan(f));
                }
            }
        }
    }

    fn rtp(&mut self, ssrc: u32, r: &Record, out: &mut Vec<Output>) {
        self.counts.packets += 1;
        let Some(mut row) = self.rows.get(&ssrc).cloned() else {
            self.counts.unrouted += 1;
            return;
        };
        let Some(h) = rtp_header(&r.data) else { return };
        if !row.codecs.is_empty() {
            let Some(name) = row.codecs.iter().find(|(pt, _)| *pt == h.pt).map(|(_, c)| c.clone()) else {
                self.counts.unrouted += 1;
                return;
            };
            row.codec = name;
        }
        let codec = Codec::of(&row.codec);
        let video = row.kind == "video";
        let line = self.lines.entry(ssrc).or_insert_with(|| Line { asm: None, need_key: video, codec: row.codec.clone() });
        if line.codec != row.codec {
            line.asm = None;
            line.need_key = video;
            line.codec.clone_from(&row.codec);
        }
        let mut done = Vec::new();
        if line.asm.as_ref().is_some_and(|a| a.ts != h.ts)
            && let Some(a) = line.asm.take()
        {
            done.push(a);
        }
        let payload = &r.data[h.start..h.end];
        if !payload.is_empty() {
            let piece = depack::unpack(codec, payload);
            let a = line.asm.get_or_insert_with(|| Asm {
                ts: h.ts,
                data: Vec::new(),
                key: false,
                broken: piece.as_ref().is_some_and(|x| !x.start),
                source: h.csrc,
                log_time: r.log_time,
                seq_first: h.seq,
                seq_last: h.seq,
                rec_first: r.sequence,
                rec_last: r.sequence,
            });
            a.seq_last = h.seq;
            a.rec_last = r.sequence;
            match piece {
                Some(x) => {
                    a.data.extend_from_slice(&x.data);
                    a.key |= x.key;
                }
                None => a.broken = true,
            }
            if (h.marker || !video)
                && let Some(a) = line.asm.take()
            {
                done.push(a);
            }
        }
        for a in done {
            self.finish_frame(ssrc, &row, a, out);
        }
    }

    fn finish_frame(&mut self, ssrc: u32, row: &Row, a: Asm, out: &mut Vec<Output>) {
        let video = row.kind == "video";
        let track_id = a.source.and_then(|c| self.src_tracks.get(&c).cloned()).unwrap_or_else(|| row.track_id.clone());
        if !listed_now(&self.present, &track_id) {
            self.counts.late += 1;
            return;
        }
        let Some(line) = self.lines.get_mut(&ssrc) else { return };
        if a.broken {
            self.counts.broken += 1;
            if video {
                line.need_key = true;
            }
            return;
        }
        if video {
            if a.key {
                line.need_key = false;
            } else if line.need_key {
                self.counts.before_key += 1;
                return;
            }
        }
        self.counts.frames += 1;
        let clock = u64::from(Codec::of(&row.codec).clock(video));
        let utc_ns = self.sr.get(&ssrc).map(|(ntp, rtp)| {
            let base = ((ntp >> 32).saturating_sub(NTP_UNIX)) * 1_000_000_000 + (((ntp & 0xffff_ffff) * 1_000_000_000) >> 32);
            let d = i64::from(a.ts.wrapping_sub(*rtp) as i32) * 1_000_000_000 / clock as i64;
            (base as i64 + d).max(0) as u64
        });
        let frame = Frame {
            segment: None,
            room: row.room.clone(),
            owner: self.owners.get(&track_id).cloned().flatten(),
            track_id,
            kind: row.kind.clone(),
            codec: row.codec.clone(),
            ssrc,
            source: a.source,
            user_id: a.source.and_then(|c| self.sources.get(&c).cloned()),
            keyframe: a.key,
            rtp_ts: a.ts,
            utc_ns,
            log_time: a.log_time,
            seq_first: a.seq_first,
            seq_last: a.seq_last,
            rec_first: a.rec_first,
            rec_last: a.rec_last,
            data: a.data,
            filled: false,
        };
        self.split(frame, out);
    }

    fn split(&mut self, mut f: Frame, out: &mut Vec<Output>) {
        let key = format!("track/{}", f.track_id);
        match self.policy {
            Policy::Utterance => {
                if f.source.is_none() {
                    out.push(Output::Orphan(f));
                    return;
                }
                if f.owner.is_none() && let Some(e) = self.ending.get(&f.room) {
                    if !(e.old.owns(f.source) && f.log_time <= e.deadline) {
                        self.held.entry(f.room.clone()).or_default().push(f);
                        return;
                    }
                } else if f.owner.is_none() {
                    match self.speaking.get(&f.room) {
                        Some(sp) if !sp.owns(f.source) => {
                            self.counts.other_speaker += 1;
                            out.push(Output::Orphan(f));
                            return;
                        }
                        Some(_) => {}
                        None => {
                            let room = f.room.clone();
                            let now = f.log_time;
                            let held = self.held.entry(room).or_default();
                            let keep: Vec<Frame> = std::mem::take(held);
                            for h in keep {
                                if now.saturating_sub(h.log_time) > HOLD_BEFORE_TAKEN_NS {
                                    self.counts.unheld += 1;
                                    out.push(Output::Orphan(h));
                                } else {
                                    held.push(h);
                                }
                            }
                            held.push(f);
                            return;
                        }
                    }
                }
            }
            Policy::Span { time_ns, bytes } => {
                let cut = self.open.get(&key).is_some_and(|s| f.log_time.saturating_sub(s.first_log_time) >= time_ns || s.bytes >= bytes);
                if cut && (f.kind != "video" || f.keyframe) {
                    self.close(&key, "span", out);
                }
            }
        }
        if !self.open.contains_key(&key) {
            if f.kind == "video" && !f.keyframe {
                self.counts.before_key += 1;
                return;
            }
            let s = Segment {
                event: SegmentKind::Opened,
                id: self.next_id,
                room: f.room.clone(),
                track_id: f.track_id.clone(),
                owner: f.owner.clone(),
                kind: f.kind.clone(),
                codec: f.codec.clone(),
                source: f.source,
                user_id: f.user_id.clone().or_else(|| f.owner.clone()),
                first_utc_ns: f.utc_ns,
                last_utc_ns: f.utc_ns,
                first_log_time: f.log_time,
                last_log_time: f.log_time,
                frames: 0,
                bytes: 0,
                filled: 0,
                reason: None,
                utterance: if self.policy == Policy::Utterance && f.owner.is_none() { self.speaking.get(&f.room).map(|sp| sp.utt) } else { None },
                talk: if self.policy == Policy::Utterance && f.owner.is_none() { self.speaking.get(&f.room).and_then(|sp| sp.talk.clone()) } else { None },
            };
            self.tails.remove(&key);
            self.next_id += 1;
            out.push(Output::Segment(s.clone()));
            self.open.insert(key.clone(), s);
        }
        if f.kind == "audio" && f.codec.eq_ignore_ascii_case("opus") && !f.data.is_empty() {
            if let Some(t) = self.tails.get(&key).copied() {
                let hole = if t.ssrc == f.ssrc { i64::from(f.rtp_ts.wrapping_sub(t.end_ts) as i32) } else { moved_hole(t.end_log, f.log_time) as i64 };
                if hole > 0 && hole as u64 > self.gap_max {
                    self.close(&key, "gap", out);
                    return self.split(f, out);
                }
                if hole > 0 {
                    self.fill(&key, &f, t, hole as u64, out);
                }
            }
            let len = opus_samples(&f.data);
            let carry = self.tails.get(&key).map(|t| t.carry).unwrap_or(0);
            self.tails.insert(key.clone(), Tail { end_ts: f.rtp_ts.wrapping_add(len as u32), toc: f.data[0], carry, utc_end: f.utc_ns.map(|u| u + len * 1_000_000_000 / 48_000), ssrc: f.ssrc, end_log: f.log_time + len * 1_000_000_000 / 48_000 });
        }
        if let Some(s) = self.open.get_mut(&key) {
            s.frames += 1;
            s.bytes += f.data.len() as u64;
            s.last_log_time = f.log_time;
            if f.utc_ns.is_some() {
                s.last_utc_ns = f.utc_ns;
                s.first_utc_ns = s.first_utc_ns.or(f.utc_ns);
            }
            if s.user_id.is_none() {
                s.user_id = f.user_id.clone();
            }
            f.segment = Some(s.id);
        }
        out.push(Output::Frame(f));
    }

    fn fill(&mut self, key: &str, f: &Frame, t: Tail, hole: u64, out: &mut Vec<Output>) {
        let toc = t.toc & 0xFC;
        let per = opus_samples(&[toc]).max(1);
        let total = hole + t.carry;
        let n = total / per;
        if let Some(x) = self.tails.get_mut(key) {
            x.carry = total % per;
        }
        let Some(seg) = self.open.get_mut(key) else { return };
        let moved = t.ssrc != f.ssrc;
        for i in 0..n {
            let ts = t.end_ts.wrapping_add((i * per) as u32);
            seg.frames += 1;
            seg.filled += 1;
            seg.bytes += 1;
            out.push(Output::Frame(Frame {
                segment: Some(seg.id),
                keyframe: true,
                rtp_ts: ts,
                utc_ns: t.utc_end.map(|u| u + i * per * 1_000_000_000 / 48_000),
                seq_first: f.seq_first,
                seq_last: f.seq_first,
                rec_first: f.rec_first,
                rec_last: f.rec_first,
                data: vec![toc],
                filled: true,
                ssrc: if moved { t.ssrc } else { f.ssrc },
                log_time: if moved { t.end_log + i * per * 1_000_000_000 / 48_000 } else { f.log_time },
                ..f.clone()
            }));
        }
        self.counts.filled += n;
    }

    fn close(&mut self, key: &str, why: &'static str, out: &mut Vec<Output>) {
        if let Some(mut s) = self.open.remove(key) {
            s.event = SegmentKind::Closed;
            s.reason = Some(why);
            out.push(Output::Segment(s));
        }
    }
}

pub(crate) fn listed_now(present: &HashMap<String, BTreeSet<String>>, track_id: &str) -> bool {
    present.values().any(|s| s.contains(track_id))
}

fn moved_hole(end_log: u64, at: u64) -> u64 {
    (u128::from(at.saturating_sub(end_log)) * 48_000 / 1_000_000_000) as u64
}

fn same_talk(sp: &Speaker, seq: Option<u64>, talk: Option<&str>) -> bool {
    match (talk, sp.talk.as_deref()) {
        (Some(a), Some(b)) => a == b,
        _ => seq.is_some() && sp.seq == seq,
    }
}

pub fn opus_samples(p: &[u8]) -> u64 {
    let Some(&toc) = p.first() else { return 0 };
    let config = toc >> 3;
    let per = match config {
        0..=11 => [480, 960, 1920, 2880][usize::from(config % 4)],
        12..=15 => [480, 960][usize::from(config % 2)],
        _ => [120, 240, 480, 960][usize::from(config % 4)],
    };
    let frames = match toc & 0x03 {
        0 => 1,
        1 | 2 => 2,
        _ => p.get(1).map(|b| u64::from(b & 0x3f)).unwrap_or(0),
    };
    per * frames
}
