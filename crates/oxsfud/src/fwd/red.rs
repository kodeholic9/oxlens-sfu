// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:IMPL-FWD-AUDIO-RED · 연:RULE-LINK-EGRESS-REWRITE · 정:IMPL-FLR-MEDIA-BIND · model: claude-opus-5-5
//! 음성 RED(RFC 2198) — 헤더 읽기 · 출처 시작 ts 자르기(트랙의 시작 상태 형) · 복구 패킷 고르기(뒤에서부터 시간 이어짐) · 받을 줄 형 · 줄마다 본문 짓기. 시계 · 소켓 없음.

pub const MAX_BLOCKS: usize = 32;
pub const TS_WINDOW: u32 = 1 << 14;
pub const RECOVER_MAX: usize = 2;
pub const SEQ_WINDOW: u16 = 64;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Block {
    pub ts_off: u16,
    pub at: u16,
    pub len: u16,
}

impl Block {
    pub fn bytes(self, payload: &[u8]) -> &[u8] {
        &payload[self.at as usize..self.at as usize + self.len as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Red {
    pub n: u8,
    pub primary_at: u16,
    pub cut: Cut,
}

impl Red {
    pub fn blocks<'a>(self, payload: &'a [u8]) -> Blocks<'a> {
        Blocks { p: payload, i: 0, n: self.n as usize, at: self.n as usize * 4 + 1 }
    }

    pub fn kept<'a>(self, payload: &'a [u8], ts: u32) -> impl Iterator<Item = Block> + Clone + 'a {
        self.blocks(payload).filter(move |b| self.cut.keeps(ts.wrapping_sub(b.ts_off as u32)))
    }
}

#[derive(Debug, Clone)]
pub struct Blocks<'a> {
    p: &'a [u8],
    i: usize,
    n: usize,
    at: usize,
}

impl Iterator for Blocks<'_> {
    type Item = Block;

    fn next(&mut self) -> Option<Block> {
        if self.i >= self.n {
            return None;
        }
        let h = &self.p[self.i * 4..self.i * 4 + 4];
        let b = Block { ts_off: ((h[1] as u16) << 6) | (h[2] as u16 >> 2), at: self.at as u16, len: (((h[2] & 0x03) as u16) << 8) | h[3] as u16 };
        self.i += 1;
        self.at += b.len as usize;
        Some(b)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Body {
    Plain,
    Red(Red),
    Block(Block),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    All,
    RedOnly,
    StripOnly,
}

impl Lane {
    pub fn admits(self, takes_red: bool) -> bool {
        match self {
            Lane::All => true,
            Lane::RedOnly => takes_red,
            Lane::StripOnly => !takes_red,
        }
    }
}

pub fn parse(p: &[u8], opus_pt: u8) -> Option<Red> {
    let mut n = 0usize;
    let mut sum = 0usize;
    loop {
        let b = *p.get(n * 4)?;
        if b & 0x7f != opus_pt {
            return None;
        }
        if b & 0x80 == 0 {
            break;
        }
        if n + 1 >= MAX_BLOCKS {
            return None;
        }
        let h = p.get(n * 4..n * 4 + 4)?;
        sum += (((h[2] & 0x03) as usize) << 8) | h[3] as usize;
        n += 1;
    }
    let primary_at = n * 4 + 1 + sum;
    if primary_at > p.len() {
        return None;
    }
    Some(Red { n: n as u8, primary_at: primary_at as u16, cut: Cut::Keep })
}

pub fn unpadded(byte0: u8, payload: &[u8]) -> &[u8] {
    if byte0 & 0x20 == 0 {
        return payload;
    }
    let pad = payload.last().copied().unwrap_or(0) as usize;
    if pad == 0 || pad > payload.len() {
        return payload;
    }
    &payload[..payload.len() - pad]
}

pub fn toc_samples(p: &[u8]) -> Option<u32> {
    let toc = *p.first()?;
    let config = toc >> 3;
    let frame_x10: u32 = match config {
        0..=11 => [100, 200, 400, 600][(config % 4) as usize],
        12..=15 => [100, 200][(config % 2) as usize],
        _ => [25, 50, 100, 200][(config % 4) as usize],
    };
    let frames: u32 = match toc & 0x03 {
        0 => 1,
        1 | 2 => 2,
        _ => (*p.get(1)? & 0x3f) as u32,
    };
    if frames == 0 {
        return None;
    }
    Some(frame_x10 * 48 * frames / 10)
}

fn not_before(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) >= 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dest {
    Full(u64),
    Episode(u64, u64),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Origin {
    #[default]
    Unset,
    Set { dest: Dest, start: u32, done: bool },
}

impl Origin {
    fn dest(self) -> Option<Dest> {
        match self {
            Origin::Unset => None,
            Origin::Set { dest, .. } => Some(dest),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    Keep,
    All,
    Before(u32),
}

impl Cut {
    pub fn keeps(self, block_ts: u32) -> bool {
        match self {
            Cut::Keep => true,
            Cut::All => false,
            Cut::Before(start) => not_before(block_ts, start),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Recover {
    pub seq: u16,
    pub ts: u32,
    pub block: Block,
    pub covers: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Recovered {
    n: u8,
    items: [Recover; RECOVER_MAX],
}

impl Recovered {
    pub fn as_slice(&self) -> &[Recover] {
        &self.items[..self.n as usize]
    }

    fn push(&mut self, r: Recover) {
        self.items[self.n as usize] = r;
        self.n += 1;
    }

    fn full(&self) -> bool {
        self.n as usize >= RECOVER_MAX
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    Yes,
    No,
    TooOld,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SeqWin {
    top: Option<u16>,
    bits: u64,
}

impl SeqWin {
    pub fn seen(&self, seq: u16) -> Seen {
        let Some(top) = self.top else { return Seen::No };
        let back = top.wrapping_sub(seq);
        if (back as i16) < 0 {
            return Seen::No;
        }
        if back >= SEQ_WINDOW {
            return Seen::TooOld;
        }
        if self.bits & (1u64 << back) != 0 { Seen::Yes } else { Seen::No }
    }

    pub fn advance(&mut self, seq: u16) {
        let Some(top) = self.top else {
            self.top = Some(seq);
            self.bits = 0;
            return;
        };
        let ahead = seq.wrapping_sub(top);
        if (ahead as i16) > 0 {
            self.bits = if ahead >= SEQ_WINDOW { 0 } else { self.bits << ahead };
            self.top = Some(seq);
        }
    }

    pub fn mark(&mut self, seq: u16) {
        self.advance(seq);
        let back = self.top.unwrap_or(seq).wrapping_sub(seq);
        if back < SEQ_WINDOW {
            self.bits |= 1u64 << back;
        }
    }

    fn seqs(&self) -> impl Iterator<Item = u16> + '_ {
        let top = self.top.unwrap_or(0);
        let mut bits = self.bits;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let k = bits.trailing_zeros() as u16;
            bits &= bits - 1;
            Some(top.wrapping_sub(k))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    win: SeqWin,
    ts: [u32; SEQ_WINDOW as usize],
}

impl SeqWin {
    fn after_count(&self, seq: u16) -> u16 {
        let Some(top) = self.top else { return 0 };
        let back = top.wrapping_sub(seq);
        if (back as i16) <= 0 {
            return 0;
        }
        let mask = if back >= SEQ_WINDOW { u64::MAX } else { (1u64 << back) - 1 };
        (self.bits & mask).count_ones() as u16
    }
}

impl Default for Sent {
    fn default() -> Sent {
        Sent { win: SeqWin::default(), ts: [0; SEQ_WINDOW as usize] }
    }
}

impl Sent {
    pub fn mark(&mut self, seq: u16, ts: u32) {
        self.win.mark(seq);
        if self.win.seen(seq) == Seen::Yes {
            self.ts[(seq % SEQ_WINDOW) as usize] = ts;
        }
    }

    pub fn rebuildable(&self, seq: u16, ts: u32) -> bool {
        self.win.seen(seq) == Seen::No && !self.has_ts(ts)
    }

    pub fn has_ts(&self, ts: u32) -> bool {
        self.win.seqs().any(|s| self.ts[(s % SEQ_WINDOW) as usize] == ts)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Ingress {
    pub origin: Origin,
    dropped: bool,
    dropped_hi: Option<u32>,
    sent: Sent,
    recovered: Sent,
    padded: SeqWin,
    pad_total: u16,
}

impl Ingress {
    pub fn padding(&mut self, raw: u16) {
        if self.padded.seen(raw) != Seen::Yes {
            self.padded.mark(raw);
            self.pad_total = self.pad_total.wrapping_add(1);
        }
    }

    pub fn fold(&mut self, raw: u16) -> u16 {
        self.padded.advance(raw);
        let seq = raw.wrapping_sub(self.pad_total).wrapping_add(self.padded.after_count(raw));
        self.sent.win.advance(seq);
        self.recovered.win.advance(seq);
        seq
    }

    pub fn on_drop(&mut self, raw: u16, ts: u32) {
        self.dropped = true;
        self.dropped_hi = Some(match self.dropped_hi {
            Some(h) if not_before(h, ts) => h,
            _ => ts,
        });
        self.fold(raw);
    }

    pub fn pass(&mut self, dest: Dest, ts: u32) -> Cut {
        if self.dropped || self.origin.dest() != Some(dest) {
            let start = match self.dropped_hi {
                Some(h) if not_before(h, ts) => h.wrapping_add(1),
                _ => ts,
            };
            self.origin = Origin::Set { dest, start, done: false };
            self.dropped_hi = None;
        }
        self.dropped = false;
        let Origin::Set { dest, start, done } = self.origin else { return Cut::Keep };
        if done {
            return Cut::Keep;
        }
        let d = ts.wrapping_sub(start) as i32;
        if d < 0 {
            Cut::All
        } else if d as u32 >= TS_WINDOW {
            self.origin = Origin::Set { dest, start, done: true };
            Cut::Keep
        } else {
            Cut::Before(start)
        }
    }

    pub fn lane(&self, seq: u16, ts: u32) -> Lane {
        match self.recovered.win.seen(seq) {
            Seen::Yes | Seen::TooOld => Lane::RedOnly,
            Seen::No if self.recovered.has_ts(ts) => Lane::RedOnly,
            Seen::No => Lane::All,
        }
    }

    pub fn recover(&mut self, red: Red, payload: &[u8], seq: u16, ts: u32) -> Recovered {
        let mut all = [Block::default(); MAX_BLOCKS];
        let mut n = 0;
        for b in red.blocks(payload) {
            all[n] = b;
            n += 1;
        }
        let mut back = Recovered::default();
        let mut next_ts = ts;
        let mut want_seq = seq.wrapping_sub(1);
        for b in all[..n].iter().rev() {
            if back.full() || b.len == 0 {
                break;
            }
            let bts = ts.wrapping_sub(b.ts_off as u32);
            if !red.cut.keeps(bts) {
                break;
            }
            let Some(samples) = toc_samples(b.bytes(payload)) else { break };
            if bts.wrapping_add(samples) != next_ts {
                break;
            }
            if !self.sent.rebuildable(want_seq, bts) {
                break;
            }
            back.push(Recover { seq: want_seq, ts: bts, block: *b, covers: samples });
            next_ts = bts;
            want_seq = want_seq.wrapping_sub(1);
        }
        back.items[..back.n as usize].reverse();
        for r in back.as_slice() {
            self.recovered.mark(r.seq, r.ts);
            self.sent.mark(r.seq, r.ts);
        }
        back
    }

    pub fn sent(&mut self, seq: u16, ts: u32) {
        self.sent.mark(seq, ts);
    }
}

pub fn sends_red(takes_red: bool, kept_any: bool, bare: common::policy::MediaAudioredbare) -> bool {
    takes_red && (kept_any || bare == common::policy::MediaAudioredbare::Red)
}

pub fn floor_keeps(floor: Option<u32>, out_block_ts: u32) -> bool {
    floor.is_none_or(|f| not_before(out_block_ts, f))
}

pub fn write_red(out: &mut Vec<u8>, payload: &[u8], blocks: impl Iterator<Item = Block> + Clone, primary_at: usize, opus_pt: u8) {
    for b in blocks.clone() {
        out.push(0x80 | (opus_pt & 0x7f));
        out.push((b.ts_off >> 6) as u8);
        out.push((((b.ts_off & 0x3f) as u8) << 2) | ((b.len >> 8) as u8 & 0x03));
        out.push(b.len as u8);
    }
    out.push(opus_pt & 0x7f);
    for b in blocks {
        out.extend_from_slice(b.bytes(payload));
    }
    out.extend_from_slice(&payload[primary_at..]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red_payload(blocks: &[(u16, &[u8])], primary: &[u8], pt: u8) -> Vec<u8> {
        let mut v = Vec::new();
        for (off, d) in blocks {
            v.push(0x80 | pt);
            v.push((off >> 6) as u8);
            v.push((((off & 0x3f) as u8) << 2) | ((d.len() >> 8) as u8 & 3));
            v.push(d.len() as u8);
        }
        v.push(pt);
        for (_, d) in blocks {
            v.extend_from_slice(d);
        }
        v.extend_from_slice(primary);
        v
    }

    const F20: &[u8] = &[0xf8, 1, 2, 3];

    #[test]
    fn parse_one_and_two_blocks() {
        let p = red_payload(&[(960, F20)], F20, 111);
        let r = parse(&p, 111).unwrap();
        assert_eq!(r.blocks(&p).collect::<Vec<_>>(), vec![Block { ts_off: 960, at: 5, len: 4 }]);
        assert_eq!(&p[r.primary_at as usize..], F20);
        let p = red_payload(&[(1920, F20), (960, F20)], F20, 111);
        let r = parse(&p, 111).unwrap();
        assert_eq!(r.blocks(&p).map(|b| (b.ts_off, b.at)).collect::<Vec<_>>(), vec![(1920, 9), (960, 13)]);
        let p = red_payload(&[], F20, 111);
        let r = parse(&p, 111).unwrap();
        assert_eq!(r.blocks(&p).count(), 0);
        assert_eq!(r.primary_at, 1);
    }

    #[test]
    fn parse_rejects_bad_headers() {
        let mut p = red_payload(&[(960, F20)], F20, 111);
        p.truncate(7);
        assert!(parse(&p, 111).is_none());
        assert!(parse(&red_payload(&[(960, F20)], F20, 109), 111).is_none());
        assert!(parse(&[0xf8, 0xff, 0xfe], 111).is_none());
        let many: Vec<(u16, &[u8])> = (0..32).map(|i| (i as u16 * 10 + 10, F20)).collect();
        assert!(parse(&red_payload(&many, F20, 111), 111).is_none());
        let ok: Vec<(u16, &[u8])> = (0..31).map(|i| (i as u16 * 10 + 10, F20)).collect();
        assert!(parse(&red_payload(&ok, F20, 111), 111).is_some());
    }

    #[test]
    fn cut_three_ways_and_done_latch() {
        let mut g = Ingress::default();
        assert_eq!(g.pass(Dest::Episode(0, 5), 10_000), Cut::Before(10_000));
        assert_eq!(g.pass(Dest::Episode(0, 5), 9_040), Cut::All, "S-sym-IMPL-FWD-AUDIO-RED-1③ a packet before the start drops every redundant block");
        assert_eq!(g.pass(Dest::Episode(0, 5), 10_960), Cut::Before(10_000));
        assert_eq!(g.pass(Dest::Episode(0, 5), 10_000 + TS_WINDOW), Cut::Keep);
        assert_eq!(g.pass(Dest::Episode(0, 5), 9_000), Cut::Keep, "S-sym-IMPL-FWD-AUDIO-RED-1③ past start + 2^14 the cut is latched done");
        assert_eq!(g.pass(Dest::Episode(0, 6), 50_000), Cut::Before(50_000));
        g.on_drop(0, 0);
        assert_eq!(g.pass(Dest::Episode(0, 6), 60_000), Cut::Before(60_000));
        assert_eq!(g.pass(Dest::Full(0), 61_000), Cut::Before(61_000));
    }

    #[test]
    fn cut_wraps() {
        let mut g = Ingress::default();
        let s = 0xFFFF_FF00u32;
        assert_eq!(g.pass(Dest::Full(0), s), Cut::Before(s));
        let c = g.pass(Dest::Full(0), s.wrapping_add(960));
        assert!(c.keeps(s.wrapping_add(960).wrapping_sub(960)));
        assert!(!c.keeps(s.wrapping_sub(960)));
    }

    #[test]
    fn recover_runs_backwards_in_time() {
        let p = red_payload(&[(1920, F20), (960, F20)], F20, 111);
        let r = parse(&p, 111).unwrap();
        let mut g = Ingress::default();
        g.sent(47, 100_000 - 3 * 960);
        let got = g.recover(r, &p, 50, 100_000);
        assert_eq!(got.as_slice().iter().map(|x| (x.seq, x.ts)).collect::<Vec<_>>(), vec![(48, 100_000 - 1920), (49, 100_000 - 960)]);
        assert_eq!(g.lane(49, 1), Lane::RedOnly);
        assert_eq!(g.lane(48, 1), Lane::RedOnly);
        assert_eq!(g.lane(47, 1), Lane::All);
        assert_eq!(g.lane(50, 1), Lane::All);
    }

    #[test]
    fn recover_stops_on_time_gap_and_sent() {
        let p = red_payload(&[(5000, F20)], F20, 111);
        let r = parse(&p, 111).unwrap();
        let mut g = Ingress::default();
        assert!(g.recover(r, &p, 50, 100_000).as_slice().is_empty());
        let p = red_payload(&[(960, F20)], F20, 111);
        let r = parse(&p, 111).unwrap();
        let mut g = Ingress::default();
        g.sent(49, 100_000 - 960);
        assert!(g.recover(r, &p, 50, 100_000).as_slice().is_empty(), "S-sym-IMPL-FWD-AUDIO-RED-2⑤ the seq was sent");
        let mut g = Ingress::default();
        g.sent(49, 5);
        assert!(g.recover(r, &p, 50, 100_000).as_slice().is_empty(), "S-sym-IMPL-FWD-AUDIO-RED-5 the label seq already went down with another frame — never a second packet under it");
        let mut g = Ingress::default();
        g.sent(48, 100_000 - 960);
        assert!(g.recover(r, &p, 50, 100_000).as_slice().is_empty(), "S-sym-IMPL-FWD-AUDIO-RED-2⑤ the frame (block ts) was sent under another seq — a probe took the seq between");
        let mut g = Ingress::default();
        g.sent(49 + SEQ_WINDOW, 200_000);
        assert!(g.recover(r, &p, 50, 100_000).as_slice().is_empty(), "S-sym-IMPL-FWD-AUDIO-RED-2⑤ a label older than the sent window is unknown — not rebuilt");
        let mut g = Ingress::default();
        assert!(g.recover(Red { cut: Cut::Before(100_000), ..r }, &p, 50, 100_000).as_slice().is_empty());
        let p = red_payload(&[(960, &[])], F20, 111);
        let r = parse(&p, 111).unwrap();
        assert!(Ingress::default().recover(r, &p, 50, 100_000).as_slice().is_empty());
        let p = red_payload(&[(960, &[0x03])], F20, 111);
        let r = parse(&p, 111).unwrap();
        assert!(Ingress::default().recover(r, &p, 50, 100_000).as_slice().is_empty());
    }

    #[test]
    fn recover_survives_reorder() {
        let p = |i: u32, prev: u8, cur: u8| (red_payload(&[(960, &[0xf8, prev])], &[0xf8, cur], 111), 100_000 + i * 960);
        let mut g = Ingress::default();
        let (b10, t10) = p(10, 9, 10);
        g.recover(parse(&b10, 111).unwrap(), &b10, 10, t10);
        g.sent(10, t10);
        let (b13, t13) = p(13, 12, 13);
        let got = g.recover(parse(&b13, 111).unwrap(), &b13, 13, t13);
        g.sent(13, t13);
        assert_eq!(got.as_slice().iter().map(|x| x.seq).collect::<Vec<_>>(), vec![12]);
        let (b12, t12) = p(12, 11, 12);
        assert_eq!(g.lane(12, 1), Lane::RedOnly);
        let got = g.recover(parse(&b12, 111).unwrap(), &b12, 12, t12);
        assert_eq!(got.as_slice().iter().map(|x| (x.seq, x.ts)).collect::<Vec<_>>(), vec![(11, t12 - 960)], "S-sym-IMPL-FWD-AUDIO-RED-2⑥ 11 lost · 13 before 12 — the late 12 still rebuilds 11 (sent window, not the highest ts)");
    }

    #[test]
    fn done_latch_holds_past_two_to_the_32() {
        let mut g = Ingress::default();
        let s = 7_000u32;
        assert_eq!(g.pass(Dest::Full(0), s), Cut::Before(s));
        assert_eq!(g.pass(Dest::Full(0), s.wrapping_add(TS_WINDOW)), Cut::Keep);
        let mut ts = s.wrapping_add(TS_WINDOW);
        for _ in 0..(1u64 << 32) / (1 << 20) + 2 {
            ts = ts.wrapping_add(1 << 20);
            assert_eq!(g.pass(Dest::Full(0), ts), Cut::Keep, "S-sym-IMPL-FWD-AUDIO-RED-1③ once done, a ts lapping back near the start never reopens the cut");
        }
    }

    #[test]
    fn recover_across_ts_wrap() {
        let t = 0x0000_0100u32;
        let p = red_payload(&[(960, F20)], F20, 111);
        let r = parse(&p, 111).unwrap();
        let mut g = Ingress::default();
        g.sent(48, t.wrapping_sub(1920));
        let got = g.recover(r, &p, 50, t);
        assert_eq!(got.as_slice().iter().map(|x| (x.seq, x.ts)).collect::<Vec<_>>(), vec![(49, t.wrapping_sub(960))], "the block ts wraps below zero · continuity and the sent window still hold");
        assert!(Cut::Before(0xFFFF_FC00).keeps(t.wrapping_sub(960)), "a start just below the wrap keeps a block across it");
        assert!(!Cut::Before(0xFFFF_FF00).keeps(t.wrapping_sub(960)));
    }

    #[test]
    fn windows_slide_with_every_incoming_seq() {
        let mut g = Ingress::default();
        g.recovered.mark(1002, 7);
        for k in 1..=40_000u32 {
            g.fold(1002u16.wrapping_add(k as u16));
        }
        let now = 1002u16.wrapping_add(40_000);
        assert_eq!(g.lane(now, 1), Lane::All, "S-sym-IMPL-FWD-AUDIO-RED-9 half a seq lap after the last recovery a fresh packet still goes to every row (the window slides with incoming seq, not with the last recovered seq)");
        assert_eq!(g.lane(now.wrapping_sub(SEQ_WINDOW), 1), Lane::RedOnly, "a packet older than the window behind the newest incoming seq goes to RED rows only");
        let mut g = Ingress::default();
        g.sent(5, 100);
        for k in 6..40_006u32 {
            g.on_drop(k as u16, k);
        }
        assert!(g.sent.rebuildable(40_006u16.wrapping_sub(1), 999), "S-sym-IMPL-FWD-AUDIO-RED-9 after a long gate-closed run the sent window has moved on — a fresh label is rebuildable");
    }

    #[test]
    fn gate_dropped_frames_stay_cut_when_an_older_packet_anchors_the_start() {
        let mut g = Ingress::default();
        g.on_drop(0, 0);
        g.on_drop(2, 1920);
        let c = g.pass(Dest::Episode(0, 1), 960);
        assert_eq!(c, Cut::All, "S-sym-IMPL-FWD-AUDIO-RED-10 a pre-grant packet arriving late after the grant is before the start (latest gate-dropped ts + 1) — its blocks are all cut");
        let c = g.pass(Dest::Episode(0, 1), 2880);
        assert!(!c.keeps(1920), "S-sym-IMPL-FWD-AUDIO-RED-10 the frame the gate dropped is not rebuilt from the next packet's block");
        assert!(c.keeps(2880));
        let mut g = Ingress::default();
        g.on_drop(0, 0);
        assert_eq!(g.pass(Dest::Episode(0, 1), 960), Cut::Before(960), "the usual order — the start is the first passing packet");
    }

    #[test]
    fn same_episode_number_in_another_slot_reanchors() {
        let mut g = Ingress::default();
        assert_eq!(g.pass(Dest::Episode(7, 3), 10_000), Cut::Before(10_000));
        assert_eq!(g.pass(Dest::Episode(7, 3), 10_000 + TS_WINDOW), Cut::Keep);
        assert_eq!(g.pass(Dest::Episode(8, 3), 30_000), Cut::Before(30_000), "S-sym-IMPL-FWD-AUDIO-RED-11 another slot with the same episode number is another destination");
        assert_eq!(g.pass(Dest::Full(1), 40_000), Cut::Before(40_000));
        assert_eq!(g.pass(Dest::Full(2), 50_000), Cut::Before(50_000), "another publish room is another destination");
    }

    #[test]
    fn padding_seqs_fold_out_of_the_track() {
        let mut g = Ingress::default();
        assert_eq!(g.fold(800), 800);
        g.padding(801);
        g.padding(803);
        assert_eq!(g.fold(804), 802, "S-sym-IMPL-FWD-AUDIO-RED-12 every seq after a terminated padding packet is pulled back by one — no hole on any row");
        assert_eq!(g.fold(802), 801, "a late packet between two paddings folds by the paddings before it only");
        assert_eq!(g.fold(805), 803);
    }

    #[test]
    fn late_original_of_a_recovered_frame_goes_to_red_rows_even_under_another_seq() {
        let mut g = Ingress::default();
        g.recovered.mark(50, 4_000);
        assert_eq!(g.lane(49, 4_000), Lane::RedOnly, "S-sym-IMPL-FWD-AUDIO-RED-2② the late original of a rebuilt frame is RED-only by its ts even when its seq differs from the label");
        assert_eq!(g.lane(49, 3_040), Lane::All);
    }

    #[test]
    fn lane_window() {
        let mut g = Ingress::default();
        g.recovered.mark(1000, 7);
        assert_eq!(g.lane(1000 - SEQ_WINDOW, 1), Lane::RedOnly, "S-sym-IMPL-FWD-AUDIO-RED-2③ older than the recovered window goes to RED rows only");
        assert_eq!(g.lane(1000 - SEQ_WINDOW + 1, 1), Lane::All);
        g.recovered.mark(1000 + 70, 8);
        assert_eq!(g.lane(1000, 1), Lane::RedOnly);
        assert_eq!(g.lane(1070, 1), Lane::RedOnly);
        assert_eq!(g.lane(1069, 1), Lane::All);
    }

    #[test]
    fn unpadded_strips_rtp_padding() {
        assert_eq!(unpadded(0x80, &[1, 2, 3]), &[1, 2, 3]);
        assert_eq!(unpadded(0xa0, &[1, 2, 0, 2]), &[1, 2], "S-sym-IMPL-FWD-AUDIO-RED-1④ RTP padding is not part of the RED body");
        assert!(unpadded(0xa0, &[0, 0, 3]).is_empty(), "a padding-only packet has no body");
        assert_eq!(unpadded(0xa0, &[1, 0]), &[1, 0], "a zero padding count is left alone");
    }

    #[test]
    fn write_red_rewrites_block_pt() {
        let p = red_payload(&[(960, F20)], &[0xf8, 9], 111);
        let r = parse(&p, 111).unwrap();
        let mut out = Vec::new();
        write_red(&mut out, &p, r.blocks(&p), r.primary_at as usize, 109);
        assert_eq!(out, red_payload(&[(960, F20)], &[0xf8, 9], 109));
    }
}
