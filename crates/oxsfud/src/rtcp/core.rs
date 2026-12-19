// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:IMPL-RTCP-TERMINATE · 정:RULE-CONC-SANS-IO · 정:CAND-RTCP-TWCC-HISTORY · model: claude-opus-5-5
//! RTCP 산수 — 수신 통계(RFC 3550 A.1 · A.3 · A.8) · TWCC 피드백 창(draft-holmer §3.1 · libwebrtc 창). 시각은 인자.

use std::collections::BTreeMap;

const MIN_SEQUENTIAL: u32 = 2;
const MAX_DROPOUT: u32 = 3000;
const MAX_MISORDER: u32 = 100;
const SEQ_MOD: u32 = 1 << 16;

#[derive(Debug, Clone, Default)]
pub struct RecvStats {
    pub clock: u32,
    max_seq: u16,
    cycles: u32,
    base_seq: u32,
    bad_seq: u32,
    probation: u32,
    received: u32,
    expected_prior: u32,
    received_prior: u32,
    transit: Option<u32>,
    jitter: f64,
    started: bool,
    pub packets: u64,
    pub bytes: u64,
    packets_prior: u64,
    quiet: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub fraction: u8,
    pub lost: i32,
    pub extended_max: u32,
    pub jitter: u32,
}

impl RecvStats {
    pub fn new(clock: u32) -> RecvStats {
        RecvStats { clock, ..Default::default() }
    }

    fn init_seq(&mut self, seq: u16) {
        self.base_seq = seq as u32;
        self.max_seq = seq;
        self.bad_seq = SEQ_MOD + 1;
        self.cycles = 0;
        self.received = 0;
        self.received_prior = 0;
        self.expected_prior = 0;
    }

    fn update_seq(&mut self, seq: u16) -> bool {
        if !self.started {
            self.started = true;
            self.init_seq(seq);
            self.max_seq = seq.wrapping_sub(1);
            self.probation = MIN_SEQUENTIAL;
        }
        let udelta = seq.wrapping_sub(self.max_seq) as u32;
        if self.probation > 0 {
            if seq as u32 == self.max_seq as u32 + 1 {
                self.probation -= 1;
                self.max_seq = seq;
                if self.probation == 0 {
                    self.init_seq(seq);
                    self.received += 1;
                    return true;
                }
            } else {
                self.probation = MIN_SEQUENTIAL - 1;
                self.max_seq = seq;
            }
            return false;
        }
        if udelta < MAX_DROPOUT {
            if seq < self.max_seq {
                self.cycles += SEQ_MOD;
            }
            self.max_seq = seq;
        } else if udelta <= SEQ_MOD - MAX_MISORDER {
            if seq as u32 == self.bad_seq {
                self.init_seq(seq);
            } else {
                self.bad_seq = (seq as u32 + 1) & (SEQ_MOD - 1);
                return false;
            }
        }
        self.received += 1;
        true
    }

    pub fn update(&mut self, seq: u16, ts: u32, arrival_ms: u64, bytes: usize) -> bool {
        let valid = self.update_seq(seq);
        self.packets += 1;
        self.bytes += bytes as u64;
        let arrival = ((arrival_ms as u128 * self.clock as u128 / 1000) & 0xffff_ffff) as u32;
        let transit = arrival.wrapping_sub(ts);
        if let Some(prev) = self.transit {
            let d = (transit.wrapping_sub(prev) as i32).unsigned_abs() as f64;
            self.jitter += (d - self.jitter) / 16.0;
        }
        self.transit = Some(transit);
        valid
    }

    pub fn extended_max(&self) -> u32 {
        self.cycles + self.max_seq as u32
    }

    pub fn lost(&self) -> i64 {
        if !self.started || self.probation > 0 {
            return 0;
        }
        let expected = self.extended_max().wrapping_sub(self.base_seq).wrapping_add(1);
        expected as i64 - self.received as i64
    }

    pub fn jitter_secs(&self) -> f64 {
        if self.clock == 0 { 0.0 } else { self.jitter / self.clock as f64 }
    }

    pub fn close_period(&mut self) -> u32 {
        self.quiet = if self.packets == self.packets_prior { self.quiet.saturating_add(1) } else { 0 };
        self.packets_prior = self.packets;
        self.quiet
    }

    pub fn quiet_periods(&self) -> u32 {
        self.quiet
    }

    pub fn report(&mut self) -> Option<Report> {
        if !self.started || self.probation > 0 {
            return None;
        }
        let ext = self.extended_max();
        let expected = ext.wrapping_sub(self.base_seq).wrapping_add(1);
        let lost = (expected as i64 - self.received as i64).clamp(-0x80_0000, 0x7f_ffff) as i32;
        let expected_interval = expected.wrapping_sub(self.expected_prior);
        self.expected_prior = expected;
        let received_interval = self.received.wrapping_sub(self.received_prior);
        self.received_prior = self.received;
        let lost_interval = expected_interval as i64 - received_interval as i64;
        let fraction = if expected_interval == 0 || lost_interval <= 0 {
            0
        } else {
            ((lost_interval << 8) / expected_interval as i64).min(255) as u8
        };
        Some(Report { fraction, lost, extended_max: ext, jitter: self.jitter as u32 })
    }
}

pub fn stream_idle(idle_periods: u16, quiet: u32) -> bool {
    idle_periods > 0 && quiet >= idle_periods as u32
}

pub fn remb_ssrcs(idle_periods: u16, streams: &[(u32, u32)]) -> Vec<u32> {
    streams.iter().filter(|(_, q)| !stream_idle(idle_periods, *q)).map(|(s, _)| *s).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpKnobs {
    pub rr_ms: u64,
    pub remb_ms: u64,
    pub idle_periods: u16,
    pub idle_rr_ms: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UpTimer {
    pub next_rr: u64,
    pub next_remb: u64,
    pub next_idle_rr: u64,
    pub idle: bool,
}

impl UpTimer {
    fn due(slot: &mut u64, now: u64, every: u64) -> bool {
        if now >= *slot {
            *slot = now + every;
            return true;
        }
        false
    }

    pub fn rr_due(&mut self, k: &UpKnobs, now: u64) -> bool {
        Self::due(&mut self.next_rr, now, k.rr_ms)
    }

    pub fn remb_due(&mut self, k: &UpKnobs, now: u64) -> bool {
        Self::due(&mut self.next_remb, now, k.remb_ms)
    }

    pub fn after_rr(&mut self, k: &UpKnobs, now: u64, blocks: usize) -> Option<bool> {
        let idle = k.idle_periods > 0 && blocks == 0;
        if blocks > 0 || self.next_idle_rr == 0 {
            self.next_idle_rr = now + k.idle_rr_ms;
        }
        if self.idle == idle {
            return None;
        }
        self.idle = idle;
        Some(idle)
    }

    pub fn empty_rr_due(&mut self, k: &UpKnobs, now: u64) -> bool {
        self.idle && k.idle_rr_ms > 0 && Self::due(&mut self.next_idle_rr, now, k.idle_rr_ms)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feedback {
    pub base_seq: u16,
    pub status_count: u16,
    pub reference_time: u32,
    pub fb_count: u8,
    pub symbols: Vec<u8>,
    pub deltas_250us: Vec<i32>,
}

pub const SYM_NONE: u8 = 0;
pub const SYM_SMALL: u8 = 1;
pub const SYM_LARGE: u8 = 2;

#[derive(Debug, Clone, Default)]
pub struct TwccRecv {
    arrivals: BTreeMap<i64, i64>,
    begin: Option<i64>,
    last: Option<i64>,
    window_start: Option<i64>,
    fb_count: u8,
}

pub const KEEP_US: i64 = 500_000;
pub const MAX_STATUS: i64 = 2001;
pub const HISTORY: i64 = 1 << 15;

impl TwccRecv {
    fn unwrap(&self, seq: u16) -> i64 {
        match self.last {
            None => seq as i64,
            Some(l) => l + seq.wrapping_sub(l as u16) as i16 as i64,
        }
    }

    pub fn record(&mut self, seq: u16, arrival_us: i64) {
        let u = self.unwrap(seq);
        if let (Some(w), Some(l)) = (self.window_start, self.last)
            && w > l
            && arrival_us >= KEEP_US
        {
            self.cull(u, arrival_us - KEEP_US);
        }
        match self.window_start {
            Some(w) if u >= w => {}
            _ => self.window_start = Some(u),
        }
        if !self.arrivals.contains_key(&u) {
            self.add(u, arrival_us);
        }
        if let (Some(w), Some(b)) = (self.window_start, self.begin)
            && w < b
        {
            self.window_start = Some(b);
        }
    }

    fn cull(&mut self, u: i64, limit: i64) {
        let (Some(b), Some(l)) = (self.begin, self.last) else { return };
        let to = u.min(l + 1);
        if b >= to {
            return;
        }
        let mut nb = to;
        while let Some((&k, &t)) = self.arrivals.first_key_value() {
            if k >= to {
                break;
            }
            if t >= limit {
                nb = k;
                break;
            }
            self.arrivals.pop_first();
        }
        self.begin = Some(nb);
    }

    fn add(&mut self, u: i64, arrival_us: i64) {
        match (self.begin, self.last) {
            (Some(b), Some(l)) => {
                if u < b {
                    if l + 1 - u > HISTORY {
                        return;
                    }
                    self.begin = Some(u);
                } else if u > l {
                    if u >= l + HISTORY {
                        self.arrivals.clear();
                        self.begin = Some(u);
                    } else if b < u + 1 - HISTORY {
                        let nb = u + 1 - HISTORY;
                        while self.arrivals.first_key_value().is_some_and(|(&k, _)| k < nb) {
                            self.arrivals.pop_first();
                        }
                        self.begin = Some(nb);
                    }
                    self.last = Some(u);
                }
            }
            _ => {
                self.begin = Some(u);
                self.last = Some(u);
            }
        }
        self.arrivals.insert(u, arrival_us);
    }

    pub fn pending(&self) -> bool {
        let Some(w) = self.window_start else { return false };
        self.arrivals.range(w..).next().is_some()
    }

    pub fn build(&mut self) -> Option<Feedback> {
        let w = self.window_start?;
        let (&first_seq, &first_t) = self.arrivals.range(w..).next()?;
        let reference_time = first_t.div_euclid(64_000);
        let mut last = reference_time * 64_000;
        let base = w.max(first_seq - (MAX_STATUS - 1));
        let mut symbols = Vec::new();
        let mut deltas = Vec::new();
        let mut next = base;
        for (&s, &t) in self.arrivals.range(base..) {
            if s - base + 1 > MAX_STATUS {
                break;
            }
            let d = t - last;
            let q = if d >= 0 { (d + 125) / 250 } else { -((-d + 125) / 250) };
            if !(-32768..=32767).contains(&q) {
                break;
            }
            symbols.resize((s - base) as usize, SYM_NONE);
            symbols.push(if (0..=255).contains(&q) { SYM_SMALL } else { SYM_LARGE });
            deltas.push(q as i32);
            last += q * 250;
            next = s + 1;
        }
        if symbols.is_empty() {
            return None;
        }
        let fb = Feedback {
            base_seq: base as u16,
            status_count: symbols.len() as u16,
            reference_time: (reference_time as u32) & 0x00ff_ffff,
            fb_count: self.fb_count,
            symbols,
            deltas_250us: deltas,
        };
        self.fb_count = self.fb_count.wrapping_add(1);
        self.window_start = Some(next);
        Some(fb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twcc_small_run() {
        let mut t = TwccRecv::default();
        for (s, a) in [(10u16, 1_000_000i64), (11, 1_020_000), (12, 1_040_000)] {
            t.record(s, a);
        }
        let f = t.build().unwrap();
        assert_eq!((f.base_seq, f.status_count, f.reference_time), (10, 3, 15));
        assert_eq!(f.deltas_250us, vec![160, 80, 80]);
    }

    #[test]
    fn twcc_history_holds_at_most_two_to_the_fifteen_and_culls_only_when_a_new_window_opens() {
        let mut t = TwccRecv::default();
        for i in 0..40_000u32 {
            t.record(i as u16, 1_024_000 + i as i64);
        }
        assert_eq!(t.arrivals.len(), 1 << 15);
        assert_eq!(t.begin, Some(40_000 - (1 << 15)));
        let f = t.build().unwrap();
        assert_eq!((f.base_seq, f.status_count), ((40_000 - (1 << 15)) as u16, 2001));
        let mut u = TwccRecv::default();
        u.record(1, 1_000_000);
        u.record(2, 1_000_000);
        u.record(3, 3_000_000);
        assert_eq!(u.arrivals.len(), 3);
        while u.build().is_some() {}
        u.record(4, 3_000_001);
        assert_eq!(u.arrivals.keys().copied().collect::<Vec<_>>(), vec![3, 4]);
    }

    #[test]
    fn recv_lost_and_jitter_read_without_moving_report() {
        let mut r = RecvStats::new(48_000);
        assert_eq!(r.lost(), 0);
        for (i, seq) in [100u16, 101, 102, 105, 106].into_iter().enumerate() {
            r.update(seq, seq as u32 * 960, 1_000 + i as u64 * 20, 100);
        }
        assert_eq!(r.lost(), 2);
        assert_eq!(r.lost(), 2);
        assert_eq!((r.packets, r.bytes), (5, 500));
        assert!(r.jitter_secs() >= 0.0);
        assert_eq!(r.report().map(|x| x.lost), Some(2));
    }
}
