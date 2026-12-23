// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:RULE-FWD-STEPS · 정:RULE-FWD-BRANCH-AUTHORITY · 정:IMPL-FWD-ROOM · 정:RULE-FWD-MEDIA-WORKERS · 정:IMPL-FWD-SOURCE-SWITCH · 정:RULE-CONC-HOT-PATH · 정:RULE-OPS-TRANSIT · 정:RULE-OPS-MATRIX · 정:RULE-FWD-SCOPE · 정:CAND-FWD-REWRITER-LOCK · 정:IMPL-SUB-TABLE · model: claude-opus-5-5
//! 전달 — `on_rtp`(복호한 평문 RTP 하나: 발언권 관문 · 줄 고르기 · 목적지 워커 묶음) · 다운링크 몫(재기록 · PT · 확장 · TWCC · SRTP · 송신 · 체류).

pub mod core;
pub mod red;
pub mod rt;

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use arc_swap::{ArcSwap, ArcSwapOption};
use bytes::Bytes;
use oxsig::msg::Kind;

use crate::link::Transport;
use crate::sub::ext::{ExtInput, ExtTable};
use core::Rewriter;
use common::clock::mono_us;
use rt::{Item, Worker, media};

type Targets = Vec<(Arc<DownRow>, u64)>;

thread_local! {
    static EGRESS: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    static TARGETS: std::cell::Cell<Targets> = const { std::cell::Cell::new(Vec::new()) };
    static BUCKETS: std::cell::Cell<Vec<Targets>> = const { std::cell::Cell::new(Vec::new()) };
}

pub const LAYER_PAUSE: u8 = 255;
pub const LAYER_TOP: u8 = 2;
pub const BLOCKED_NOTIFY_US: u64 = 500_000;

pub struct DownRow {
    pub conn: Arc<Transport>,
    pub user: String,
    pub mid: String,
    pub kind: Kind,
    pub slot: bool,
    pub ssrc: u32,
    pub rtx_ssrc: Option<u32>,
    pub pts: [AtomicU8; crate::trk::CODEC_IDS],
    pub rtx_pts: [AtomicU8; crate::trk::CODEC_IDS],
    pub red_pt: AtomicU8,
    pub red_floor: AtomicU64,
    pub clock: u32,
    pub opus: bool,
    pub since: AtomicU64,
    pub acked: Arc<AtomicU64>,
    pub ext: ArcSwap<ExtTable>,
    pub rw: Mutex<Rewriter>,
    pub rtx_seq: AtomicU16,
    pub src: ArcSwapOption<(String, String)>,
    pub room: ArcSwapOption<String>,
    pub gate: ArcSwapOption<AtomicBool>,
    pub sent: AtomicU64,
    pub bytes: AtomicU64,
    pub last_at: AtomicU64,
    pub loaded_at: AtomicU64,
    pub lstate: AtomicU64,
    pub cap: AtomicU8,
    pub auto_cap: AtomicU8,
    pub pending_pli_at: AtomicU64,
    pub paused: AtomicBool,
    pub priority: AtomicU8,
    pub last_ep: AtomicU64,
    pub applied: AtomicU64,
    pub src_track: ArcSwapOption<crate::r#pub::PubTrack>,
    pub rr_loss: AtomicU8,
    pub rr_at: AtomicU64,
    pub sr_mid: AtomicU32,
    pub sr_at_us: AtomicU64,
    pub nacks: AtomicU64,
    pub nack: Mutex<crate::rtcp::nack::Ledger>,
    pub drops: AtomicU64,
    pub tsel: AtomicU64,
    pub t_cap: AtomicU8,
    pub t_auto: AtomicU8,
    pub tskip: AtomicU64,
    pub key: KeyWait,
}

pub const KEY_RENEW_MS: u64 = 1_500;

#[derive(Default)]
pub struct KeyWait {
    since: AtomicU64,
    seen: AtomicU64,
    pub asks: AtomicU64,
    pub keys: AtomicU64,
    pub again: AtomicU64,
    ts: AtomicU64,
}

impl KeyWait {
    fn renew(&self, now: u64) -> bool {
        let seen = self.seen.swap(now, Ordering::Relaxed);
        let fresh = self.since.load(Ordering::Relaxed) == 0 || now.saturating_sub(seen) > KEY_RENEW_MS;
        if fresh {
            self.since.store(now, Ordering::Release);
        }
        fresh
    }

    pub fn on_drop(&self, now: u64) {
        self.renew(now);
    }

    pub fn on_ask(&self, now: u64) {
        self.asks.fetch_add(1, Ordering::Relaxed);
        if self.renew(now) && self.keys.load(Ordering::Relaxed) > 0 {
            self.again.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn on_key(&self, ts: u32) {
        self.since.store(0, Ordering::Release);
        let mark = (1u64 << 32) | u64::from(ts);
        if self.ts.swap(mark, Ordering::Relaxed) != mark {
            self.keys.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn clear(&self) {
        self.since.store(0, Ordering::Release);
    }

    pub fn waiting_since(&self, now: u64) -> Option<u64> {
        let since = self.since.load(Ordering::Acquire);
        (since != 0 && now.saturating_sub(self.seen.load(Ordering::Relaxed)) <= KEY_RENEW_MS).then_some(since)
    }
}

impl DownRow {
    pub fn create(conn: Arc<Transport>, mid: String, kind: Kind, slot: bool, ssrc: u32, rtx_ssrc: Option<u32>, acked: Arc<AtomicU64>) -> DownRow {
        let clock = if kind == Kind::Audio { 48_000 } else { 90_000 };
        DownRow {
            user: conn.user.clone(),
            conn,
            mid,
            kind,
            slot,
            ssrc,
            rtx_ssrc,
            pts: std::array::from_fn(|_| AtomicU8::new(0)),
            rtx_pts: std::array::from_fn(|_| AtomicU8::new(0)),
            red_pt: AtomicU8::new(0),
            red_floor: AtomicU64::new(0),
            clock,
            opus: kind == Kind::Audio,
            since: AtomicU64::new(0),
            acked,
            ext: ArcSwap::from_pointee(ExtTable::default()),
            rw: Mutex::new(Rewriter::new(clock)),
            rtx_seq: AtomicU16::new(common::random_bytes(2).iter().fold(0u16, |a, b| (a << 8) | *b as u16)),
            src: ArcSwapOption::empty(),
            room: ArcSwapOption::empty(),
            gate: ArcSwapOption::empty(),
            sent: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            last_at: AtomicU64::new(0),
            loaded_at: AtomicU64::new(0),
            lstate: AtomicU64::new(crate::sim::LayerState { layer: LAYER_PAUSE, target: LAYER_TOP, since: 0, start: crate::sim::Start::Aim }.pack()),
            cap: AtomicU8::new(LAYER_TOP),
            auto_cap: AtomicU8::new(LAYER_TOP),
            pending_pli_at: AtomicU64::new(0),
            paused: AtomicBool::new(false),
            priority: AtomicU8::new(crate::sub::PRIORITY_DEFAULT),
            last_ep: AtomicU64::new(0),
            applied: AtomicU64::new(0),
            src_track: ArcSwapOption::empty(),
            rr_loss: AtomicU8::new(0),
            rr_at: AtomicU64::new(0),
            sr_mid: AtomicU32::new(0),
            sr_at_us: AtomicU64::new(0),
            nacks: AtomicU64::new(0),
            nack: Mutex::new(crate::rtcp::nack::Ledger::default()),
            drops: AtomicU64::new(0),
            tsel: AtomicU64::new(crate::sim::temporal::TemporalSel::default().pack()),
            t_cap: AtomicU8::new(crate::sim::temporal::TL_NONE),
            t_auto: AtomicU8::new(crate::sim::temporal::TL_TOP),
            tskip: AtomicU64::new(0),
            key: KeyWait::default(),
        }
    }

    pub fn open(&self) -> bool {
        self.since.load(Ordering::Acquire) <= self.acked.load(Ordering::Acquire)
    }

    pub fn rev(&self) -> u64 {
        self.since.load(Ordering::Acquire)
    }

    pub fn set_codecs(&self, list: &[(crate::trk::CodecId, u8, Option<u8>)]) {
        for (c, pt, rtx) in list {
            self.pts[c.ix()].store(*pt, Ordering::Release);
            self.rtx_pts[c.ix()].store(rtx.unwrap_or(0), Ordering::Release);
        }
    }

    pub fn set_red_pt(&self, pt: Option<u8>) {
        self.red_pt.store(pt.unwrap_or(0), Ordering::Release);
    }

    pub fn takes_red(&self) -> bool {
        self.red_pt.load(Ordering::Relaxed) != 0
    }

    pub fn red_floor(&self) -> Option<u32> {
        let v = self.red_floor.load(Ordering::Relaxed);
        (v >> 32 != 0).then_some(v as u32)
    }

    fn keep_red_floor(&self, prev_last: Option<core::Last>, mapped: &core::Mapped) {
        if mapped.switched {
            self.red_floor.store(prev_last.map(|l| (1u64 << 32) | l.ts.wrapping_add(l.covers) as u64).unwrap_or(0), Ordering::Relaxed);
        } else if let Some(f) = self.red_floor()
            && mapped.ts.wrapping_sub(f) >= red::TS_WINDOW
            && (mapped.ts.wrapping_sub(f) as i32) > 0
        {
            self.red_floor.store(0, Ordering::Relaxed);
        }
    }

    pub fn pt_of(&self, codec: Option<crate::trk::CodecId>) -> u8 {
        codec.map(|c| self.pts[c.ix()].load(Ordering::Relaxed)).unwrap_or(0)
    }

    pub fn rtx_pt_of(&self, codec: Option<crate::trk::CodecId>) -> u8 {
        codec.map(|c| self.rtx_pts[c.ix()].load(Ordering::Relaxed)).unwrap_or(0)
    }

    pub fn pad_rtx_pt(&self) -> u8 {
        self.rtx_pts.iter().map(|p| p.load(Ordering::Relaxed)).find(|p| *p != 0).unwrap_or(0)
    }
}

pub fn row_same(r: &DownRow, rev: u64) -> bool {
    r.applied.load(Ordering::Acquire) == rev
}

pub struct RowCmd {
    pub row: Arc<DownRow>,
    pub rev: u64,
    pub reset: Option<crate::sim::Start>,
}

pub fn apply_row_cmd(row: &DownRow, rev: u64, reset: Option<crate::sim::Start>) -> bool {
    if rev <= row.applied.load(Ordering::Acquire) {
        return false;
    }
    if reset.is_some() && let Ok(mut rw) = row.rw.lock() {
        rw.src = None;
    }
    if let Some(start) = reset {
        crate::sim::reset(row, common::clock::steady_ms(), start);
        row.key.clear();
    }
    row.src_track.store(None);
    row.applied.store(rev, Ordering::Release);
    true
}

#[derive(Default)]
pub struct RowCmds {
    q: crossbeam_queue::SegQueue<RowCmd>,
    pending: AtomicUsize,
}

impl RowCmds {
    pub fn push(&self, c: RowCmd) {
        self.pending.fetch_add(1, Ordering::SeqCst);
        self.q.push(c);
    }

    pub fn drain(&self) -> usize {
        if self.pending.load(Ordering::Relaxed) == 0 {
            return 0;
        }
        let mut n = 0;
        while let Some(c) = self.q.pop() {
            apply_row_cmd(&c.row, c.rev, c.reset);
            n += 1;
        }
        if n > 0 {
            self.pending.fetch_sub(n, Ordering::AcqRel);
        }
        n
    }

    pub fn is_empty(&self) -> bool {
        self.pending.load(Ordering::SeqCst) == 0
    }
}

pub fn post_row(row: Arc<DownRow>, rev: u64, reset: Option<crate::sim::Start>) {
    let Some(w) = media().and_then(|m| m.workers.get(row.conn.worker)) else {
        apply_row_cmd(&row, rev, reset);
        return;
    };
    w.rows.push(RowCmd { row, rev, reset });
    std::sync::atomic::fence(Ordering::SeqCst);
    if w.sleeping.load(Ordering::SeqCst)
        && let Some(t) = w.thread.get()
    {
        t.unpark();
    }
}

pub struct Episode {
    pub id: u64,
    pub speaker: Option<Arc<String>>,
    pub grant: Option<u64>,
    pub first_rtp_us: AtomicU64,
    pub last_rtp_us: AtomicU64,
    pub last_notify_us: AtomicU64,
}

impl Episode {
    fn new(id: u64, speaker: Option<Arc<String>>, grant: Option<u64>) -> Episode {
        Episode { id, speaker, grant, first_rtp_us: AtomicU64::new(0), last_rtp_us: AtomicU64::new(0), last_notify_us: AtomicU64::new(0) }
    }

    pub fn speaker_is(&self, user: &str) -> bool {
        self.speaker.as_deref().is_some_and(|s| s.as_str() == user)
    }

    pub fn pass_gate(&self, at_us: u64) -> bool {
        self.first_rtp_us.compare_exchange(0, at_us, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }
}

static SLOT_IDS: AtomicU64 = AtomicU64::new(1);

pub struct SlotFan {
    pub id: u64,
    pub audio: bool,
    pub rows: ArcSwap<Vec<Arc<DownRow>>>,
    pub ep: ArcSwap<Episode>,
    pub bind: Mutex<crate::flr::bind::Slot>,
}

impl SlotFan {
    pub fn new(audio: bool) -> SlotFan {
        SlotFan {
            id: SLOT_IDS.fetch_add(1, Ordering::Relaxed),
            audio,
            rows: ArcSwap::from_pointee(Vec::new()),
            ep: ArcSwap::from_pointee(Episode::new(1 << 40, None, None)),
            bind: Mutex::new(crate::flr::bind::Slot::default()),
        }
    }

    pub fn speaker_is(&self, user: &str) -> bool {
        self.ep.load().speaker_is(user)
    }

    pub fn speaker(&self) -> Option<Arc<String>> {
        self.ep.load().speaker.clone()
    }

    pub fn episode(&self) -> u64 {
        self.ep.load().id
    }

    fn swap(&self, speaker: Option<Arc<String>>, grant: Option<u64>) -> u64 {
        let prev = self.ep.rcu(|cur| Episode::new(cur.id + 1, speaker.clone(), grant));
        prev.id + 1
    }

    pub fn bind(&self, speaker: Option<Arc<String>>, grant: u64) -> u64 {
        self.swap(speaker, Some(grant))
    }

    pub fn release(&self) -> u64 {
        self.swap(None, None)
    }

    pub fn admit(&self, user: &str) -> Option<Arc<Episode>> {
        let ep = self.ep.load_full();
        ep.speaker_is(user).then_some(ep)
    }

    pub fn live(&self, episode: u64) -> bool {
        let cur = self.ep.load();
        cur.id == episode || (cur.speaker.is_none() && cur.id == episode + 1)
    }
}

pub fn pre_release(rtp_at_us: u64, release_at_us: u64) -> bool {
    release_at_us != 0 && rtp_at_us < release_at_us
}

pub fn rtx_closed(last_ep: u64, cur_ep: u64) -> bool {
    last_ep != cur_ep
}

#[derive(Clone)]
pub struct Pkt {
    pub data: Bytes,
    pub hlen: usize,
    pub seq: u16,
    pub ts: u32,
    pub marker: bool,
    pub audio_level: Option<u8>,
    pub src_key: u64,
    pub covers: u32,
    pub at_us: u64,
    pub keyframe: bool,
    pub transit: bool,
    pub track: Option<Arc<crate::r#pub::PubTrack>>,
    pub ep: u64,
    pub pic: Option<core::Vp8Pic>,
    pub tl: Option<crate::sim::temporal::Tl>,
    pub body: red::Body,
    pub lane: red::Lane,
}

pub struct Egress {
    pub pkt: Pkt,
    pub targets: Vec<(Arc<DownRow>, u64)>,
    pub slot: Option<(Arc<SlotFan>, u64)>,
}

pub enum Ctl {
    Sr { row: Arc<DownRow>, src_key: u64, sr: crate::rtcp::Sr, rtp: u32 },
}

impl Ctl {
    pub fn packets(&self) -> usize {
        match self {
            Ctl::Sr { .. } => 1,
        }
    }
}

pub struct Rtp<'a> {
    pub raw: &'a [u8],
    pub pt: u8,
    pub marker: bool,
    pub seq: u16,
    pub ts: u32,
    pub ssrc: u32,
    pub hlen: usize,
    pub ext: Option<(u16, &'a [u8])>,
}

pub fn parse_rtp(b: &[u8]) -> Option<Rtp<'_>> {
    if b.len() < 12 || b[0] >> 6 != 2 {
        return None;
    }
    let cc = (b[0] & 0x0f) as usize;
    let x = b[0] & 0x10 != 0;
    let mut h = 12 + cc * 4;
    if b.len() < h {
        return None;
    }
    let mut ext = None;
    if x {
        if b.len() < h + 4 {
            return None;
        }
        let profile = u16::from_be_bytes([b[h], b[h + 1]]);
        let words = u16::from_be_bytes([b[h + 2], b[h + 3]]) as usize;
        let end = h + 4 + words * 4;
        if b.len() < end {
            return None;
        }
        ext = Some((profile, &b[h + 4..end]));
        h = end;
    }
    Some(Rtp {
        raw: b,
        pt: b[1] & 0x7f,
        marker: b[1] & 0x80 != 0,
        seq: u16::from_be_bytes([b[2], b[3]]),
        ts: u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
        ssrc: u32::from_be_bytes([b[8], b[9], b[10], b[11]]),
        hlen: h,
        ext,
    })
}

pub fn ext_get(ext: Option<(u16, &[u8])>, id: u8) -> Option<&[u8]> {
    let (profile, d) = ext?;
    if id == 0 {
        return None;
    }
    let mut i = 0;
    if profile == 0xbede {
        while i < d.len() {
            let b = d[i];
            if b == 0 {
                i += 1;
                continue;
            }
            let eid = b >> 4;
            let len = (b & 0x0f) as usize + 1;
            if eid == 15 {
                return None;
            }
            if i + 1 + len > d.len() {
                return None;
            }
            if eid == id {
                return Some(&d[i + 1..i + 1 + len]);
            }
            i += 1 + len;
        }
    } else if profile & 0xfff0 == 0x1000 {
        while i + 1 < d.len() {
            let eid = d[i];
            if eid == 0 {
                i += 1;
                continue;
            }
            let len = d[i + 1] as usize;
            if i + 2 + len > d.len() {
                return None;
            }
            if eid == id {
                return Some(&d[i + 2..i + 2 + len]);
            }
            i += 2 + len;
        }
    }
    None
}

pub fn worker_loop(w: &Arc<Worker>) {
    let _ = w.thread.set(std::thread::current());
    let mut next_tick = mono_us();
    let mut idle = 0u32;
    loop {
        let mut did = w.rows.drain();
        for ring in &w.inbox {
            let mut taken = 0;
            while taken < rt::RING_BURST
                && let Some(item) = ring.pop()
            {
                taken += 1;
                let n = match &item {
                    Item::In { .. } => 1,
                    Item::Out(e) => e.targets.len().max(1),
                    Item::Ctl(c) => c.packets(),
                };
                process(w, item);
                w.queued.fetch_sub(n, Ordering::AcqRel);
                did += 1;
            }
        }
        let now = mono_us();
        let probe_due = now >= w.probe_at.load(Ordering::Acquire);
        if now >= next_tick || probe_due {
            crate::rtcp::tick(w, now);
            if now >= next_tick {
                next_tick = now + 10_000;
            }
        }
        if did > 0 {
            idle = 0;
            continue;
        }
        idle += 1;
        if idle < 64 {
            std::hint::spin_loop();
            continue;
        }
        w.sleeping.store(true, Ordering::SeqCst);
        std::sync::atomic::fence(Ordering::SeqCst);
        let empty = w.rows.is_empty() && w.inbox.iter().all(|r| r.is_empty());
        if empty {
            let until_probe = w.probe_at.load(Ordering::Acquire).saturating_sub(mono_us());
            std::thread::park_timeout(std::time::Duration::from_micros(until_probe.min(5_000)));
        }
        w.sleeping.store(false, Ordering::SeqCst);
        idle = 0;
    }
}

fn process(w: &Arc<Worker>, item: Item) {
    match item {
        Item::In { tr, data, at_us } => ingress(w, &tr, data, at_us),
        Item::Out(e) => {
            if let Some((fan, ep)) = &e.slot
                && !fan.live(*ep)
            {
                crate::ops::drop_count("slot_stale");
                return;
            }
            for (t, rev) in &e.targets {
                deliver(w, t, *rev, &e.pkt);
            }
        }
        Item::Ctl(c) => match c {
            Ctl::Sr { row, src_key, sr, rtp } => crate::rtcp::send_sr(w, &row, src_key, &sr, rtp),
        },
    }
}

fn ingress(w: &Arc<Worker>, tr: &Arc<Transport>, data: Vec<u8>, at_us: u64) {
    if !tr.ready.load(Ordering::Acquire) {
        crate::ops::drop_count("srtp_not_ready");
        return;
    }
    let is_rtcp = data.len() > 1 && (192..=223).contains(&data[1]);
    let plain = {
        let Ok(mut g) = tr.srtp_rx.lock() else { return };
        let Some(ctx) = g.as_mut() else {
            crate::ops::drop_count("srtp_not_ready");
            return;
        };
        if is_rtcp { ctx.decrypt_rtcp(&data) } else { ctx.decrypt_rtp(&data) }
    };
    let plain = match plain {
        Ok(p) => p,
        Err(_) => {
            crate::ops::drop_count(if is_rtcp { "srtcp_fail" } else { "srtp_fail" });
            return;
        }
    };
    if is_rtcp {
        crate::rtcp::on_rtcp(w, tr, &plain);
    } else {
        on_rtp(w, tr, plain, at_us);
    }
}

pub fn on_rtp(w: &Arc<Worker>, tr: &Arc<Transport>, plain: Bytes, at_us: u64) {
    let Some(rtp) = parse_rtp(&plain) else {
        crate::ops::drop_count("rtp_malformed");
        return;
    };
    let ing = tr.ingress.load();
    let track = match ing.get(&rtp.ssrc) {
        Some(t) => t.clone(),
        None => match crate::r#pub::learn(tr, &rtp) {
            Some(t) => t,
            None => {
                crate::ops::drop_count("rtp_unknown_ssrc");
                return;
            }
        },
    };
    let ids = tr.ext_ids.load();
    if let Some(seq) = ext_get(rtp.ext, ids.twcc).filter(|v| v.len() == 2).map(|v| u16::from_be_bytes([v[0], v[1]])) {
        crate::rtcp::twcc_in(tr, seq, at_us as i64, track.ssrc);
    }
    if track.is_rtx(rtp.ssrc) {
        let fixed = match track.unwrap_rtx(&plain, rtp.hlen) {
            crate::r#pub::Rtx::Original(_, b) => Bytes::from(b),
            crate::r#pub::Rtx::Padding => {
                crate::ops::drop_count("rtx_padding");
                return;
            }
            crate::r#pub::Rtx::Malformed => {
                crate::ops::drop_count("rtp_malformed");
                return;
            }
        };
        let Some(orig) = parse_rtp(&fixed) else {
            crate::ops::drop_count("rtp_malformed");
            return;
        };
        if !track.on_repair(&orig).repair_passes() {
            crate::ops::drop_count("rtx_seen");
            return;
        }
        forward(w, tr, &track, &orig, fixed.clone(), at_us);
        return;
    }
    let now_ms = common::clock::steady_ms();
    if let Some(prev) = track.on_ingress(&rtp, &plain, now_ms, at_us, &ids) {
        voice(w, &track, prev, now_ms);
    }
    forward(w, tr, &track, &rtp, plain.clone(), at_us);
}

fn voice_onset(prev: u64, run: u64, last: u64, now_ms: u64) -> (u64, bool) {
    let run = if prev == 0 || now_ms.saturating_sub(prev) > crate::sub::VOICE_GAP_MS { now_ms } else { run };
    let due = now_ms.saturating_sub(run) >= crate::sub::VOICE_DELAY_MS && (last == 0 || now_ms.saturating_sub(last) >= crate::sub::VOICE_RETRY_MS);
    (run, due)
}

fn voice(w: &Worker, track: &crate::r#pub::PubTrack, prev: u64, now_ms: u64) {
    let old = track.voice_run_ms.load(Ordering::Acquire);
    let (run, due) = voice_onset(prev, old, track.voice_event_ms.load(Ordering::Acquire), now_ms);
    if run != old {
        track.voice_run_ms.store(run, Ordering::Release);
    }
    if !due || !track.stream.unplaced.load(Ordering::Acquire) {
        return;
    }
    track.voice_event_ms.store(now_ms, Ordering::Release);
    rt::voice_event(w.id, &track.stream);
}

pub fn on_pub_room(stream: &crate::r#pub::PubStream, pub_room: &str) -> bool {
    stream.room.load().as_str() == pub_room
}

pub fn pub_gate(stream: &crate::r#pub::PubStream, pub_room: Option<&str>) -> Option<&'static str> {
    match pub_room {
        Some(r) if on_pub_room(stream, r) => None,
        Some(_) => Some("off_pub_room"),
        None => Some("no_pub_room"),
    }
}

pub const OWN_SLOT: &str = "own_slot";

pub fn slot_row_gate(r: &DownRow, speaker: &str) -> Option<&'static str> {
    if r.user == speaker {
        return Some(OWN_SLOT);
    }
    if !r.open() {
        return Some("row_gate");
    }
    None
}

pub fn layered(row: &DownRow, stream: &crate::r#pub::PubStream) -> bool {
    !row.slot && stream.simulcast && stream.kind == Kind::Video
}

pub fn half_slot(tr: &Transport, kind: Kind) -> Result<(Arc<String>, Arc<SlotFan>), &'static str> {
    let room = tr.pub_room.load_full().ok_or("no_pub_room")?;
    let fan = crate::ops::slot_of(&room, kind).ok_or("prefan_gate")?;
    Ok((room, fan))
}

pub fn row_gate(stream: &crate::r#pub::PubStream, r: &DownRow) -> Option<&'static str> {
    if !r.open() {
        return Some("row_gate");
    }
    if stream.kind == Kind::Video && r.gate.load().as_ref().map(|g| !g.load(Ordering::Acquire)).unwrap_or(true) {
        return Some("ready_gate");
    }
    None
}

fn forward(w: &Arc<Worker>, tr: &Arc<Transport>, track: &Arc<crate::r#pub::PubTrack>, rtp: &Rtp<'_>, plain: Bytes, at_us: u64) {
    let now_ms = common::clock::steady_ms();
    let ids = tr.ext_ids.load();
    let stream = &track.stream;
    let audio_level = if stream.kind == Kind::Audio { ext_get(rtp.ext, ids.audio_level).and_then(|v| v.first().copied()) } else { None };
    let payload = &plain[rtp.hlen..];
    let red_pt = if stream.kind == Kind::Audio { stream.red_pt } else { None };
    let body = red::unpadded(plain[0], payload);
    if red_pt.is_some() && body.is_empty() {
        if let Ok(mut g) = track.red.lock() {
            g.padding(rtp.seq);
        }
        crate::ops::drop_count("red_padding");
        return;
    }
    let red = match red_pt {
        Some(rp) if rtp.pt == rp => match red::parse(body, stream.pt) {
            Some(r) => Some(r),
            None => {
                crate::ops::drop_count("red_invalid");
                return;
            }
        },
        _ => None,
    };
    let keyframe = stream.kind == Kind::Video && crate::trk::is_keyframe(stream.codec_name(), payload);
    let vp8 = stream.kind == Kind::Video && stream.codec_name().eq_ignore_ascii_case("VP8");
    let mut pkt = Pkt {
        data: plain.clone(),
        hlen: rtp.hlen,
        seq: rtp.seq,
        ts: rtp.ts,
        marker: rtp.marker,
        audio_level,
        src_key: track.src_key,
        covers: match (&red, stream.kind) {
            (Some(r), _) => core::opus_toc_samples(&payload[r.primary_at as usize..]),
            (None, Kind::Audio) => core::opus_toc_samples(payload),
            (None, Kind::Video) => 1,
        },
        at_us,
        keyframe,
        transit: true,
        track: Some(track.clone()),
        ep: 0,
        pic: if vp8 { core::vp8_pic(payload) } else { None },
        tl: if vp8 {
            crate::sim::temporal::vp8_tl(payload)
        } else if stream.kind == Kind::Video && ids.dd != 0 {
            ext_get(rtp.ext, ids.dd).and_then(|raw| track.dd_tl(raw))
        } else {
            None
        },
        body: match red {
            Some(r) => red::Body::Red(r),
            None => red::Body::Plain,
        },
        lane: red::Lane::All,
    };
    if keyframe {
        track.last_keyframe_ms.store(now_ms, Ordering::Release);
    }
    if stream.simulcast
        && let Ok(mut r) = track.rate_tl.lock()
        && let Some(w) = r.get_mut(pkt.tl.map(|x| x.tid as usize).unwrap_or(0))
    {
        w.add(now_ms, pkt.data.len() as u64);
    }
    let mut targets = TARGETS.take();
    let mut slot: Option<(Arc<SlotFan>, u64)> = None;
    if stream.is_half() {
        let (room, fan) = match half_slot(tr, stream.kind) {
            Ok(x) => x,
            Err(why) => {
                crate::ops::drop_count(why);
                if red_pt.is_some() {
                    red_drop(track, rtp.seq, rtp.ts);
                }
                return;
            }
        };
        let Some(ep) = fan.admit(&tr.user) else {
            if red_pt.is_some() {
                red_drop(track, rtp.seq, rtp.ts);
            }
            if pre_release(at_us, tr.release_rx_us.load(Ordering::Acquire)) {
                crate::ops::drop_count("pre_release_tail");
                return;
            }
            crate::ops::drop_count("prefan_gate");
            if track.blocked_notify(at_us) {
                crate::ops::floor_blocked_rtp(&room, tr);
            }
            return;
        };
        let first = ep.pass_gate(at_us);
        ep.last_rtp_us.store(at_us, Ordering::Release);
        let prev = ep.last_notify_us.load(Ordering::Relaxed);
        if first || at_us.saturating_sub(prev) >= BLOCKED_NOTIFY_US {
            ep.last_notify_us.store(at_us, Ordering::Relaxed);
            crate::ops::floor_rtp(&room, tr, first, ep.grant);
        }
        pkt.ep = ep.id;
        pkt.src_key = core::episode_src(track.src_key, ep.id);
        for r in fan.rows.load().iter() {
            let rev = r.rev();
            match slot_row_gate(r, &tr.user) {
                None => targets.push((r.clone(), rev)),
                Some(OWN_SLOT) => {}
                Some(why) => crate::ops::drop_count(why),
            }
        }
        slot = Some((fan.clone(), ep.id));
    } else {
        let room = tr.pub_room.load_full();
        if let Some(why) = pub_gate(stream, room.as_deref().map(|r| r.as_str())) {
            crate::ops::drop_count(why);
            if red_pt.is_some() {
                red_drop(track, rtp.seq, rtp.ts);
            }
            return;
        }
        for r in stream.rows.load().iter() {
            let rev = r.rev();
            if let Some(why) = row_gate(stream, r) {
                crate::ops::drop_count(why);
                continue;
            }
            targets.push((r.clone(), rev));
        }
    }
    let dest = match &slot {
        Some((fan, ep)) => red::Dest::Episode(fan.id, *ep),
        None => red::Dest::Full(tr.pub_room.load().as_ref().map(|r| Arc::as_ptr(r) as u64).unwrap_or(0)),
    };
    let recovered = match red_pt {
        Some(_) => red_pass(track, dest, rtp, payload, &mut pkt),
        None => [None, None],
    };
    if targets.is_empty() {
        TARGETS.set(targets);
        return;
    }
    let m = match media() {
        Some(m) => m,
        None => return,
    };
    let last = recovered.iter().flatten().count();
    let mut by_worker = BUCKETS.take();
    by_worker.resize_with(m.workers.len(), Vec::new);
    for t in targets.drain(..) {
        let i = t.0.conn.worker.min(m.workers.len() - 1);
        by_worker[i].push(t);
    }
    TARGETS.set(targets);
    for (i, rows) in by_worker.iter_mut().enumerate() {
        if rows.is_empty() {
            continue;
        }
        if i == w.id {
            for p in recovered.iter().flatten().chain(std::iter::once(&pkt)) {
                for (r, rev) in rows.iter() {
                    deliver(w, r, *rev, p);
                }
            }
            rows.clear();
        } else {
            for (k, p) in recovered.iter().flatten().chain(std::iter::once(&pkt)).enumerate() {
                let t = if k == last { std::mem::take(rows) } else { rows.clone() };
                if let Some(Item::Out(e)) = m.workers[i].offer(w.id + 1, Item::Out(Egress { pkt: p.clone(), targets: t, slot: slot.clone() })) {
                    for (r, _) in &e.targets {
                        r.drops.fetch_add(1, Ordering::Relaxed);
                        crate::ops::drop_count("egress_queue_full");
                    }
                }
            }
        }
    }
    BUCKETS.set(by_worker);
}

fn red_drop(track: &crate::r#pub::PubTrack, seq: u16, ts: u32) {
    if let Ok(mut g) = track.red.lock() {
        g.on_drop(seq, ts);
    }
}

fn red_pass(track: &Arc<crate::r#pub::PubTrack>, dest: red::Dest, rtp: &Rtp<'_>, payload: &[u8], pkt: &mut Pkt) -> [Option<Pkt>; red::RECOVER_MAX] {
    let mut out = [None, None];
    let Ok(mut g) = track.red.lock() else { return out };
    let seq = g.fold(rtp.seq);
    pkt.seq = seq;
    let cut = g.pass(dest, rtp.ts);
    pkt.lane = g.lane(seq, rtp.ts);
    if let red::Body::Red(r) = pkt.body {
        let r = red::Red { cut, ..r };
        pkt.body = red::Body::Red(r);
        let recs = g.recover(r, payload, seq, rtp.ts);
        for (slot, x) in out.iter_mut().zip(recs.as_slice()) {
            *slot = Some(recovered_pkt(pkt, x));
        }
    }
    g.sent(seq, rtp.ts);
    out
}

fn recovered_pkt(base: &Pkt, x: &red::Recover) -> Pkt {
    Pkt {
        seq: x.seq,
        ts: x.ts,
        marker: false,
        audio_level: None,
        covers: x.covers,
        keyframe: false,
        pic: None,
        tl: None,
        body: red::Body::Block(x.block),
        lane: red::Lane::StripOnly,
        ..base.clone()
    }
}

pub fn deliver(w: &Worker, row: &DownRow, rev: u64, pkt: &Pkt) {
    if !row_same(row, rev) {
        crate::ops::drop_count("row_stale");
        return;
    }
    send_down(w, row, pkt);
}

pub fn egress_rtp(row: &DownRow, pkt: &Pkt, mapped: &core::Mapped, t_us: u64, out: &mut Vec<u8>) -> u16 {
    let conn = &row.conn;
    let twcc = conn.twcc_seq.fetch_add(1, Ordering::AcqRel);
    let table = row.ext.load();
    out.clear();
    let (b0, byte1) = match pkt.body {
        red::Body::Block(_) => (0, 0),
        _ => (pkt.data[0] & 0x20, pkt.data[1]),
    };
    let csrc = if conn.source_tag { pkt.track.as_ref().map(|t| t.stream.csrc) } else { None };
    out.push(0x80 | b0 | u8::from(csrc.is_some()));
    let main_pt = row.pt_of(pkt.track.as_ref().and_then(|t| t.stream.codec_id));
    let payload = &pkt.data[pkt.hlen..];
    let floor = row.red_floor();
    let red_blocks = match pkt.body {
        red::Body::Red(r) => Some((r, r.kept(payload, pkt.ts).filter(move |b| red::floor_keeps(floor, mapped.ts.wrapping_sub(b.ts_off as u32))))),
        _ => None,
    };
    let bare = crate::ops::policy().media.audio_red_bare;
    let red_out = red_blocks.as_ref().filter(|(_, it)| red::sends_red(row.takes_red(), it.clone().next().is_some(), bare));
    out.push(core::pt_byte1(byte1, if red_out.is_some() { row.red_pt.load(Ordering::Relaxed) } else { main_pt }));
    out.extend_from_slice(&mapped.seq.to_be_bytes());
    out.extend_from_slice(&mapped.ts.to_be_bytes());
    out.extend_from_slice(&row.ssrc.to_be_bytes());
    if let Some(c) = csrc {
        out.extend_from_slice(&c.to_be_bytes());
    }
    let inp = ExtInput { mid: row.mid.as_bytes(), audio_level: pkt.audio_level, t_us, twcc_seq: Some(twcc) };
    let n = crate::sub::ext::build(&table, &inp, out);
    if n > 0 {
        out[0] |= 0x10;
    }
    let body = out.len();
    match (red_out, &red_blocks, pkt.body) {
        (Some((r, it)), _, _) => red::write_red(out, payload, it.clone(), r.primary_at as usize, main_pt),
        (None, Some((r, _)), _) => out.extend_from_slice(&payload[r.primary_at as usize..]),
        (None, None, red::Body::Block(b)) => out.extend_from_slice(b.bytes(payload)),
        (None, None, _) => out.extend_from_slice(payload),
    }
    if let Some(d) = &pkt.pic {
        core::vp8_write(&mut out[body..], d, mapped.pid, mapped.tl0);
    }
    twcc
}

pub fn send_down(w: &Worker, row: &DownRow, pkt: &Pkt) {
    let Some(m) = media() else { return };
    let conn = &row.conn;
    if conn.closed.load(Ordering::Acquire) {
        crate::ops::drop_count("transport_gone");
        return;
    }
    if !conn.ready.load(Ordering::Acquire) {
        crate::ops::drop_count("egress_unready");
        return;
    }
    let now_ms = common::clock::steady_ms();
    let Some(path) = conn.send_ok(now_ms, |id| m.tcp_open(id)) else {
        crate::ops::drop_count("egress_unready");
        return;
    };
    if let Some(t) = &pkt.track
        && layered(row, &t.stream)
        && !crate::sim::admit(row, t, pkt.keyframe, now_ms)
    {
        return;
    }
    if !pkt.lane.admits(row.takes_red()) {
        return;
    }
    let (mapped, prev_last) = match row.rw.lock() {
        Ok(mut rw) => {
            let prev = rw.last;
            if row.kind == Kind::Video && rw.src != Some(pkt.src_key) && !pkt.keyframe {
                drop(rw);
                crate::ops::drop_count("await_keyframe");
                row.key.on_drop(now_ms);
                if let Some(t) = &pkt.track {
                    crate::rtcp::request_pli(t, crate::rtcp::PLI_AWAIT_KEY);
                }
                return;
            }
            if let Some(tl) = pkt.tl
                && !row.slot
                && !crate::sim::temporal_keep(row, tl, pkt.keyframe, now_ms)
            {
                rw.skip(pkt.src_key, pkt.seq, pkt.pic.as_ref());
                return;
            }
            (rw.map_pic(pkt.src_key, pkt.seq, pkt.ts, now_ms, pkt.covers, pkt.pic.as_ref()).ok_or_else(|| if rw.skipped(pkt.seq) { "skipped_seq" } else { "pre_boundary" }), prev)
        }
        Err(_) => return,
    };
    let mapped = match mapped {
        Ok(m) => m,
        Err(why) => {
            crate::ops::drop_count(why);
            return;
        }
    };
    if pkt.ep != 0 {
        row.last_ep.store(pkt.ep, Ordering::Release);
    }
    if row.kind == Kind::Audio {
        row.keep_red_floor(prev_last, &mapped);
    }
    if (mapped.switched || row.src_track.load().is_none())
        && let Some(t) = &pkt.track
    {
        row.src_track.store(Some(t.clone()));
    }
    let sealed = EGRESS.with_borrow_mut(|out| {
        let twcc = egress_rtp(row, pkt, &mapped, mono_us(), out);
        let mut g = conn.srtp_tx.lock().map_err(|_| "egress_unready")?;
        let enc = g.as_mut().ok_or("egress_unready")?.encrypt_rtp(out).map_err(|_| "srtp_protect_fail")?;
        Ok((twcc, enc))
    });
    let (twcc, enc) = match sealed {
        Ok(x) => x,
        Err(why) => {
            crate::ops::drop_count(why);
            return;
        }
    };
    if !m.send_on(&w.sock, path, &enc) {
        row.drops.fetch_add(1, Ordering::Relaxed);
        crate::ops::drop_count("send_fail");
        return;
    }
    if pkt.keyframe {
        row.key.on_key(mapped.ts);
        if let Ok(mut l) = row.nack.lock() {
            l.on_key_sent();
        }
    }
    crate::rtcp::sent_twcc(conn, twcc, enc.len(), mono_us(), 0);
    row.sent.fetch_add(1, Ordering::Relaxed);
    row.bytes.fetch_add(enc.len() as u64, Ordering::Relaxed);
    row.last_at.store(now_ms, Ordering::Relaxed);
    conn.tx.packets.fetch_add(1, Ordering::Relaxed);
    conn.tx.bytes.fetch_add(enc.len() as u64, Ordering::Relaxed);
    if pkt.transit {
        w.transit.record(mono_us().saturating_sub(pkt.at_us));
    }
}

#[cfg(test)]
mod tests {
    use super::core::{Rewriter, episode_src};
    use super::voice_onset;
    use crate::sub::{VOICE_DELAY_MS, VOICE_GAP_MS, VOICE_RETRY_MS};

    struct Sender {
        seq: u16,
        ts: u32,
        at: u64,
    }

    impl Sender {
        fn spurt(&mut self, rw: &mut Rewriter, key: u64, n: u32) -> Vec<u32> {
            let mut out = Vec::new();
            for _ in 0..n {
                if let Some(m) = rw.map(key, self.seq, self.ts, self.at, 960) {
                    out.push(m.ts);
                }
                self.seq = self.seq.wrapping_add(1);
                self.ts = self.ts.wrapping_add(960);
                self.at += 20;
            }
            out
        }
    }

    fn across_pause(first_key: u64, second_key: u64, pause_ms: u64) -> u32 {
        let mut rw = Rewriter::new(48_000);
        let mut s = Sender { seq: 100, ts: 1_000, at: 0 };
        let a = s.spurt(&mut rw, first_key, 50);
        s.at += pause_ms;
        let b = s.spurt(&mut rw, second_key, 50);
        b[0].wrapping_sub(a[a.len() - 1])
    }

    #[test]
    fn rtp_received_before_release_is_a_tail_not_a_violation() {
        assert!(super::pre_release(1_000, 1_500));
        assert!(!super::pre_release(1_500, 1_500));
        assert!(!super::pre_release(2_000, 1_500));
        assert!(!super::pre_release(1_000, 0), "놓기를 받은 적이 없으면 꼬리가 아니다");
    }

    #[test]
    fn regrant_same_speaker_is_a_source_switch() {
        for pause_ms in [1_000u64, 5_000, 30_000] {
            let gap = across_pause(episode_src(7, 1 << 40), episode_src(7, (1 << 40) + 2), pause_ms) as u64;
            let want = (pause_ms + 20) * 48;
            assert!(gap + 960 >= want && gap <= want + 960, "쉼 {pause_ms}ms 건너 ts 차 {gap} — 흐른 시간만큼 벌어져야 한다");
            assert_eq!(across_pause(7, 7, pause_ms), 960, "출처가 트랙이면 멈춘 ts 가 그대로 나간다(고치기 전 꼴)");
        }
        assert_ne!(episode_src(7, 1 << 40), episode_src(7, (1 << 40) + 1));
        assert_ne!(episode_src(7, 1 << 40), episode_src(8, 1 << 40));
    }

    fn talk(from: u64, until: u64, step: u64, last: u64) -> Option<u64> {
        let (mut prev, mut run) = (0, 0);
        let mut t = from;
        while t <= until {
            let (r, due) = voice_onset(prev, run, last, t);
            if due {
                return Some(t);
            }
            (prev, run) = (t, r);
            t += step;
        }
        None
    }

    #[test]
    fn voice_fires_after_delay_of_steady_voice() {
        assert_eq!(voice_onset(0, 0, 0, 1_000), (1_000, false));
        assert_eq!(talk(1_000, 1_000 + VOICE_DELAY_MS - 20, 20, 0), None);
        assert_eq!(talk(1_000, 2_000, 20, 0), Some(1_000 + VOICE_DELAY_MS));
    }

    #[test]
    fn voice_gap_over_limit_restarts_run() {
        assert_eq!(voice_onset(1_000 + VOICE_DELAY_MS - VOICE_GAP_MS, 1_000, 0, 1_000 + VOICE_DELAY_MS), (1_000, true));
        let prev = 1_000 + VOICE_DELAY_MS - VOICE_GAP_MS - 1;
        assert_eq!(voice_onset(prev, 1_000, 0, 1_000 + VOICE_DELAY_MS), (1_000 + VOICE_DELAY_MS, false));
    }

    #[test]
    fn voice_retry_waits_r_after_last_event() {
        let last = 1_200;
        assert_eq!(voice_onset(last + VOICE_RETRY_MS - 40, 1_000, last, last + VOICE_RETRY_MS - 20), (1_000, false));
        assert_eq!(voice_onset(last + VOICE_RETRY_MS - 20, 1_000, last, last + VOICE_RETRY_MS), (1_000, true));
    }
}
