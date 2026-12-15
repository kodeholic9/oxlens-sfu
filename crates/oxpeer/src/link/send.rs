// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:RULE-LINK-EGRESS-REWRITE · SDK:RULE-PLAT-SERVER · 연:RULE-LINK-SDP-SUB-MLINE · model: claude-opus-5-5
//! 보내는 쪽(20261107c 에이전트 단계) — 앱이 넣은 인코딩된 프레임을 RTP 로 쪼개고(코덱 꼴 → RTP 꼴 · 조립의 거꾸로) 확장을 싣고 기록한다.
//! 확장은 서버 선언 번호(연:RULE-LINK-EGRESS-REWRITE ② — 발행 확장 ID 는 클라 번호로 나가고 `PUBLISH_TRACKS` 의 `*_extmap_id` 로 신고) — mid(첫 패킷들) · 오디오 음량(SDK:RULE-PLAT-SERVER 음량 표시).
//! 영상만 보낸 기록을 쥐고 NACK 에 RTX(RFC 4588)로 답한다(오디오 NACK 미채택 — 연:RULE-LINK-SDP-SUB-MLINE). SR(RFC 3550 §6.4.1)은 보낸 수 · 바이트와 지금 시각의 NTP · RTP 짝.
//! 시각은 부르는 쪽이 준다(1층이 시계 없이 돈다).
//! RTP 시각(`Stamp`) — 줄(송신 시계 = 보낸 때 · 앱이 준 원본 스트림 하나 `RtpTime` — 에코 · 중계처럼 받은 프레임을 다시 낼 때) 안에서는 그 줄 시각에 오프셋 하나를 더한다(서버 RTP 재작성 단일 오프셋과 같은 꼴 · 연:RULE-LINK-EGRESS-REWRITE).
//! 줄이 바뀌면(첫 프레임 · 원본 SSRC 바뀜 · 송신 시계 ↔ 원본) 오프셋을 다시 잡는다 — 첫 프레임은 송신 시계의 지금 값 · 그 뒤는 앞 시각 + max(앞 프레임 길이 · 지난 시간 · 1 표본). 원본 시계는 트랙 코덱 시계와 같아야 한다.

use std::collections::VecDeque;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use super::depack::Codec;

pub(crate) const MTU: usize = 1_150;
const MID_PACKETS: u32 = 5;
const HISTORY_MS: u128 = 1_000;
const HISTORY_MAX: usize = 1_024;
const NTP_UNIX: u64 = 2_208_988_800;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ExtIds {
    pub mid: u8,
    pub audio_level: u8,
    pub rid: u8,
    pub rrid: u8,
    pub twcc: u8,
}

#[derive(Clone, Debug)]
pub struct OutFrame {
    pub data: bytes::Bytes,
    pub duration: std::time::Duration,
    pub keyframe: bool,
    pub audio_level: Option<u8>,
    pub rtp_time: Option<RtpTime>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RtpTime {
    pub ssrc: u32,
    pub timestamp: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Clock,
    Origin(u32),
}

#[derive(Debug, Default)]
pub(crate) struct Stamp {
    line: Option<Line>,
    off: u32,
    last: Option<(u32, Instant, u32)>,
}

impl Stamp {
    pub(crate) fn at(&mut self, clock_ts: u32, due: Instant, covers: u32, origin: Option<RtpTime>, clock: u32) -> u32 {
        let (line, raw) = match origin {
            None => (Line::Clock, clock_ts),
            Some(o) => (Line::Origin(o.ssrc), o.timestamp),
        };
        if self.line != Some(line) {
            let anchor = match self.last {
                None => clock_ts,
                Some((ts, at, c)) => ts.wrapping_add(c.max(ticks(due.saturating_duration_since(at), clock)).max(1)),
            };
            self.off = anchor.wrapping_sub(raw);
            self.line = Some(line);
        }
        let ts = raw.wrapping_add(self.off);
        self.last = Some((ts, due, covers));
        ts
    }
}

pub(crate) fn ticks(d: std::time::Duration, clock: u32) -> u32 {
    (d.as_secs_f64() * f64::from(clock)).round() as u32
}

pub(crate) const VOICE_LEVEL: u8 = 30;

pub(crate) fn packetize(codec: Codec, f: &[u8]) -> Vec<Vec<u8>> {
    match codec {
        Codec::Vp8 => f.chunks(MTU).enumerate().map(|(i, c)| [&[if i == 0 { 0x10 } else { 0x00 }][..], c].concat()).collect(),
        Codec::H264 => h264(f),
        Codec::Opus | Codec::Other => vec![f.to_vec()],
    }
}

fn annexb(b: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= b.len() {
        if b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    for (k, &s) in starts.iter().enumerate() {
        let mut e = starts.get(k + 1).map(|n| n - 3).unwrap_or(b.len());
        while e > s && b[e - 1] == 0 {
            e -= 1;
        }
        if e > s {
            out.push(&b[s..e]);
        }
    }
    out
}

fn h264(f: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut stap: Vec<&[u8]> = Vec::new();
    let flush = |stap: &mut Vec<&[u8]>, out: &mut Vec<Vec<u8>>| {
        match stap.len() {
            0 => {}
            1 => out.push(stap[0].to_vec()),
            _ => {
                let nri = stap.iter().map(|n| n[0] & 0x60).max().unwrap_or(0);
                let mut p = vec![nri | 24];
                for n in stap.iter() {
                    p.extend((n.len() as u16).to_be_bytes());
                    p.extend_from_slice(n);
                }
                out.push(p);
            }
        }
        stap.clear();
    };
    for n in annexb(f) {
        let t = n[0] & 0x1f;
        if (t == 7 || t == 8) && n.len() < 200 {
            stap.push(n);
            continue;
        }
        flush(&mut stap, &mut out);
        if n.len() <= MTU {
            out.push(n.to_vec());
            continue;
        }
        let parts: Vec<&[u8]> = n[1..].chunks(MTU - 2).collect();
        for (i, c) in parts.iter().enumerate() {
            let s = if i == 0 { 0x80 } else { 0 };
            let e = if i == parts.len() - 1 { 0x40 } else { 0 };
            out.push([&[(n[0] & 0xe0) | 28, s | e | t][..], c].concat());
        }
    }
    flush(&mut stap, &mut out);
    out
}

#[derive(Debug, Default)]
pub(crate) struct ParamSets {
    sps: std::collections::HashMap<u32, Vec<u8>>,
    pps: std::collections::HashMap<u32, (u32, Vec<u8>)>,
}

struct Bits {
    b: Vec<u8>,
    i: usize,
}

impl Bits {
    fn of(nal: &[u8], skip: usize) -> Bits {
        let mut b = Vec::with_capacity(32);
        let mut zeros = 0;
        for &x in nal.iter().skip(skip).take(48) {
            if zeros >= 2 && x == 3 {
                zeros = 0;
                continue;
            }
            zeros = if x == 0 { zeros + 1 } else { 0 };
            b.push(x);
        }
        Bits { b, i: 0 }
    }

    fn bit(&mut self) -> Option<u32> {
        let v = self.b.get(self.i / 8).map(|x| u32::from((x >> (7 - self.i % 8)) & 1));
        self.i += 1;
        v
    }

    fn ue(&mut self) -> Option<u32> {
        let mut lead = 0;
        while self.bit()? == 0 {
            lead += 1;
            if lead > 31 {
                return None;
            }
        }
        let mut v = 0u32;
        for _ in 0..lead {
            v = (v << 1) | self.bit()?;
        }
        Some((1u32 << lead) - 1 + v)
    }
}

fn sps_id(n: &[u8]) -> Option<u32> {
    Bits::of(n, 4).ue()
}

fn pps_ids(n: &[u8]) -> Option<(u32, u32)> {
    let mut b = Bits::of(n, 1);
    Some((b.ue()?, b.ue()?))
}

fn slice_pps(n: &[u8]) -> Option<u32> {
    let mut b = Bits::of(n, 1);
    b.ue()?;
    b.ue()?;
    b.ue()
}

impl ParamSets {
    pub(crate) fn fill<'a>(&mut self, f: &'a [u8]) -> std::borrow::Cow<'a, [u8]> {
        let nals = annexb(f);
        let mut idr = None;
        for n in &nals {
            match n[0] & 0x1f {
                7 => {
                    if let Some(id) = sps_id(n) {
                        self.sps.insert(id, n.to_vec());
                    }
                }
                8 => {
                    if let Some((id, sps)) = pps_ids(n) {
                        self.pps.insert(id, (sps, n.to_vec()));
                    }
                }
                5 if idr.is_none() => idr = slice_pps(n),
                _ => {}
            }
        }
        let Some(pps_id) = idr else { return std::borrow::Cow::Borrowed(f) };
        let Some((sps_ref, pps)) = self.pps.get(&pps_id) else { return std::borrow::Cow::Borrowed(f) };
        let Some(sps) = self.sps.get(sps_ref) else { return std::borrow::Cow::Borrowed(f) };
        let has = |want: &[u8]| nals.contains(&want);
        if has(sps) && has(pps) {
            return std::borrow::Cow::Borrowed(f);
        }
        let mut out = Vec::with_capacity(f.len() + sps.len() + pps.len() + 8);
        for n in [sps.as_slice(), pps.as_slice()].into_iter().chain(nals.iter().copied().filter(|n| *n != sps.as_slice() && *n != pps.as_slice())) {
            out.extend([0, 0, 0, 1]);
            out.extend_from_slice(n);
        }
        std::borrow::Cow::Owned(out)
    }
}

struct Sent {
    seq: u16,
    ts: u32,
    marker: bool,
    payload: Vec<u8>,
    at: Instant,
}

pub(crate) struct SendTrack {
    pub ssrc: u32,
    pub pt: u8,
    pub rtx: Option<(u32, u8)>,
    pub codec: Codec,
    pub clock: u32,
    pub mid: String,
    pub ext: ExtIds,
    pub rid: Option<String>,
    seq: u16,
    rtx_seq: u16,
    ts_base: u32,
    sent_n: u32,
    pub packets: u32,
    pub octets: u32,
    last: Option<(u32, Instant)>,
    history: VecDeque<Sent>,
    params: ParamSets,
}

impl SendTrack {
    pub(crate) fn new(ssrc: u32, pt: u8, rtx: Option<(u32, u8)>, codec: Codec, video: bool, mid: String, ext: ExtIds) -> SendTrack {
        let mut r = [0u8; 6];
        let _ = getrandom::fill(&mut r);
        SendTrack {
            ssrc,
            pt,
            rtx,
            codec,
            clock: codec.clock(video),
            mid,
            ext,
            rid: None,
            seq: u16::from_be_bytes([r[0], r[1]]),
            rtx_seq: u16::from_be_bytes([r[2], r[3]]),
            ts_base: u32::from(u16::from_be_bytes([r[4], r[5]])) << 8,
            sent_n: 0,
            packets: 0,
            octets: 0,
            last: None,
            history: VecDeque::new(),
            params: ParamSets::default(),
        }
    }

    pub(crate) fn rebind(&mut self, mid: String) {
        self.mid = mid;
        self.sent_n = 0;
    }

    pub(crate) fn reissue(&mut self, ssrc: u32, rtx_ssrc: u32) {
        self.ssrc = ssrc;
        self.rtx = self.rtx.map(|(_, pt)| (rtx_ssrc, pt));
        self.sent_n = 0;
        self.packets = 0;
        self.octets = 0;
        self.last = None;
        self.history.clear();
    }

    pub(crate) fn ts_at(&self, media: std::time::Duration) -> u32 {
        self.ts_base.wrapping_add(ticks(media, self.clock))
    }

    #[allow(clippy::too_many_arguments)]
    fn header(&self, seq: u16, ts: u32, marker: bool, pt: u8, ssrc: u32, level: Option<u8>, with_mid: bool, repair: bool) -> Vec<u8> {
        let mut ext: Vec<u8> = Vec::new();
        if self.ext.twcc != 0 {
            ext.extend([(self.ext.twcc << 4) | 1, 0, 0]);
        }
        if with_mid && self.ext.mid != 0 && !self.mid.is_empty() {
            let m = self.mid.as_bytes();
            ext.push((self.ext.mid << 4) | (m.len() as u8 - 1));
            ext.extend_from_slice(m);
        }
        let rid_id = if repair { self.ext.rrid } else { self.ext.rid };
        if let Some(r) = self.rid.as_ref().filter(|r| !r.is_empty() && rid_id != 0) {
            ext.push((rid_id << 4) | (r.len() as u8 - 1));
            ext.extend_from_slice(r.as_bytes());
        }
        if let Some(l) = level
            && self.ext.audio_level != 0
        {
            ext.push(self.ext.audio_level << 4);
            ext.push(0x80 | (l & 0x7f));
        }
        let mut h = Vec::with_capacity(16 + ext.len());
        h.push(if ext.is_empty() { 0x80 } else { 0x90 });
        h.push(if marker { 0x80 } else { 0 } | (pt & 0x7f));
        h.extend(seq.to_be_bytes());
        h.extend(ts.to_be_bytes());
        h.extend(ssrc.to_be_bytes());
        if !ext.is_empty() {
            while !ext.len().is_multiple_of(4) {
                ext.push(0);
            }
            h.extend([0xBE, 0xDE]);
            h.extend(((ext.len() / 4) as u16).to_be_bytes());
            h.extend(ext);
        }
        h
    }

    pub(crate) fn frame(&mut self, f: &OutFrame, ts: u32, now: Instant, spurt: bool) -> Vec<Vec<u8>> {
        let video = matches!(self.codec, Codec::Vp8 | Codec::H264) || self.clock == 90_000;
        let data = if self.codec == Codec::H264 { self.params.fill(&f.data) } else { std::borrow::Cow::Borrowed(&f.data[..]) };
        let parts = packetize(self.codec, &data);
        let n = parts.len();
        let mut out = Vec::with_capacity(n);
        for (i, p) in parts.into_iter().enumerate() {
            let marker = if video { i == n - 1 } else { spurt && i == 0 };
            let level = if video { None } else { Some(f.audio_level.unwrap_or(VOICE_LEVEL)) };
            let mut pkt = self.header(self.seq, ts, marker, self.pt, self.ssrc, level, self.sent_n < MID_PACKETS, false);
            pkt.extend_from_slice(&p);
            self.packets = self.packets.wrapping_add(1);
            self.octets = self.octets.wrapping_add(p.len() as u32);
            if video && self.rtx.is_some() {
                self.history.push_back(Sent { seq: self.seq, ts, marker, payload: p, at: now });
            }
            self.seq = self.seq.wrapping_add(1);
            self.sent_n += 1;
            out.push(pkt);
        }
        while self.history.len() > HISTORY_MAX || self.history.front().is_some_and(|s| now.duration_since(s.at).as_millis() > HISTORY_MS) {
            self.history.pop_front();
        }
        self.last = Some((ts, now));
        out
    }

    pub(crate) fn retransmit(&mut self, seqs: &[u16]) -> Vec<Vec<u8>> {
        let Some((rssrc, rpt)) = self.rtx else { return Vec::new() };
        let mut out = Vec::new();
        for s in seqs {
            let Some(p) = self.history.iter().find(|x| x.seq == *s) else { continue };
            let (ts, marker, osn, body) = (p.ts, p.marker, p.seq, p.payload.clone());
            let mut pkt = self.header(self.rtx_seq, ts, marker, rpt, rssrc, None, false, true);
            pkt.extend(osn.to_be_bytes());
            pkt.extend(body);
            self.rtx_seq = self.rtx_seq.wrapping_add(1);
            out.push(pkt);
        }
        out
    }

    pub(crate) fn sender_report(&self, now: Instant, wall: SystemTime) -> Option<Vec<u8>> {
        let (ts, at) = self.last?;
        let rtp = ts.wrapping_add((now.duration_since(at).as_secs_f64() * f64::from(self.clock)) as u32);
        let d = wall.duration_since(UNIX_EPOCH).ok()?;
        let ntp = ((d.as_secs() + NTP_UNIX) << 32) | ((u64::from(d.subsec_nanos()) << 32) / 1_000_000_000);
        let mut b = vec![0x80, 200, 0, 6];
        b.extend(self.ssrc.to_be_bytes());
        b.extend(ntp.to_be_bytes());
        b.extend(rtp.to_be_bytes());
        b.extend(self.packets.to_be_bytes());
        b.extend(self.octets.to_be_bytes());
        Some(b)
    }
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Feedback {
    pub nacks: Vec<(u32, Vec<u16>)>,
    pub plis: Vec<u32>,
    pub remb: Option<u64>,
    pub twcc: Vec<Vec<(u16, Option<i64>)>>,
}

pub(crate) fn feedback(b: &[u8]) -> Feedback {
    let mut f = Feedback::default();
    let mut i = 0;
    while i + 4 <= b.len() && b[i] >> 6 == 2 {
        let len = (usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]])) + 1) * 4;
        let Some(p) = b.get(i..i + len) else { break };
        let (fmt, pt) = (p[0] & 0x1f, p[1]);
        let media = p.get(8..12).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]));
        match (pt, fmt) {
            (205, 15) => {
                if let Some(r) = super::bwe::parse_twcc(p) {
                    f.twcc.push(r);
                }
            }
            (205, 1) => {
                let mut seqs = Vec::new();
                let mut k = 12;
                while k + 4 <= p.len() {
                    let pid = u16::from_be_bytes([p[k], p[k + 1]]);
                    let blp = u16::from_be_bytes([p[k + 2], p[k + 3]]);
                    seqs.push(pid);
                    for j in 0..16 {
                        if blp & (1 << j) != 0 {
                            seqs.push(pid.wrapping_add(j + 1));
                        }
                    }
                    k += 4;
                }
                if let Some(m) = media {
                    f.nacks.push((m, seqs));
                }
            }
            (206, 1) | (206, 4) => {
                let m = if fmt == 4 { p.get(12..16).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]])) } else { media };
                if let Some(m) = m {
                    f.plis.push(m);
                }
            }
            (206, 15) if p.get(12..16) == Some(b"REMB") && p.len() >= 20 => {
                let exp = p[17] >> 2;
                let mant = (u64::from(p[17] & 0x03) << 16) | (u64::from(p[18]) << 8) | u64::from(p[19]);
                f.remb = Some(mant << exp);
            }
            _ => {}
        }
        i += len;
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::depack;
    use crate::link::transport::rtp_header;
    use std::time::Duration;

    fn of(data: &[u8], key: bool) -> OutFrame {
        OutFrame { data: bytes::Bytes::copy_from_slice(data), duration: Duration::from_millis(20), keyframe: key, audio_level: None, rtp_time: None }
    }

    #[test]
    fn stamp_clock_line_is_the_send_time() {
        let mut st = Stamp::default();
        let t0 = Instant::now();
        let t = SendTrack::new(0xA1, 96, None, Codec::Vp8, true, "1".into(), ExtIds::default());
        for ms in [0u64, 33, 70, 99, 180, 181] {
            let d = Duration::from_millis(ms);
            assert_eq!(st.at(t.ts_at(d), t0 + d, ticks(Duration::from_millis(33), 90_000), None, 90_000), t.ts_at(d), "K-sym-RULE-PLAT-SERVER-2① 원본 시각이 없으면 옛 길 그대로 — 보낸 때 {ms}ms");
        }
    }

    #[test]
    fn stamp_origin_keeps_the_source_spacing_under_arrival_jitter() {
        let mut st = Stamp::default();
        let t0 = Instant::now();
        let src = 0x1234_5678u32;
        let arrive = [0u64, 30, 101, 102, 103, 140, 233, 234, 266, 300];
        let mut out = Vec::new();
        for (k, ms) in arrive.iter().enumerate() {
            let o = RtpTime { ssrc: 7, timestamp: src.wrapping_add(3_000 * k as u32) };
            out.push(st.at(4_242 + ticks(Duration::from_millis(*ms), 90_000), t0 + Duration::from_millis(*ms), 0, Some(o), 90_000));
        }
        assert_eq!(out[0], 4_242, "첫 프레임은 송신 시계의 지금 값");
        let gaps: Vec<u32> = out.windows(2).map(|w| w[1].wrapping_sub(w[0])).collect();
        assert_eq!(gaps, vec![3_000; arrive.len() - 1], "K-sym-RULE-PLAT-SERVER-2② 도착이 흔들려도 RTP 시각 간격 = 원본 간격");
    }

    #[test]
    fn stamp_origin_wraps_like_the_source() {
        let mut st = Stamp::default();
        let t0 = Instant::now();
        let a = st.at(10, t0, 0, Some(RtpTime { ssrc: 1, timestamp: u32::MAX - 1_000 }), 90_000);
        let b = st.at(99, t0 + Duration::from_millis(5), 0, Some(RtpTime { ssrc: 1, timestamp: 2_000 }), 90_000);
        assert_eq!(b.wrapping_sub(a), 3_001, "K-sym-RULE-PLAT-SERVER-2③ 원본이 2³² 를 넘어 돌아도 차 그대로");
    }

    #[test]
    fn stamp_line_change_continues_forward() {
        let mut st = Stamp::default();
        let t0 = Instant::now();
        let a = st.at(0, t0, 0, Some(RtpTime { ssrc: 1, timestamp: 500_000 }), 90_000);
        let b = st.at(0, t0 + Duration::from_millis(33), 0, Some(RtpTime { ssrc: 1, timestamp: 503_000 }), 90_000);
        let c = st.at(0, t0 + Duration::from_millis(133), 0, Some(RtpTime { ssrc: 2, timestamp: 7 }), 90_000);
        assert_eq!((b.wrapping_sub(a), c.wrapping_sub(b)), (3_000, 9_000), "K-sym-RULE-PLAT-SERVER-2④ 원본 스트림이 바뀌면 앞 시각 + 지난 시간(100ms)으로 잇는다");
        let d = st.at(0, t0 + Duration::from_millis(134), 0, Some(RtpTime { ssrc: 2, timestamp: 3_007 }), 90_000);
        assert_eq!(d.wrapping_sub(c), 3_000, "새 스트림 안에서는 다시 원본 간격");
        let e = st.at(1, t0 + Duration::from_millis(135), ticks(Duration::from_millis(33), 90_000), None, 90_000);
        assert_eq!(e.wrapping_sub(d), 90, "K-sym-RULE-PLAT-SERVER-2④ 원본 → 송신 시계도 뒤로 가지 않고 지난 시간으로 잇는다");
        let f = st.at(1 + 2_970, t0 + Duration::from_millis(168), 0, None, 90_000);
        assert_eq!(f.wrapping_sub(e), 2_970, "송신 시계 줄 안에서는 보낸 때 차");
        let g = st.at(0, t0 + Duration::from_millis(168), 0, Some(RtpTime { ssrc: 2, timestamp: 9 }), 90_000);
        assert_eq!(g.wrapping_sub(f), 1, "K-sym-RULE-PLAT-SERVER-2④ 같은 때에 줄이 바뀌어도 한 표본은 앞으로");
    }

    #[test]
    fn opus_packet_has_mid_then_level_only() {
        let mut t = SendTrack::new(0xA1, 111, None, Codec::Opus, false, "0".into(), ExtIds { mid: 1, audio_level: 4, ..Default::default() });
        let now = Instant::now();
        let mut first = Vec::new();
        for i in 0..7 {
            let p = t.frame(&of(&[0xf8, i], true), 960 * u32::from(i), now, i == 0).remove(0);
            first.push(p);
        }
        let h = rtp_header(&first[0]).unwrap();
        assert_eq!((h.pt, h.marker), (111, true));
        assert!(!rtp_header(&first[1]).unwrap().marker);
        assert_eq!(&first[0][12..14], &[0xBE, 0xDE]);
        assert!(first[0][16..20].windows(2).any(|w| w == [0x10, b'0']));
        assert!(first[0][16..20].windows(2).any(|w| w == [0x40, 0x80 | 30]));
        assert!(!first[6][16..20].windows(2).any(|w| w == [0x10, b'0']));
        assert_eq!(&first[6][first[6].len() - 2..], &[0xf8, 6]);
        assert_eq!(t.packets, 7);
    }

    #[test]
    fn reissue_sends_on_the_new_ssrc_and_rtx_ssrc() {
        let mut t = SendTrack::new(0xC1, 96, Some((0xC2, 97)), Codec::Vp8, true, "1".into(), ExtIds { mid: 1, ..Default::default() });
        let now = Instant::now();
        let before = t.frame(&of(&[0x10, 1, 2, 3], true), 0, now, false);
        assert_eq!(rtp_header(&before[0]).map(|h| h.ssrc), Some(0xC1));
        t.reissue(0xD1, 0xD2);
        assert_eq!((t.ssrc, t.rtx), (0xD1, Some((0xD2, 97))), "새 SSRC · 새 rtx_ssrc · RTX PT 그대로");
        assert_eq!(t.packets, 0, "SR 계수는 새 SSRC 의 것");
        let after = t.frame(&of(&[0x10, 4, 5, 6], true), 3000, now, false);
        assert_eq!(rtp_header(&after[0]).map(|h| h.ssrc), Some(0xD1));
        assert!(t.retransmit(&[rtp_header(&before[0]).map(|h| h.seq).unwrap_or(0)]).is_empty(), "옛 SSRC 로 보낸 것은 다시 보내지 않는다");
        let mut a = SendTrack::new(0xE1, 111, None, Codec::Opus, false, "0".into(), ExtIds::default());
        a.reissue(0xE5, 0xE6);
        assert_eq!((a.ssrc, a.rtx), (0xE5, None), "RTX 없는 트랙은 RTX 를 새로 만들지 않는다");
    }

    #[test]
    fn video_round_trips_through_depack_and_rtx() {
        let mut t = SendTrack::new(0xB1, 96, Some((0xB2, 97)), Codec::Vp8, true, "1".into(), ExtIds { mid: 1, audio_level: 4, ..Default::default() });
        let big: Vec<u8> = (0..3000u32).map(|x| x as u8).collect();
        let mut f = vec![0x10];
        f.extend(&big);
        let now = Instant::now();
        let pkts = t.frame(&of(&f, true), 0, now, false);
        assert_eq!(pkts.len(), 3);
        let mut joined = Vec::new();
        for (i, p) in pkts.iter().enumerate() {
            let h = rtp_header(p).unwrap();
            assert_eq!(h.marker, i == 2);
            let piece = depack::unpack(Codec::Vp8, &p[h.start..h.end]).unwrap();
            assert_eq!(piece.start, i == 0);
            joined.extend(piece.data);
        }
        assert_eq!(joined, f);
        let s1 = rtp_header(&pkts[1]).unwrap().seq;
        let r = t.retransmit(&[s1, s1.wrapping_add(100)]);
        assert_eq!(r.len(), 1);
        let h = rtp_header(&r[0]).unwrap();
        assert_eq!((h.ssrc, h.pt), (0xB2, 97));
        assert_eq!(&r[0][h.start..h.start + 2], &s1.to_be_bytes());
        assert_eq!(&r[0][h.start + 2..h.end], &pkts[1][rtp_header(&pkts[1]).unwrap().start..]);
    }

    #[test]
    fn h264_stap_and_fua_depack_back() {
        let mut t = SendTrack::new(0xC1, 102, Some((0xC2, 103)), Codec::H264, true, "1".into(), ExtIds::default());
        let idr: Vec<u8> = std::iter::once(0x65).chain((0..2500u32).map(|x| (x % 251) as u8 | 1)).collect();
        let mut au = vec![0, 0, 0, 1, 0x67, 0x42, 0xe0, 0x1f, 0, 0, 0, 1, 0x68, 0xce, 0, 0, 0, 1];
        au.extend(&idr);
        let pkts = t.frame(&of(&au, true), 0, Instant::now(), false);
        let kinds: Vec<u8> = pkts.iter().map(|p| p[rtp_header(p).unwrap().start] & 0x1f).collect();
        assert_eq!(kinds, vec![24, 28, 28, 28]);
        let mut out = Vec::new();
        for p in &pkts {
            let h = rtp_header(p).unwrap();
            out.extend(depack::unpack(Codec::H264, &p[h.start..h.end]).unwrap().data);
        }
        let want: Vec<u8> = [&[0, 0, 0, 1, 0x67, 0x42, 0xe0, 0x1f, 0, 0, 0, 1, 0x68, 0xce, 0, 0, 0, 1][..], &idr].concat();
        assert_eq!(out, want);
    }

    #[test]
    fn h264_idr_without_headers_gets_the_last_sps_pps() {
        let mut t = SendTrack::new(0xC1, 102, Some((0xC2, 103)), Codec::H264, true, "1".into(), ExtIds::default());
        let (sps, pps) = ([0x67u8, 0x42, 0xe0, 0x1f, 0x80], [0x68u8, 0xce, 0x3c, 0x80]);
        let idr = [0x65u8, 0x88, 0x84, 0x21];
        let first_nals = |pkts: &[Vec<u8>]| -> Vec<Vec<u8>> {
            let mut out = Vec::new();
            for p in pkts {
                let h = rtp_header(p).unwrap();
                let body = &p[h.start..h.end];
                if body[0] & 0x1f == 24 {
                    let mut i = 1;
                    while i + 2 <= body.len() {
                        let l = u16::from_be_bytes([body[i], body[i + 1]]) as usize;
                        out.push(body[i + 2..i + 2 + l].to_vec());
                        i += 2 + l;
                    }
                } else {
                    out.push(body.to_vec());
                }
            }
            out
        };
        let ann = |ns: &[&[u8]]| -> Vec<u8> { ns.iter().flat_map(|n| [&[0u8, 0, 0, 1][..], n].concat()).collect() };
        let t0 = Instant::now();
        let p = t.frame(&of(&ann(&[&idr]), true), 0, t0, false);
        assert_eq!(first_nals(&p), vec![idr.to_vec()], "K-sym-RULE-PLAT-SERVER-4① 쥔 것이 없으면 붙이지 않는다");
        let p = t.frame(&of(&ann(&[&sps, &pps, &idr]), true), 3_000, t0, false);
        assert_eq!(first_nals(&p), vec![sps.to_vec(), pps.to_vec(), idr.to_vec()], "K-sym-RULE-PLAT-SERVER-4② 앱이 헤더를 넣은 IDR 은 그대로(겹쳐 붙이지 않는다)");
        let p = t.frame(&of(&ann(&[&[0x41, 0x9a, 0x02]]), false), 6_000, t0, false);
        assert_eq!(first_nals(&p), vec![vec![0x41, 0x9a, 0x02]], "K-sym-RULE-PLAT-SERVER-4③ IDR 이 아닌 프레임에는 붙이지 않는다");
        let p = t.frame(&of(&ann(&[&idr]), true), 9_000, t0, false);
        assert_eq!(first_nals(&p), vec![sps.to_vec(), pps.to_vec(), idr.to_vec()], "K-sym-RULE-PLAT-SERVER-4④ 헤더 없이 온 IDR 앞에 마지막 SPS · PPS(STAP-A)");
        assert_eq!(p[0][rtp_header(&p[0]).unwrap().start] & 0x1f, 24, "K-sym-RULE-PLAT-SERVER-4④ 첫 패킷이 SPS · PPS 를 묶은 STAP-A");
        let pps2 = [0x68u8, 0xce, 0x3c, 0x81];
        t.frame(&of(&ann(&[&pps2]), false), 12_000, t0, false);
        let p = t.frame(&of(&ann(&[&sps, &idr]), true), 15_000, t0, false);
        assert_eq!(first_nals(&p), vec![sps.to_vec(), pps2.to_vec(), idr.to_vec()], "K-sym-RULE-PLAT-SERVER-4⑤ 하나만 빠져도 마지막 것 둘을 차례대로(SPS · PPS · IDR)");
        let pps_id1 = [0x68u8, 0x58, 0x80];
        t.frame(&of(&ann(&[&pps_id1]), false), 18_000, t0, false);
        let p = t.frame(&of(&ann(&[&idr]), true), 21_000, t0, false);
        assert_eq!(first_nals(&p), vec![sps.to_vec(), pps2.to_vec(), idr.to_vec()], "K-sym-RULE-PLAT-SERVER-4⑥ id 마다 쥔다 — 마지막에 본 PPS(id 1)가 아니라 IDR 이 가리키는 PPS(id 0)와 그 SPS");
        let idr_pps1 = [0x65u8, 0x88, 0x40];
        let p = t.frame(&of(&ann(&[&idr_pps1]), true), 24_000, t0, false);
        assert_eq!(first_nals(&p), vec![sps.to_vec(), pps_id1.to_vec(), idr_pps1.to_vec()], "K-sym-RULE-PLAT-SERVER-4⑥ PPS id 1 을 가리키는 IDR 에는 PPS id 1");
    }

    #[test]
    fn sr_and_feedback() {
        let mut t = SendTrack::new(0xA1, 111, None, Codec::Opus, false, "0".into(), ExtIds::default());
        let t0 = Instant::now();
        assert!(t.sender_report(t0, SystemTime::now()).is_none());
        t.frame(&of(&[0xf8], true), 48_000, t0, true);
        let sr = t.sender_report(t0 + Duration::from_millis(500), UNIX_EPOCH + Duration::from_secs(1)).unwrap();
        assert_eq!(&sr[4..8], &0xA1u32.to_be_bytes());
        assert_eq!(&sr[8..12], &((1 + NTP_UNIX) as u32).to_be_bytes());
        assert_eq!(u32::from_be_bytes([sr[16], sr[17], sr[18], sr[19]]), 48_000 + 24_000);
        let mut fb = vec![0x81, 205, 0, 3, 0, 0, 0, 9];
        fb.extend(0xB1u32.to_be_bytes());
        fb.extend([0, 10, 0, 2]);
        fb.extend([0x81, 206, 0, 2, 0, 0, 0, 9, 0, 0, 0, 0xB1]);
        let mut remb = vec![0x8f, 206, 0, 5, 0, 0, 0, 9, 0, 0, 0, 0, b'R', b'E', b'M', b'B', 1];
        let (exp, mant) = (2u8, 75_000u32);
        remb.extend([(exp << 2) | (mant >> 16) as u8, (mant >> 8) as u8, mant as u8]);
        remb.extend(0xB1u32.to_be_bytes());
        fb.extend(remb);
        let f = feedback(&fb);
        assert_eq!(f.nacks, vec![(0xB1, vec![10, 12])]);
        assert_eq!(f.plis, vec![0xB1]);
        assert_eq!(f.remb, Some(300_000));
    }
}
