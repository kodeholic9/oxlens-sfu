// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-BOT-UNIT · 정:RULE-OPS-OBSERVE · 연:ROOM.http.BOT_PROBE · 연:AUX.type.ProbeResult · 정:IMPL-CFG-SYSTEM-FILE · model: claude-opus-5-5
//! 봇 방 진단 — 방 하나 = 파일 하나(`<root>/bot/{room}/{node}.jsonl` · 덧붙여 씀) · 줄 `open` · `probe` · `close` · 주기는 순수 함수 `next`(사건마다 한 장 · 끝난 뒤 1초 · 활동 1초 · 유휴 5초 · 무거운 칸은 사건 · 5초 장만) · 한 번에 하나만 묻는다(묻는 동안 든 사건은 다음 장) · 묻기는 그 방 세션 신원의 토큰으로 로컬 게이트웨이 봇 방 진단 · 결과로 동작을 바꾸지 않는다 · 사람 세션마다 동작 이력(`actions[]` — 클라가 probe 마다 최근 15건 통째로)은 이미 적은 `seq` 를 거르고 하드웨어(`hardware`)는 처음 · 바뀐 때만 적는다(`thin`) · 쓰기 실패는 경고 줄 하나(방 일은 그대로) · 보관 지우기(`bot_keep_days` · 마지막 쓴 때).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, watch};

use crate::SPEC;

pub const ACTIVE_EVERY_MS: u64 = 1_000;
pub const IDLE_EVERY_MS: u64 = 5_000;
pub const HEAVY_EVERY_MS: u64 = 5_000;
pub const AFTER_END_MS: u64 = 1_000;
pub const TICK: Duration = Duration::from_millis(100);
pub const HEAVY: [&str; 3] = ["devices", "permissions", "env"];
pub const DAY: Duration = Duration::from_secs(86_400);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Event,
    After,
    Active,
    Idle,
}

impl Why {
    pub fn as_str(self) -> &'static str {
        match self {
            Why::Event => "event",
            Why::After => "after_end",
            Why::Active => "active",
            Why::Idle => "idle",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Clock {
    pub last: Option<u64>,
    pub last_heavy: Option<u64>,
    pub follow_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shot {
    pub why: Why,
    pub heavy: bool,
}

pub fn next(c: &Clock, now: u64, active: bool, pending: bool, anyone: bool) -> Option<Shot> {
    if pending {
        return Some(Shot { why: Why::Event, heavy: true });
    }
    if c.follow_at.is_some_and(|f| now >= f) {
        return Some(Shot { why: Why::After, heavy: true });
    }
    if !anyone {
        return None;
    }
    let every = if active { ACTIVE_EVERY_MS } else { IDLE_EVERY_MS };
    if c.last.is_some_and(|l| now.saturating_sub(l) < every) {
        return None;
    }
    let heavy = c.last_heavy.is_none_or(|h| now.saturating_sub(h) >= HEAVY_EVERY_MS);
    Some(Shot { why: if active { Why::Active } else { Why::Idle }, heavy })
}

pub fn fired(c: &mut Clock, s: Shot, now: u64, follow: Option<u64>) {
    c.last = Some(now);
    if s.heavy {
        c.last_heavy = Some(now);
    }
    if s.why == Why::After {
        c.follow_at = None;
    }
    if let Some(ms) = follow {
        c.follow_at = Some(now + ms);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub at: u64,
    pub what: String,
    pub detail: Map<String, Value>,
    pub then_ms: Option<u64>,
}

impl Note {
    pub fn to_json(&self) -> Value {
        let mut o = Map::new();
        o.insert("at".into(), json!(self.at));
        o.insert("what".into(), json!(self.what));
        for (k, v) in &self.detail {
            o.insert(k.clone(), v.clone());
        }
        Value::Object(o)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    pub active: bool,
    pub bot: Value,
}

#[derive(Clone)]
pub struct Diag {
    notes: mpsc::UnboundedSender<Note>,
    view: std::sync::Arc<watch::Sender<View>>,
}

impl Diag {
    pub fn note(&self, what: &str, detail: Map<String, Value>) {
        let _ = self.notes.send(Note { at: common::now_ms(), what: what.to_string(), detail, then_ms: None });
    }

    pub fn note_then(&self, what: &str, detail: Map<String, Value>, then_ms: u64) {
        let _ = self.notes.send(Note { at: common::now_ms(), what: what.to_string(), detail, then_ms: Some(then_ms) });
    }

    pub fn view(&self, v: View) {
        self.view.send_if_modified(|cur| replace_changed(cur, v));
    }

    pub fn detached() -> (Diag, mpsc::UnboundedReceiver<Note>, watch::Receiver<View>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let (vtx, vrx) = watch::channel(View::default());
        (Diag { notes: tx, view: std::sync::Arc::new(vtx) }, rx, vrx)
    }
}

fn replace_changed(cur: &mut View, v: View) -> bool {
    let changed = cur != &v;
    let _ = std::mem::replace(cur, v);
    changed
}

pub fn strip_heavy(answer: &mut Value) {
    if let Some(ss) = answer.get_mut("sessions").and_then(Value::as_array_mut) {
        for s in ss {
            if let Some(r) = s.get_mut("result").and_then(Value::as_object_mut) {
                for k in HEAVY {
                    r.remove(k);
                }
            }
        }
    }
}

pub struct Asked {
    pub user: String,
    pub status: Option<u16>,
    pub body: Option<Value>,
    pub t0: u64,
    pub t1: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub session: String,
    pub seq: u32,
    pub at: u64,
}

pub fn probe_path(room: &str, user: &str, c: Option<&Cursor>) -> String {
    match c {
        Some(c) => format!("/rooms/{room}/probe/{user}?since_seq={}&since_at={}", c.seq, c.at),
        None => format!("/rooms/{room}/probe/{user}"),
    }
}

pub fn cursor_of(answer: &Value) -> Option<Cursor> {
    let ss = answer.get("sessions").and_then(Value::as_array)?;
    let [s] = ss.as_slice() else { return None };
    let r = s.get("result")?;
    Some(Cursor {
        session: s.get("session").and_then(Value::as_str)?.to_string(),
        seq: u32::try_from(r.get("last_seq").and_then(Value::as_u64)?).ok()?,
        at: r.get("clock").and_then(|c| c.get("start")).and_then(Value::as_u64)?,
    })
}

pub fn next_cursor(prev: Option<Cursor>, status: Option<u16>, body: Option<&Value>) -> Option<Cursor> {
    let Some(b) = body.filter(|_| status == Some(200)) else { return prev };
    let ss = b.get("sessions").and_then(Value::as_array)?;
    let [s] = ss.as_slice() else { return None };
    if s.get("timeout").and_then(Value::as_bool) == Some(true) {
        return prev.filter(|c| s.get("session").and_then(Value::as_str) == Some(c.session.as_str()));
    }
    cursor_of(b)
}

pub fn clock_sync(t0: u64, t1: u64, start: u64, end: u64) -> (i64, i64) {
    let (t0, t1, start, end) = (t0 as i64, t1 as i64, start as i64, end as i64);
    ((t1 - t0) - (end - start), ((start - t0) + (end - t1)) / 2)
}

pub fn stamp_clock(answer: &mut Value, t0: u64, t1: u64) {
    let Some(ss) = answer.get_mut("sessions").and_then(Value::as_array_mut) else { return };
    for s in ss {
        let c = s.get("result").and_then(|r| r.get("clock"));
        let (Some(start), Some(end)) = (c.and_then(|c| c.get("start")).and_then(Value::as_u64), c.and_then(|c| c.get("end")).and_then(Value::as_u64)) else { continue };
        let (rtt, offset) = clock_sync(t0, t1, start, end);
        if let Some(o) = s.as_object_mut() {
            o.insert("clock_sync".into(), json!({ "rtt_ms": rtt, "offset_ms": offset }));
        }
    }
}

pub fn probe_entry(a: Asked, heavy: bool) -> Value {
    match (a.status, a.body) {
        (Some(200), Some(mut b)) => {
            if !heavy {
                strip_heavy(&mut b);
            }
            stamp_clock(&mut b, a.t0, a.t1);
            b
        }
        (Some(st), Some(b)) => json!({ "user_id": a.user, "error": { "status": st, "code": b.get("code").cloned().unwrap_or(Value::Null) } }),
        (Some(st), None) => json!({ "user_id": a.user, "error": { "status": st } }),
        (None, _) => json!({ "user_id": a.user, "error": { "status": 0 } }),
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Seen {
    pub action_seq: u64,
    pub hardware: Option<Value>,
}

pub fn thin(answer: &mut Value, seen: &mut BTreeMap<String, Seen>) {
    let user = answer.get("user_id").and_then(Value::as_str).unwrap_or("").to_string();
    let Some(ss) = answer.get_mut("sessions").and_then(Value::as_array_mut) else { return };
    for s in ss {
        let key = format!("{}/{}", user, s.get("session").and_then(Value::as_str).unwrap_or(""));
        let Some(r) = s.get_mut("result").and_then(Value::as_object_mut) else { continue };
        let k = seen.entry(key).or_default();
        if let Some(list) = r.get_mut("actions").and_then(Value::as_array_mut) {
            let floor = k.action_seq;
            list.retain(|a| a.get("seq").and_then(Value::as_u64).is_none_or(|q| q > floor));
            k.action_seq = list.iter().filter_map(|a| a.get("seq").and_then(Value::as_u64)).fold(floor, u64::max);
            if list.is_empty() {
                r.remove("actions");
            }
        }
        if let Some(h) = r.get("hardware") {
            if k.hardware.as_ref() == Some(h) {
                r.remove("hardware");
            } else {
                k.hardware = Some(h.clone());
            }
        }
    }
}

pub struct Head<'a> {
    pub room: &'a str,
    pub node: &'a str,
    pub seq: u64,
    pub ts: u64,
}

pub fn open_line(h: &Head, kind: &str, me: &str, build: &str) -> Value {
    json!({ "line": "open", "ts": h.ts, "n": h.seq, "room_id": h.room, "node": h.node, "kind": kind, "bot_user": me, "build": build })
}

pub fn close_line(h: &Head, why: &str, bot: &Value, events: &[Note]) -> Value {
    json!({ "line": "close", "ts": h.ts, "n": h.seq, "room_id": h.room, "node": h.node, "why": why, "events": events.iter().map(Note::to_json).collect::<Vec<_>>(), "bot": bot })
}

pub struct Sheet<'a> {
    pub shot: Shot,
    pub events: &'a [Note],
    pub bot: &'a Value,
    pub probes: Vec<Value>,
    pub asked_at: u64,
    pub answered_at: u64,
}

pub fn probe_line(h: &Head, s: Sheet) -> Value {
    json!({
        "line": "probe", "ts": h.ts, "n": h.seq, "room_id": h.room, "node": h.node,
        "why": s.shot.why.as_str(), "heavy": s.shot.heavy,
        "events": s.events.iter().map(Note::to_json).collect::<Vec<_>>(),
        "bot": s.bot, "probes": s.probes, "asked_at": s.asked_at, "answered_at": s.answered_at,
    })
}

pub fn persons_of(ps: &[oxpeer::MemberInfo]) -> Vec<String> {
    let mut v: Vec<String> = ps.iter().filter(|p| p.participant_type == 0).map(|p| p.user_id.clone()).collect();
    v.sort();
    v.dedup();
    v
}

pub fn roster_notes(before: &[String], after: &[String], at: u64) -> Vec<Note> {
    let mut out = Vec::new();
    for u in after.iter().filter(|u| !before.contains(u)) {
        out.push(Note { at, what: "person_joined".into(), detail: one("user_id", json!(u)), then_ms: None });
    }
    for u in before.iter().filter(|u| !after.contains(u)) {
        out.push(Note { at, what: "person_left".into(), detail: one("user_id", json!(u)), then_ms: None });
    }
    out
}

pub fn speaker_note(was: Option<&str>, now: Option<&str>, me: &str, at: u64) -> Option<Note> {
    let person = |u: Option<&str>| u.filter(|u| *u != me).map(str::to_string);
    match (person(was), person(now)) {
        (None, Some(u)) => Some(Note { at, what: "floor_taken".into(), detail: one("user_id", json!(u)), then_ms: None }),
        (Some(u), None) => Some(Note { at, what: "floor_released".into(), detail: one("user_id", json!(u)), then_ms: None }),
        (Some(a), Some(b)) if a != b => Some(Note { at, what: "floor_taken".into(), detail: one("user_id", json!(b)), then_ms: None }),
        _ => None,
    }
}

pub fn one(k: &str, v: Value) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert(k.to_string(), v);
    m
}

pub struct Writer {
    path: Option<PathBuf>,
    file: Option<std::fs::File>,
    warned: bool,
}

impl Writer {
    pub fn open(root: Option<&Path>, room: &str, node: &str) -> Writer {
        let path = root.and_then(|r| common::botdiag::file_of(r, room, node));
        if path.is_none() {
            tracing::warn!(kind = "diag", spec = SPEC, room = %room, "bot room diagnostics file has no place — not written");
        }
        let file = path.as_ref().and_then(|p| {
            let made = p.parent().map(std::fs::create_dir_all).transpose();
            match made.and_then(|_| std::fs::OpenOptions::new().create(true).append(true).open(p)) {
                Ok(f) => Some(f),
                Err(e) => {
                    tracing::warn!(kind = "diag", spec = SPEC, room = %room, path = %p.display(), "bot room diagnostics file not opened: {e}");
                    None
                }
            }
        });
        let warned = file.is_none();
        Writer { path, file, warned }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn write(&mut self, v: &Value) {
        let Some(f) = self.file.as_mut() else { return };
        let mut line = v.to_string();
        line.push('\n');
        if let Err(e) = f.write_all(line.as_bytes()).and_then(|_| f.flush())
            && !self.warned
        {
            tracing::warn!(kind = "diag", spec = SPEC, path = %self.path.as_deref().map(|p| p.display().to_string()).unwrap_or_default(), "bot room diagnostics line not written: {e}");
            self.warned = true;
        }
    }
}

pub fn stale(modified: SystemTime, now: SystemTime, keep_days: u32) -> bool {
    now.checked_sub(DAY * keep_days).is_some_and(|cut| modified < cut)
}

pub fn sweep(root: &Path, keep_days: u32, now: SystemTime) -> usize {
    let base = root.join(common::botdiag::DIR);
    let Ok(rooms) = std::fs::read_dir(&base) else { return 0 };
    let mut n = 0;
    for r in rooms.filter_map(Result::ok) {
        let dir = r.path();
        let Ok(files) = std::fs::read_dir(&dir) else { continue };
        for f in files.filter_map(Result::ok) {
            let p = f.path();
            let old = std::fs::metadata(&p).and_then(|m| m.modified()).map(|t| stale(t, now, keep_days)).unwrap_or(false);
            if old && std::fs::remove_file(&p).is_ok() {
                n += 1;
            }
        }
        let _ = std::fs::remove_dir(&dir);
    }
    n
}

pub struct Runner {
    pub hub: oxtapd::Hub,
    pub account: oxtapd::Account,
    pub root: Option<PathBuf>,
    pub node: String,
    pub room: String,
    pub kind: String,
    pub me: String,
    pub build: String,
}

pub enum Ctl {
    Persons(Vec<String>),
    Speaker(Option<String>),
    Stop(String),
}

impl Runner {
    async fn token(&self, cached: &mut Option<String>) -> Option<String> {
        if cached.is_none() {
            match crate::room_token(&self.hub, &self.account, &self.me).await {
                Ok(t) => *cached = Some(t),
                Err(e) => tracing::warn!(kind = "diag", spec = SPEC, room = %self.room, "bot room diagnostics token not issued — {e}"),
            }
        }
        cached.clone()
    }

    async fn ask(&self, user: &str, cursor: Option<&Cursor>, cached: &mut Option<String>) -> Asked {
        let path = probe_path(&self.room, user, cursor);
        let t0 = common::now_ms();
        let done = |status: Option<u16>, body: Option<Value>| Asked { user: user.to_string(), status, body, t0, t1: common::now_ms() };
        for _ in 0..2 {
            let Some(t) = self.token(cached).await else { break };
            match oxtapd::get_json(&self.hub, &path, &t).await {
                Some((401, _)) => *cached = None,
                Some((st, b)) => return done(Some(st), Some(b)),
                None => return done(None, None),
            }
        }
        done(Some(401), None)
    }

    pub async fn run(self, mut notes: mpsc::UnboundedReceiver<Note>, view: watch::Receiver<View>, mut ctl: mpsc::UnboundedReceiver<Ctl>) {
        let mut w = Writer::open(self.root.as_deref(), &self.room, &self.node);
        let mut seq = 0u64;
        let head = |seq: u64| Head { room: &self.room, node: &self.node, seq, ts: common::now_ms() };
        w.write(&open_line(&head(seq), &self.kind, &self.me, &self.build));
        let mut clock = Clock::default();
        let mut pending: Vec<Note> = Vec::new();
        let mut persons: Vec<String> = Vec::new();
        let mut speaker: Option<String> = None;
        let mut token: Option<String> = None;
        let mut seen: BTreeMap<String, Seen> = BTreeMap::new();
        let mut cursors: BTreeMap<String, Cursor> = BTreeMap::new();
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut open = true;
        let stop_why = loop {
            tokio::select! {
                biased;
                c = ctl.recv() => match c {
                    Some(Ctl::Persons(p)) => {
                        cursors.retain(|u, _| p.contains(u));
                        pending.extend(roster_notes(&persons, &p, common::now_ms()));
                        persons = p;
                    }
                    Some(Ctl::Speaker(s)) => {
                        if let Some(n) = speaker_note(speaker.as_deref(), s.as_deref(), &self.me, common::now_ms()) {
                            pending.push(n);
                        }
                        speaker = s;
                    }
                    Some(Ctl::Stop(why)) => break why,
                    None => break "gone".to_string(),
                },
                n = notes.recv(), if open => match n {
                    Some(n) => pending.push(n),
                    None => open = false,
                },
                _ = tick.tick() => {}
            }
            while let Ok(n) = notes.try_recv() {
                pending.push(n);
            }
            let now = common::now_ms();
            let active = view.borrow().active;
            let Some(shot) = next(&clock, now, active, !pending.is_empty(), !persons.is_empty()) else { continue };
            let events = std::mem::take(&mut pending);
            let follow = events.iter().filter_map(|n| n.then_ms).max();
            fired(&mut clock, shot, now, follow);
            let mut probes = Vec::new();
            for u in &persons {
                let a = self.ask(u, cursors.get(u), &mut token).await;
                if let Some(c) = next_cursor(cursors.remove(u), a.status, a.body.as_ref()) {
                    cursors.insert(u.clone(), c);
                }
                let mut e = probe_entry(a, shot.heavy);
                thin(&mut e, &mut seen);
                probes.push(e);
            }
            let answered_at = common::now_ms();
            seq += 1;
            let bot = view.borrow().bot.clone();
            w.write(&probe_line(&head(seq), Sheet { shot, events: &events, bot: &bot, probes, asked_at: now, answered_at }));
        };
        while let Ok(n) = notes.try_recv() {
            pending.push(n);
        }
        seq += 1;
        let bot = view.borrow().bot.clone();
        w.write(&close_line(&head(seq), &stop_why, &bot, &pending));
    }
}

pub fn start(r: Runner) -> (Diag, mpsc::UnboundedSender<Ctl>, tokio::task::JoinHandle<()>) {
    let (d, notes, view) = Diag::detached();
    let (ctx, crx) = mpsc::unbounded_channel();
    let h = tokio::spawn(r.run(notes, view, crx));
    (d, ctx, h)
}
