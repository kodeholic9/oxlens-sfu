// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:IMPL-FWD-AUDIO-RED · 연:RULE-LINK-EGRESS-REWRITE · 정:IMPL-FLR-MEDIA-BIND · model: claude-opus-5-5
//! 음성 RED(RFC 2198) — 헤더 읽기 · 출처 시작 ts 자르기(트랙의 시작 상태 형) · 복구 패킷 고르기(뒤에서부터 시간 이어짐) · 받을 줄 형 · 줄마다 본문 짓기. 시계 · 소켓 없음.

pub const MAX_BLOCKS: usize = 32;
pub const TS_WINDOW: u32 = 1 << 14;
pub const RECOVER_MAX: usize = 2;
pub const RECOVERED_WINDOW: u16 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub ts_off: u16,
    pub at: usize,
    pub len: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Red {
    pub blocks: Vec<Block>,
    pub primary_at: usize,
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
    let mut i = 0;
    let mut hdrs: Vec<(u16, usize)> = Vec::new();
    loop {
        let b = *p.get(i)?;
        if b & 0x80 == 0 {
            if b & 0x7f != opus_pt {
                return None;
            }
            i += 1;
            break;
        }
        if hdrs.len() + 1 >= MAX_BLOCKS {
            return None;
        }
        let h = p.get(i..i + 4)?;
        if h[0] & 0x7f != opus_pt {
            return None;
        }
        let off = ((h[1] as u16) << 6) | (h[2] as u16 >> 2);
        let len = (((h[2] & 0x03) as usize) << 8) | h[3] as usize;
        hdrs.push((off, len));
        i += 4;
    }
    let mut at = i;
    let mut blocks = Vec::with_capacity(hdrs.len());
    for (ts_off, len) in hdrs {
        if at + len > p.len() {
            return None;
        }
        blocks.push(Block { ts_off, at, len });
        at += len;
    }
    Some(Red { blocks, primary_at: at })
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

fn after(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) > 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dest {
    Full,
    Episode(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Unset,
    Full { start: u32, done: bool },
    Episode { id: u64, start: u32, done: bool },
}

impl Origin {
    fn dest(self) -> Option<Dest> {
        match self {
            Origin::Unset => None,
            Origin::Full { .. } => Some(Dest::Full),
            Origin::Episode { id, .. } => Some(Dest::Episode(id)),
        }
    }

    fn anchored(dest: Dest, start: u32) -> Origin {
        match dest {
            Dest::Full => Origin::Full { start, done: false },
            Dest::Episode(id) => Origin::Episode { id, start, done: false },
        }
    }

    fn parts(self) -> Option<(u32, bool)> {
        match self {
            Origin::Unset => None,
            Origin::Full { start, done } | Origin::Episode { start, done, .. } => Some((start, done)),
        }
    }

    fn finish(self) -> Origin {
        match self {
            Origin::Full { start, .. } => Origin::Full { start, done: true },
            Origin::Episode { id, start, .. } => Origin::Episode { id, start, done: true },
            Origin::Unset => Origin::Unset,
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
            Cut::Before(start) => (block_ts.wrapping_sub(start) as i32) >= 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recover {
    pub seq: u16,
    pub ts: u32,
    pub block: Block,
    pub covers: u32,
}

#[derive(Debug, Clone)]
pub struct Ingress {
    pub origin: Origin,
    dropped: bool,
    max_ts: Option<u32>,
    rec_top: Option<u16>,
    rec_bits: u64,
}

impl Default for Ingress {
    fn default() -> Ingress {
        Ingress { origin: Origin::Unset, dropped: false, max_ts: None, rec_top: None, rec_bits: 0 }
    }
}

impl Ingress {
    pub fn on_drop(&mut self) {
        self.dropped = true;
    }

    pub fn pass(&mut self, dest: Dest, ts: u32) -> Cut {
        if self.dropped || self.origin.dest() != Some(dest) {
            self.origin = Origin::anchored(dest, ts);
        }
        self.dropped = false;
        let Some((start, done)) = self.origin.parts() else { return Cut::Keep };
        if done {
            return Cut::Keep;
        }
        let d = ts.wrapping_sub(start) as i32;
        if d < 0 {
            Cut::All
        } else if d as u32 >= TS_WINDOW {
            self.origin = self.origin.finish();
            Cut::Keep
        } else {
            Cut::Before(start)
        }
    }

    pub fn lane(&self, seq: u16) -> Lane {
        let Some(top) = self.rec_top else { return Lane::All };
        let back = top.wrapping_sub(seq);
        if (back as i16) < 0 {
            return Lane::All;
        }
        if back >= RECOVERED_WINDOW {
            return Lane::RedOnly;
        }
        if self.rec_bits & (1u64 << back) != 0 { Lane::RedOnly } else { Lane::All }
    }

    fn mark(&mut self, seq: u16) {
        match self.rec_top {
            None => {
                self.rec_top = Some(seq);
                self.rec_bits = 1;
            }
            Some(top) => {
                let ahead = seq.wrapping_sub(top);
                if (ahead as i16) > 0 {
                    self.rec_bits = if ahead >= RECOVERED_WINDOW { 0 } else { self.rec_bits << ahead };
                    self.rec_bits |= 1;
                    self.rec_top = Some(seq);
                } else {
                    let back = top.wrapping_sub(seq);
                    if back < RECOVERED_WINDOW {
                        self.rec_bits |= 1u64 << back;
                    }
                }
            }
        }
    }

    pub fn recover(&mut self, red: &Red, payload: &[u8], seq: u16, ts: u32, cut: Cut) -> Vec<Recover> {
        let mut out = Vec::new();
        let mut next_ts = ts;
        let mut want_seq = seq.wrapping_sub(1);
        for b in red.blocks.iter().rev() {
            if out.len() >= RECOVER_MAX || b.len == 0 {
                break;
            }
            let bts = ts.wrapping_sub(b.ts_off as u32);
            if !cut.keeps(bts) {
                break;
            }
            let Some(samples) = toc_samples(&payload[b.at..b.at + b.len]) else { break };
            if bts.wrapping_add(samples) != next_ts {
                break;
            }
            if self.max_ts.is_some_and(|m| !after(bts, m)) {
                break;
            }
            out.push(Recover { seq: want_seq, ts: bts, block: *b, covers: samples });
            next_ts = bts;
            want_seq = want_seq.wrapping_sub(1);
        }
        out.reverse();
        for r in &out {
            self.mark(r.seq);
        }
        out
    }

    pub fn emitted(&mut self, ts: u32) {
        if self.max_ts.is_none_or(|m| after(ts, m)) {
            self.max_ts = Some(ts);
        }
    }
}

pub fn kept(red: &Red, ts: u32, cut: Cut) -> Red {
    Red { blocks: red.blocks.iter().copied().filter(|b| cut.keeps(ts.wrapping_sub(b.ts_off as u32))).collect(), primary_at: red.primary_at }
}

pub fn floor_keeps(floor: Option<u32>, out_block_ts: u32) -> bool {
    floor.is_none_or(|f| after(out_block_ts, f))
}

pub fn write_red<'a>(out: &mut Vec<u8>, payload: &[u8], blocks: impl Iterator<Item = &'a Block> + Clone, primary_at: usize, opus_pt: u8) {
    for b in blocks.clone() {
        out.push(0x80 | (opus_pt & 0x7f));
        out.push((b.ts_off >> 6) as u8);
        out.push((((b.ts_off & 0x3f) as u8) << 2) | ((b.len >> 8) as u8 & 0x03));
        out.push(b.len as u8);
    }
    out.push(opus_pt & 0x7f);
    for b in blocks {
        out.extend_from_slice(&payload[b.at..b.at + b.len]);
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
        assert_eq!(r.blocks, vec![Block { ts_off: 960, at: 5, len: 4 }]);
        assert_eq!(&p[r.primary_at..], F20);
        let p = red_payload(&[(1920, F20), (960, F20)], F20, 111);
        let r = parse(&p, 111).unwrap();
        assert_eq!(r.blocks.len(), 2);
        assert_eq!(r.blocks[0].ts_off, 1920);
        let p = red_payload(&[], F20, 111);
        let r = parse(&p, 111).unwrap();
        assert!(r.blocks.is_empty());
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
        assert_eq!(g.pass(Dest::Episode(5), 10_000), Cut::Before(10_000));
        assert_eq!(g.pass(Dest::Episode(5), 9_040), Cut::All, "S-sym-IMPL-FWD-AUDIO-RED-1③ a packet before the start drops every redundant block");
        assert_eq!(g.pass(Dest::Episode(5), 10_960), Cut::Before(10_000));
        assert_eq!(g.pass(Dest::Episode(5), 10_000 + TS_WINDOW), Cut::Keep);
        assert_eq!(g.pass(Dest::Episode(5), 9_000), Cut::Keep, "S-sym-IMPL-FWD-AUDIO-RED-1③ past start + 2^14 the cut is latched done");
        assert_eq!(g.pass(Dest::Episode(6), 50_000), Cut::Before(50_000));
        g.on_drop();
        assert_eq!(g.pass(Dest::Episode(6), 60_000), Cut::Before(60_000));
        assert_eq!(g.pass(Dest::Full, 61_000), Cut::Before(61_000));
    }

    #[test]
    fn cut_wraps() {
        let mut g = Ingress::default();
        let s = 0xFFFF_FF00u32;
        assert_eq!(g.pass(Dest::Full, s), Cut::Before(s));
        let c = g.pass(Dest::Full, s.wrapping_add(960));
        assert!(c.keeps(s.wrapping_add(960).wrapping_sub(960)));
        assert!(!c.keeps(s.wrapping_sub(960)));
    }

    #[test]
    fn recover_runs_backwards_in_time() {
        let p = red_payload(&[(1920, F20), (960, F20)], F20, 111);
        let r = parse(&p, 111).unwrap();
        let mut g = Ingress::default();
        g.emitted(100_000 - 3 * 960);
        let got = g.recover(&r, &p, 50, 100_000, Cut::Keep);
        assert_eq!(got.iter().map(|x| (x.seq, x.ts)).collect::<Vec<_>>(), vec![(48, 100_000 - 1920), (49, 100_000 - 960)]);
        assert_eq!(g.lane(49), Lane::RedOnly);
        assert_eq!(g.lane(48), Lane::RedOnly);
        assert_eq!(g.lane(47), Lane::All);
        assert_eq!(g.lane(50), Lane::All);
    }

    #[test]
    fn recover_stops_on_time_gap_and_emitted() {
        let p = red_payload(&[(5000, F20)], F20, 111);
        let r = parse(&p, 111).unwrap();
        let mut g = Ingress::default();
        assert!(g.recover(&r, &p, 50, 100_000, Cut::Keep).is_empty());
        let p = red_payload(&[(960, F20)], F20, 111);
        let r = parse(&p, 111).unwrap();
        let mut g = Ingress::default();
        g.emitted(100_000 - 960);
        assert!(g.recover(&r, &p, 50, 100_000, Cut::Keep).is_empty());
        let mut g = Ingress::default();
        assert!(g.recover(&r, &p, 50, 100_000, Cut::Before(100_000)).is_empty());
        let p = red_payload(&[(960, &[])], F20, 111);
        let r = parse(&p, 111).unwrap();
        assert!(Ingress::default().recover(&r, &p, 50, 100_000, Cut::Keep).is_empty());
        let p = red_payload(&[(960, &[0x03])], F20, 111);
        let r = parse(&p, 111).unwrap();
        assert!(Ingress::default().recover(&r, &p, 50, 100_000, Cut::Keep).is_empty());
    }

    #[test]
    fn lane_window() {
        let mut g = Ingress::default();
        g.mark(1000);
        assert_eq!(g.lane(1000 - RECOVERED_WINDOW), Lane::RedOnly, "S-sym-IMPL-FWD-AUDIO-RED-2③ older than the recovered window goes to RED rows only");
        assert_eq!(g.lane(1000 - RECOVERED_WINDOW + 1), Lane::All);
        g.mark(1000 + 70);
        assert_eq!(g.lane(1000), Lane::RedOnly);
        assert_eq!(g.lane(1070), Lane::RedOnly);
        assert_eq!(g.lane(1069), Lane::All);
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
        write_red(&mut out, &p, r.blocks.iter(), r.primary_at, 109);
        assert_eq!(out, red_payload(&[(960, F20)], &[0xf8, 9], 109));
    }
}
