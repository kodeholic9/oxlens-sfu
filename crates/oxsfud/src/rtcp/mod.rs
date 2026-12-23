// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-RTCP-TERMINATE · 정:RULE-RTCP-NACK-UP · 정:RULE-RTCP-NACK-DOWN · 정:RULE-OPS-DROPS · 정:CAND-RTCP-SENDER-SSRC · 정:CAND-RTCP-REMB-ESTIMATE · 정:CAND-RTCP-RR-PER-STREAM · 정:CAND-RTCP-NACK-BUDGET-UNIT · 정:CAND-RTCP-RTX-GATE-WINDOW · 정:IMPL-FWD-ROOM · model: claude-opus-5-5
//! RTCP 종단 — 서버가 짓는 것(Ingress RR 1000ms · TWCC 100ms · transport-cc 없는 전송로만 REMB 1000ms · NACK 상향 · PLI 스로틀) · 구독자 것 소비(RR · NACK → RTX · PLI · TWCC) · 발행자 SR 번역 · `1pc` 분해. sender SSRC 1.

pub mod core;
pub mod nack;

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use oxsig::msg::Kind;

use crate::fwd::rt::{Item, Worker, media};
use common::clock::mono_us;
use crate::fwd::{Ctl, DownRow, parse_rtp};
use crate::link::{PathKey, Transport};
use crate::r#pub::{PliState, PubTrack};
use crate::sub::ext::{ExtInput, build as ext_build};
use core::TwccRecv;

pub const SENDER_SSRC: u32 = 1;
pub const TWCC_MS: u64 = 100;
pub const SIM_MS: u64 = 1_000;
pub const SENT_KEEP: usize = 1 << 15;
pub const PLI_BURST_MS: [u64; 3] = [0, 500, 1_500];

#[derive(Debug, Clone, Copy, Default)]
pub struct Sr {
    pub ntp: u64,
    pub rtp: u32,
    pub at_us: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct Sent {
    pub seq: u16,
    pub at_us: u64,
    pub size: usize,
    pub cluster: u32,
}

#[derive(Default)]
pub struct ConnRtcp {
    pub twcc_rx: Mutex<TwccRecv>,
    pub media_ssrc: AtomicU32,
    pub next_twcc: AtomicU64,
    pub next_keepalive: AtomicU64,
    pub up: Mutex<core::UpTimer>,
    pub next_sim: AtomicU64,
    pub sr: Mutex<HashMap<u32, Sr>>,
    pub sent: Mutex<VecDeque<Sent>>,
    pub sim: Mutex<crate::sim::ConnSim>,
    pub rtx_busy: AtomicBool,
    pub next_rtx: AtomicU64,
}

fn header(fmt: u8, pt: u8, words: usize) -> Vec<u8> {
    let mut b = Vec::with_capacity((words + 1) * 4);
    b.push(0x80 | (fmt & 0x1f));
    b.push(pt);
    b.extend_from_slice(&(words as u16).to_be_bytes());
    b
}

fn fix_len(b: &mut [u8]) {
    let words = (b.len() / 4) as u16 - 1;
    b[2..4].copy_from_slice(&words.to_be_bytes());
}

pub fn build_rr(ssrc: u32, r: &core::Report, lsr: u32, dlsr: u32) -> Vec<u8> {
    let mut b = header(1, 201, 7);
    b.extend_from_slice(&SENDER_SSRC.to_be_bytes());
    b.extend_from_slice(&ssrc.to_be_bytes());
    let lost = r.lost.clamp(-0x80_0000, 0x7f_ffff) as u32 & 0x00ff_ffff;
    b.push(r.fraction);
    b.extend_from_slice(&lost.to_be_bytes()[1..4]);
    b.extend_from_slice(&r.extended_max.to_be_bytes());
    b.extend_from_slice(&r.jitter.to_be_bytes());
    b.extend_from_slice(&lsr.to_be_bytes());
    b.extend_from_slice(&dlsr.to_be_bytes());
    b
}

pub fn build_rr_empty() -> Vec<u8> {
    let mut b = header(0, 201, 1);
    b.extend_from_slice(&SENDER_SSRC.to_be_bytes());
    b
}

pub fn build_nack(media: u32, seqs: &[u16]) -> Vec<u8> {
    let mut sorted = seqs.to_vec();
    sorted.sort_by_key(|s| *s);
    let mut fci: Vec<(u16, u16)> = Vec::new();
    for s in sorted {
        match fci.last_mut() {
            Some((pid, blp)) if s.wrapping_sub(*pid) >= 1 && s.wrapping_sub(*pid) <= 16 => {
                let bit = s.wrapping_sub(*pid) - 1;
                let _ = std::mem::replace(blp, *blp | (1 << bit));
            }
            _ => fci.push((s, 0)),
        }
    }
    let mut b = header(1, 205, 2 + fci.len());
    b.extend_from_slice(&SENDER_SSRC.to_be_bytes());
    b.extend_from_slice(&media.to_be_bytes());
    for (pid, blp) in fci {
        b.extend_from_slice(&pid.to_be_bytes());
        b.extend_from_slice(&blp.to_be_bytes());
    }
    b
}

pub fn build_pli(media: u32) -> Vec<u8> {
    let mut b = header(1, 206, 2);
    b.extend_from_slice(&SENDER_SSRC.to_be_bytes());
    b.extend_from_slice(&media.to_be_bytes());
    b
}

pub fn build_remb(bps: u64, ssrcs: &[u32]) -> Vec<u8> {
    let mut exp = 0u8;
    let mut mant = bps;
    while mant > 0x3ffff {
        mant >>= 1;
        exp += 1;
    }
    let mut b = header(15, 206, 4 + ssrcs.len());
    b.extend_from_slice(&SENDER_SSRC.to_be_bytes());
    b.extend_from_slice(&0u32.to_be_bytes());
    b.extend_from_slice(b"REMB");
    b.push(ssrcs.len() as u8);
    b.push((exp << 2) | ((mant >> 16) as u8 & 0x03));
    b.extend_from_slice(&(mant as u16).to_be_bytes());
    for s in ssrcs {
        b.extend_from_slice(&s.to_be_bytes());
    }
    b
}

pub fn build_twcc(media: u32, f: &core::Feedback) -> Vec<u8> {
    let mut b = header(15, 205, 0);
    b.extend_from_slice(&SENDER_SSRC.to_be_bytes());
    b.extend_from_slice(&media.to_be_bytes());
    b.extend_from_slice(&f.base_seq.to_be_bytes());
    b.extend_from_slice(&f.status_count.to_be_bytes());
    let rt = ((f.reference_time & 0x00ff_ffff) << 8) | f.fb_count as u32;
    b.extend_from_slice(&rt.to_be_bytes());
    let mut i = 0;
    while i < f.symbols.len() {
        let sym = f.symbols[i];
        let mut n = 1;
        while i + n < f.symbols.len() && f.symbols[i + n] == sym && n < 0x1fff {
            n += 1;
        }
        let chunk = ((sym as u16 & 0x03) << 13) | (n as u16);
        b.extend_from_slice(&chunk.to_be_bytes());
        i += n;
    }
    let mut di = 0;
    for &s in &f.symbols {
        match s {
            core::SYM_SMALL => {
                b.push(f.deltas_250us[di] as u8);
                di += 1;
            }
            core::SYM_LARGE => {
                b.extend_from_slice(&(f.deltas_250us[di] as i16).to_be_bytes());
                di += 1;
            }
            _ => {}
        }
    }
    let pad = (4 - b.len() % 4) % 4;
    if pad > 0 {
        b.extend(std::iter::repeat_n(0u8, pad - 1));
        b.push(pad as u8);
        b[0] |= 0x20;
    }
    fix_len(&mut b);
    b
}

pub fn build_sr(ssrc: u32, sr: &Sr, rtp: u32, packets: u32, octets: u32) -> Vec<u8> {
    let mut b = header(0, 200, 6);
    b.extend_from_slice(&ssrc.to_be_bytes());
    b.extend_from_slice(&sr.ntp.to_be_bytes());
    b.extend_from_slice(&rtp.to_be_bytes());
    b.extend_from_slice(&packets.to_be_bytes());
    b.extend_from_slice(&octets.to_be_bytes());
    b
}

pub struct Packet<'a> {
    pub fmt: u8,
    pub pt: u8,
    pub body: &'a [u8],
}

pub fn split(b: &[u8]) -> Vec<Packet<'_>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= b.len() {
        if b[i] >> 6 != 2 {
            break;
        }
        let len = (u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize + 1) * 4;
        if i + len > b.len() {
            break;
        }
        out.push(Packet { fmt: b[i] & 0x1f, pt: b[i + 1], body: &b[i + 4..i + len] });
        i += len;
    }
    out
}

fn be32(b: &[u8], i: usize) -> Option<u32> {
    b.get(i..i + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
}

pub fn parse_nack(body: &[u8]) -> Option<(u32, Vec<u16>)> {
    let media = be32(body, 4)?;
    let mut seqs = Vec::new();
    let mut i = 8;
    while i + 4 <= body.len() {
        let pid = u16::from_be_bytes([body[i], body[i + 1]]);
        let blp = u16::from_be_bytes([body[i + 2], body[i + 3]]);
        seqs.push(pid);
        for k in 0..16 {
            if blp & (1 << k) != 0 {
                seqs.push(pid.wrapping_add(k + 1));
            }
        }
        i += 4;
    }
    Some((media, seqs))
}

pub fn parse_twcc(body: &[u8]) -> Option<(u16, Vec<Option<i64>>)> {
    let base = u16::from_be_bytes([*body.get(8)?, *body.get(9)?]);
    let count = u16::from_be_bytes([*body.get(10)?, *body.get(11)?]) as usize;
    let rt = be32(body, 12)? >> 8;
    let rt = if rt & 0x80_0000 != 0 { rt as i64 - 0x100_0000 } else { rt as i64 };
    let mut syms = Vec::with_capacity(count);
    let mut i = 16;
    while syms.len() < count {
        let c = u16::from_be_bytes([*body.get(i)?, *body.get(i + 1)?]);
        i += 2;
        if c & 0x8000 == 0 {
            let s = ((c >> 13) & 0x03) as u8;
            let n = (c & 0x1fff) as usize;
            for _ in 0..n.min(count - syms.len()) {
                syms.push(s);
            }
        } else if c & 0x4000 == 0 {
            for k in (0..14).rev() {
                if syms.len() < count {
                    syms.push(((c >> k) & 0x01) as u8);
                }
            }
        } else {
            for k in (0..7).rev() {
                if syms.len() < count {
                    syms.push(((c >> (k * 2)) & 0x03) as u8);
                }
            }
        }
    }
    let mut t = rt * 64_000;
    let mut out = Vec::with_capacity(count);
    for s in syms {
        match s {
            1 => {
                t += *body.get(i)? as i64 * 250;
                i += 1;
                out.push(Some(t));
            }
            2 => {
                t += i16::from_be_bytes([*body.get(i)?, *body.get(i + 1)?]) as i64 * 250;
                i += 2;
                out.push(Some(t));
            }
            _ => out.push(None),
        }
    }
    Some((base, out))
}

fn post(tr: &Transport, from: usize, c: Ctl) {
    let Some(m) = media() else { return };
    let Some(w) = m.workers.get(tr.worker) else { return };
    if !w.push(from + 1, Item::Ctl(c)) {
        crate::ops::drop_count("egress_queue_full");
    }
}

pub fn send_rtcp(w: &Worker, tr: &Transport, data: &[u8]) -> bool {
    let Some(m) = media() else { return false };
    if tr.closed.load(Ordering::Acquire) || !tr.ready.load(Ordering::Acquire) {
        return false;
    }
    let Some(path) = tr.send_ok(common::clock::steady_ms(), |id| m.tcp_open(id)) else { return false };
    let enc = match tr.srtp_tx.lock() {
        Ok(mut g) => match g.as_mut() {
            Some(c) => c.encrypt_rtcp(data),
            None => return false,
        },
        Err(_) => return false,
    };
    let Ok(e) = enc else { return false };
    if !m.send_on(&w.sock, path, &e) {
        crate::ops::drop_count("send_fail");
        return false;
    }
    true
}

fn throttle_ms(t: &PubTrack) -> u64 {
    let p = crate::ops::policy();
    if t.rid == Some(0) { p.media.pli_throttle_low_ms as u64 } else { p.media.pli_throttle_high_ms as u64 }
}

pub fn pli_wanted(half: bool, slot: Option<&crate::fwd::SlotFan>, user: &str) -> bool {
    !half || slot.is_some_and(|f| f.speaker_is(user))
}

fn pli_bound(tr: &Transport, t: &PubTrack) -> bool {
    let half = t.stream.is_half();
    let slot = if half { crate::fwd::half_slot(tr, Kind::Video).ok().map(|(_, f)| f) } else { None };
    pli_wanted(half, slot.as_deref(), &t.stream.user)
}

pub const PLI_USER: u16 = 1 << 0;
pub const PLI_LAYER: u16 = 1 << 1;
pub const PLI_ADOPT: u16 = 1 << 2;
pub const PLI_RETRY: u16 = 1 << 3;
pub const PLI_HERE: u16 = 1 << 4;
pub const PLI_AWAIT_KEY: u16 = 1 << 5;
pub const PLI_READY: u16 = 1 << 6;
pub const PLI_NACK: u16 = 1 << 7;
pub const PLI_BURST: u16 = 1 << 8;
pub const PLI_JUMP: u16 = 1 << 9;
pub const PLI_INFRA: u16 = PLI_LAYER | PLI_ADOPT | PLI_RETRY | PLI_HERE | PLI_AWAIT_KEY | PLI_READY | PLI_NACK | PLI_BURST | PLI_JUMP;

const PLI_WHY: [(u16, &str); 10] = [
    (PLI_USER, "subscriber"),
    (PLI_LAYER, "layer"),
    (PLI_ADOPT, "adopt"),
    (PLI_RETRY, "retry"),
    (PLI_HERE, "here"),
    (PLI_AWAIT_KEY, "await_key"),
    (PLI_READY, "ready"),
    (PLI_NACK, "nack"),
    (PLI_BURST, "burst"),
    (PLI_JUMP, "jump"),
];

pub fn pli_why(want: u16) -> String {
    let names: Vec<&str> = PLI_WHY.iter().filter(|(b, _)| want & b != 0).map(|(_, n)| *n).collect();
    if names.is_empty() { "-".into() } else { names.join("+") }
}

pub fn request_pli(t: &Arc<PubTrack>, why: u16) {
    if t.stream.kind != Kind::Video {
        return;
    }
    t.pli_want.fetch_or(why, Ordering::AcqRel);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PliGo {
    Idle,
    Unbound,
    Send,
    Hold,
    Throttled,
    Answered,
}

impl PliGo {
    pub fn name(self) -> &'static str {
        match self {
            PliGo::Idle => "idle",
            PliGo::Unbound => "unbound",
            PliGo::Send => "send",
            PliGo::Hold => "hold",
            PliGo::Throttled => "throttled",
            PliGo::Answered => "answered",
        }
    }
}

pub fn held_answered(held_since: Option<u64>, last_key: u64) -> bool {
    held_since.is_some_and(|s| last_key > 0 && last_key >= s)
}

pub const ENGINE_FLOOR_MS: u64 = 300;

pub fn key_reopens(infra: bool, now: u64, last: u64, last_key: u64, margin: u64) -> bool {
    infra && last_key > last && now.saturating_sub(last) >= ENGINE_FLOOR_MS + margin
}

pub fn pli_decide(p: &mut PliState, want: u16, bound: bool, now: u64, gap: u64, last_key: u64, margin: u64) -> PliGo {
    let answered = held_answered(p.held_since, last_key);
    if answered {
        p.held_since = None;
    }
    if want == 0 && p.held_since.is_none() {
        return if answered { PliGo::Answered } else { PliGo::Idle };
    }
    if !bound {
        p.held_since = None;
        return PliGo::Unbound;
    }
    let infra_ask = want & PLI_INFRA != 0 || p.held_since.is_some();
    if p.last_ms == 0 || now.saturating_sub(p.last_ms) >= gap || key_reopens(infra_ask, now, p.last_ms, last_key, margin) {
        p.last_ms = now;
        p.held_since = None;
        p.sent += 1;
        return PliGo::Send;
    }
    let infra = want & PLI_INFRA != 0;
    if infra {
        p.held_since.get_or_insert(now);
    }
    if want & PLI_USER != 0 && !infra { PliGo::Throttled } else { PliGo::Hold }
}

fn pli_tick(w: &Worker, tr: &Transport, t: &PubTrack, now: u64) {
    let want = t.pli_want.swap(0, Ordering::AcqRel);
    let Ok(mut p) = t.pli.lock() else { return };
    if want == 0 && p.held_since.is_none() {
        return;
    }
    let held = p.held_since;
    let before = (p.last_ms, p.held_since, p.sent);
    let last_key = t.last_keyframe_ms.load(Ordering::Acquire);
    let margin = crate::ops::policy().media.pli_reopen_margin_ms as u64;
    let go = pli_decide(&mut p, want, pli_bound(tr, t), now, throttle_ms(t), last_key, margin);
    let fresh_hold = go == PliGo::Hold && held.is_none();
    if go == PliGo::Send && !send_rtcp(w, tr, &build_pli(t.ssrc)) {
        (p.last_ms, p.held_since, p.sent) = before;
        drop(p);
        t.pli_want.fetch_or(want, Ordering::AcqRel);
        return;
    }
    drop(p);
    if pli_logged(go, fresh_hold) {
        tracing::info!(
            kind = "diag", spec = "SV-IMPL-RTCP-TERMINATE", session = %tr.session, user = %tr.user,
            "in.ssrc" = t.ssrc, "in.rid" = t.rid.map(|r| r.to_string()).unwrap_or_else(|| "-".into()), "in.go" = go.name(), "in.why" = pli_why(want),
            "in.held_ms" = held.map(|s| now.saturating_sub(s).to_string()).unwrap_or_else(|| "-".into()),
            "in.key_age_ms" = if last_key == 0 { "-".to_string() } else { now.saturating_sub(last_key).to_string() },
            "pli decided"
        );
    }
    if let Some(d) = pli_drop(go) {
        crate::ops::drop_count(d);
    }
}

pub fn pli_logged(go: PliGo, fresh_hold: bool) -> bool {
    matches!(go, PliGo::Send | PliGo::Answered) || fresh_hold
}

pub fn pli_drop(go: PliGo) -> Option<&'static str> {
    match go {
        PliGo::Unbound => Some("pli_unbound"),
        PliGo::Throttled => Some("pli_throttled"),
        PliGo::Idle | PliGo::Send | PliGo::Hold | PliGo::Answered => None,
    }
}

pub fn send_sr(w: &Worker, row: &DownRow, src_key: u64, sr: &Sr, rtp: u32) {
    let key = if row.slot { crate::fwd::core::episode_src(src_key, row.last_ep.load(Ordering::Acquire)) } else { src_key };
    let translated = match row.rw.lock() {
        Ok(rw) if rw.src == Some(key) => rw.translate_sr_ts(rtp),
        _ => return,
    };
    let pk = build_sr(row.ssrc, sr, translated, row.sent.load(Ordering::Relaxed) as u32, row.bytes.load(Ordering::Relaxed) as u32);
    row.sr_at_us.store(mono_us(), Ordering::Release);
    row.sr_mid.store(((sr.ntp >> 16) & 0xffff_ffff) as u32, Ordering::Release);
    send_rtcp(w, &row.conn, &pk);
}

pub fn pli_burst(t: &Arc<PubTrack>) {
    for d in PLI_BURST_MS {
        let t = t.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(d)).await;
            request_pli(&t, PLI_BURST);
        });
    }
}

pub fn twcc_in(tr: &Transport, seq: u16, at_us: i64, stream_ssrc: u32) {
    if let Ok(mut g) = tr.rtc.twcc_rx.lock() {
        g.record(seq, at_us);
    }
    tr.rtc.media_ssrc.store(stream_ssrc, Ordering::Release);
}

pub fn sent_twcc(conn: &Transport, seq: u16, size: usize, now_us: u64, cluster: u32) {
    let cluster = crate::sim::on_sent(conn, size, now_us, cluster);
    if crate::sim::mode() != crate::sim::Mode::V2 {
        return;
    }
    if let Ok(mut g) = conn.rtc.sent.lock() {
        while g.len() >= SENT_KEEP {
            g.pop_front();
        }
        g.push_back(Sent { seq, at_us: now_us, size, cluster });
    }
}

fn uplink_tracks(tr: &Transport) -> Vec<Arc<PubTrack>> {
    let ing = tr.ingress.load();
    let mut v: Vec<Arc<PubTrack>> = ing.iter().filter(|(k, t)| **k == t.ssrc).map(|(_, t)| t.clone()).collect();
    v.sort_by_key(|t| t.ssrc);
    v
}

pub fn up_knobs(m: &common::policy::Media) -> core::UpKnobs {
    core::UpKnobs { rr_ms: m.rtcp_rr_ms as u64, remb_ms: m.rtcp_remb_ms as u64, idle_periods: m.rtcp_idle_periods, idle_rr_ms: m.rtcp_idle_rr_ms as u64 }
}

pub fn ingress_remb(twcc_ext: u8, cap: u64) -> Option<u64> {
    if twcc_ext != 0 { None } else { Some(cap) }
}

fn due(slot: &AtomicU64, now: u64, every: u64) -> bool {
    let n = slot.load(Ordering::Relaxed);
    if now >= n {
        slot.store(now + every, Ordering::Relaxed);
        return true;
    }
    false
}

pub fn tick(w: &Arc<Worker>, now_us: u64) {
    let trs: Vec<Arc<Transport>> = match w.transports.lock() {
        Ok(mut g) => {
            g.retain(|t| t.strong_count() > 0);
            g.iter().filter_map(|t| t.upgrade()).collect()
        }
        Err(_) => return,
    };
    let now = common::clock::steady_ms();
    let mut probe_at = u64::MAX;
    for tr in trs {
        if tr.closed.load(Ordering::Acquire) {
            continue;
        }
        if due(&tr.rtc.next_keepalive, now, crate::link::tcp::KEEPALIVE_MS) {
            keepalive(&tr);
        }
        if !tr.ready.load(Ordering::Acquire) {
            continue;
        }
        let ups = uplink_tracks(&tr);
        if !ups.is_empty() {
            uplink(w, &tr, &ups, now, now_us);
        }
        rtx_turn(w, &tr, now_us);
        if crate::ops::auto_layer_on()
            && let Some(at) = crate::sim::drive(w, &tr, now, now_us)
        {
            probe_at = probe_at.min(at);
        }
    }
    w.probe_at.store(probe_at, Ordering::Release);
}

fn keepalive(tr: &Transport) {
    let Some(m) = media() else { return };
    let ids: Vec<u64> = tr
        .pairs
        .lock()
        .map(|p| p.iter().filter_map(|x| if let PathKey::Tcp(id) = x.key { Some(id) } else { None }).collect())
        .unwrap_or_default();
    for id in ids {
        let t = m.tcp.load().get(&id).cloned();
        if let Some(t) = t
            && !t.send(&[])
        {
            crate::ops::drop_count("send_fail");
        }
    }
}

#[derive(Debug, Default)]
pub struct UpOut {
    pub packets: Vec<Vec<u8>>,
    pub idle: Option<bool>,
}

pub fn uplink_rtcp(tr: &Transport, ups: &[Arc<PubTrack>], k: &core::UpKnobs, remb: Option<u64>, now: u64) -> UpOut {
    let mut out = UpOut::default();
    let rr_due = tr.rtc.up.lock().map(|mut u| u.rr_due(k, now)).unwrap_or(false);
    if rr_due {
        let srs = tr.rtc.sr.lock().map(|g| g.clone()).unwrap_or_default();
        let mut blocks = 0usize;
        for t in ups {
            let (r, quiet) = match t.recv.lock() {
                Ok(mut s) => {
                    let q = s.close_period();
                    (s.report(), q)
                }
                Err(_) => continue,
            };
            let Some(r) = r else { continue };
            if core::stream_idle(k.idle_periods, quiet) {
                continue;
            }
            blocks += 1;
            let (lsr, dlsr) = match srs.get(&t.ssrc) {
                Some(s) => (((s.ntp >> 16) & 0xffff_ffff) as u32, ((mono_us().saturating_sub(s.at_us) * 65_536 / 1_000_000) as u32).max(1)),
                None => (0, 0),
            };
            out.packets.push(build_rr(t.ssrc, &r, lsr, dlsr));
        }
        out.idle = tr.rtc.up.lock().ok().and_then(|mut u| u.after_rr(k, now, blocks));
    }
    if tr.rtc.up.lock().map(|mut u| u.empty_rr_due(k, now)).unwrap_or(false) {
        out.packets.push(build_rr_empty());
    }
    if let Some(bps) = remb
        && tr.rtc.up.lock().map(|mut u| u.remb_due(k, now)).unwrap_or(false)
    {
        let quiets: Vec<(u32, u32)> = ups.iter().map(|t| (t.ssrc, t.recv.lock().map(|s| s.quiet_periods()).unwrap_or(0))).collect();
        let ssrcs = core::remb_ssrcs(k.idle_periods, &quiets);
        if !ssrcs.is_empty() {
            out.packets.push(build_remb(bps, &ssrcs));
        }
    }
    out
}

fn uplink(w: &Worker, tr: &Arc<Transport>, ups: &[Arc<PubTrack>], now: u64, now_us: u64) {
    for t in ups {
        if t.stream.kind == Kind::Video {
            let (seqs, gave_up) = match t.nack.lock() {
                Ok(mut n) => n.due(now),
                Err(_) => (Vec::new(), false),
            };
            if !seqs.is_empty() {
                send_rtcp(w, tr, &build_nack(t.ssrc, &seqs));
            }
            if gave_up {
                request_pli(t, PLI_NACK);
            }
            pli_tick(w, tr, t, now);
        }
    }
    let m = &crate::ops::policy().media;
    let k = up_knobs(m);
    let twcc = tr.ext_ids.load().twcc;
    let out = uplink_rtcp(tr, ups, &k, ingress_remb(twcc, m.ingress_remb_max_bps as u64), now);
    if let Some(idle) = out.idle {
        tracing::info!(
            kind = "diag", spec = "SV-IMPL-RTCP-TERMINATE", session = %tr.session, user = %tr.user,
            "in.idle" = idle, "in.streams" = ups.len(), "in.idle_periods" = k.idle_periods, "in.idle_rr_ms" = k.idle_rr_ms,
            "rtcp idle"
        );
    }
    for p in &out.packets {
        send_rtcp(w, tr, p);
    }
    if twcc != 0 && due(&tr.rtc.next_twcc, now, TWCC_MS) {
        for p in twcc_feedbacks(tr) {
            send_rtcp(w, tr, &p);
        }
    }
    let _ = now_us;
}

fn twcc_feedbacks(tr: &Transport) -> Vec<Vec<u8>> {
    let media_ssrc = tr.rtc.media_ssrc.load(Ordering::Acquire);
    let mut out = Vec::new();
    loop {
        let fb = match tr.rtc.twcc_rx.lock() {
            Ok(mut g) if g.pending() => g.build(),
            _ => None,
        };
        match fb {
            Some(f) => out.push(build_twcc(media_ssrc, &f)),
            None => break,
        }
    }
    out
}

pub fn on_rtcp(w: &Arc<Worker>, tr: &Arc<Transport>, plain: &[u8]) {
    let table = crate::ops::table_of(tr.id);
    let packets = split(plain);
    if packets.iter().map(|p| 4 + p.body.len()).sum::<usize>() != plain.len() {
        crate::ops::drop_count("rtcp_malformed");
    }
    for p in packets {
        match (p.pt, p.fmt) {
            (200, _) => on_sr(w, tr, p.body),
            (201, _) => {
                let Some(t) = &table else {
                    crate::ops::drop_count("rtcp_unresolved");
                    continue;
                };
                on_rr(tr, t, p.body);
            }
            (205, 1) => {
                let Some((media_ssrc, seqs)) = parse_nack(p.body) else {
                    crate::ops::drop_count("rtcp_malformed");
                    continue;
                };
                match table.as_ref().and_then(|t| t.row_by_ssrc(media_ssrc)) {
                    Some((row, _)) => {
                        row.nacks.fetch_add(seqs.len() as u64, Ordering::Relaxed);
                        tr.tx.nack_in.fetch_add(1, Ordering::Relaxed);
                        if row.kind == Kind::Audio {
                            crate::ops::drop_count("nack_audio");
                        } else {
                            on_nack(w, &row, &seqs);
                        }
                    }
                    None => crate::ops::drop_count("rtcp_unresolved"),
                }
            }
            (205, 15) => {
                if let Some(t) = &table {
                    crate::sim::on_twcc(tr, t, p.body);
                } else {
                    crate::ops::drop_count("rtcp_unresolved");
                }
            }
            (206, 1) | (206, 4) => {
                let media_ssrc = if p.fmt == 4 { be32(p.body, 8) } else { be32(p.body, 4) };
                let Some(ms) = media_ssrc else {
                    crate::ops::drop_count("rtcp_malformed");
                    continue;
                };
                match table.as_ref().and_then(|t| t.row_by_ssrc(ms)) {
                    Some((row, _)) => {
                        tr.tx.pli_in.fetch_add(1, Ordering::Relaxed);
                        let now = common::clock::steady_ms();
                        row.key.on_ask(now);
                        if let Ok(mut l) = row.nack.lock() {
                            l.on_key_request(now);
                        }
                        match row.src_track.load_full() {
                            Some(src) => request_pli(&src, PLI_USER),
                            None => crate::ops::drop_count("pli_no_source"),
                        }
                    }
                    None => crate::ops::drop_count("rtcp_unresolved"),
                }
            }
            (206, 15) => {}
            (202..=204, _) => {}
            _ => {}
        }
    }
}

fn on_sr(w: &Worker, tr: &Arc<Transport>, body: &[u8]) {
    let Some(ssrc) = be32(body, 0) else {
        crate::ops::drop_count("rtcp_malformed");
        return;
    };
    let ing = tr.ingress.load();
    let Some(track) = ing.get(&ssrc).filter(|t| t.ssrc == ssrc).cloned() else {
        crate::ops::drop_count("rtcp_unresolved");
        return;
    };
    let (Some(hi), Some(lo), Some(rtp)) = (be32(body, 4), be32(body, 8), be32(body, 12)) else {
        crate::ops::drop_count("rtcp_malformed");
        return;
    };
    let sr = Sr { ntp: ((hi as u64) << 32) | lo as u64, rtp, at_us: mono_us() };
    if let Ok(mut g) = tr.rtc.sr.lock() {
        g.insert(ssrc, sr);
    }
    for row in crate::ops::rows_of_source(&track) {
        if !row.src_track.load().as_ref().is_some_and(|t| Arc::ptr_eq(t, &track)) {
            continue;
        }
        if row.conn.worker == w.id {
            send_sr(w, &row, track.src_key, &sr, rtp);
        } else {
            post(&row.conn, w.id, Ctl::Sr { row: row.clone(), src_key: track.src_key, sr, rtp });
        }
    }
}

pub fn rr_rtt(now_us: u64, sr_at_us: u64, dlsr: u32) -> Option<i64> {
    let held = dlsr as u64 * 1_000_000 / 65_536;
    let rtt = now_us.checked_sub(sr_at_us)?.checked_sub(held)?;
    (rtt > 0).then_some(rtt as i64)
}

fn on_rr(tr: &Transport, t: &crate::sub::Table, body: &[u8]) {
    let rc = body.len().saturating_sub(4) / 24;
    let now_us = mono_us();
    for k in 0..rc {
        let o = 4 + k * 24;
        let Some(ssrc) = be32(body, o) else { break };
        if let Some((row, false)) = t.row_by_ssrc(ssrc) {
            row.rr_loss.store(body[o + 4], Ordering::Relaxed);
            row.rr_at.store(common::clock::steady_ms(), Ordering::Relaxed);
            let (Some(lsr), Some(dlsr)) = (be32(body, o + 16), be32(body, o + 20)) else { continue };
            if lsr != 0
                && lsr == row.sr_mid.load(Ordering::Acquire)
                && let Some(rtt) = rr_rtt(now_us, row.sr_at_us.load(Ordering::Acquire), dlsr)
            {
                crate::sim::on_rtt(tr, rtt);
            }
        }
    }
}

pub fn on_nack(w: &Worker, row: &DownRow, seqs: &[u16]) {
    if row.rtx_ssrc.is_none() {
        crate::ops::drop_count("nack_no_rtx");
        return;
    }
    let idle = match row.nack.lock() {
        Ok(mut l) => l.enqueue(seqs),
        Err(_) => return,
    };
    if idle {
        drain_rtx(w, row);
        row.conn.rtc.next_rtx.store(mono_us() + nack::TURN_MS * 1_000, Ordering::Relaxed);
    }
    if row.nack.lock().map(|l| l.queued() > 0).unwrap_or(false) {
        row.conn.rtc.rtx_busy.store(true, Ordering::Release);
    }
}

fn rtx_turn(w: &Worker, tr: &Transport, now_us: u64) {
    if !tr.rtc.rtx_busy.load(Ordering::Acquire) || !due(&tr.rtc.next_rtx, now_us, nack::TURN_MS * 1_000) {
        return;
    }
    let mut busy = false;
    if let Some(table) = crate::ops::table_of(tr.id) {
        for row in table.rows() {
            if row.nack.lock().map(|l| l.queued() == 0).unwrap_or(true) {
                continue;
            }
            drain_rtx(w, &row);
            busy |= row.nack.lock().map(|l| l.queued() > 0).unwrap_or(false);
        }
    }
    tr.rtc.rtx_busy.store(busy, Ordering::Release);
}

struct RtxSrc {
    track: Arc<PubTrack>,
    orig: Bytes,
    ts_off: u32,
    hlen: usize,
    ts: u32,
    marker: bool,
}

fn rtx_source(row: &DownRow, slot_ep: Option<u64>, out_seq: u16) -> Option<(u64, RtxSrc)> {
    if slot_ep.is_some_and(|cur| crate::fwd::rtx_closed(row.last_ep.load(Ordering::Acquire), cur)) {
        crate::ops::drop_count("rtx_gate");
        return None;
    }
    let (src_seq, ts_off, rw_last) = match row.rw.lock() {
        Ok(rw) => (rw.unmap_nack(out_seq), rw.ts_off, rw.last),
        Err(_) => return None,
    };
    let Some(src_seq) = src_seq else {
        crate::ops::drop_count("rtx_gate");
        return None;
    };
    let Some(track) = row.src_track.load_full() else {
        crate::ops::drop_count("rtx_cache_miss");
        return None;
    };
    let Some(orig) = track.cache.lock().ok().and_then(|c| c.get(src_seq)) else {
        crate::ops::drop_count("rtx_cache_miss");
        return None;
    };
    let Some((hlen, ts, marker)) = parse_rtp(&orig).map(|r| (r.hlen, r.ts, r.marker)) else {
        crate::ops::drop_count("rtp_malformed");
        return None;
    };
    let age_ms = rw_last.map(|l| l.ts.wrapping_sub(ts.wrapping_add(ts_off)) as u64 * 1000 / row.clock.max(1) as u64).unwrap_or(0);
    Some((age_ms, RtxSrc { track, orig, ts_off, hlen, ts, marker }))
}

struct SrcKey {
    pli_ms: u64,
    key_ms: u64,
    gap_ms: u64,
}

fn src_key(row: &DownRow) -> Option<SrcKey> {
    let src = row.src_track.load_full()?;
    let pli_ms = src.pli.lock().ok()?.last_ms;
    Some(SrcKey { pli_ms, key_ms: src.last_keyframe_ms.load(Ordering::Acquire), gap_ms: throttle_ms(&src) })
}

fn row_hold(row: &DownRow, l: &mut nack::Ledger, now: u64) -> nack::Hold {
    let asked_at = l.key_asked_at();
    let k = asked_at.and_then(|_| src_key(row));
    let k = k.unwrap_or(SrcKey { pli_ms: 0, key_ms: 0, gap_ms: 0 });
    let hold = nack::rtx_hold(asked_at, now, k.pli_ms, k.key_ms, k.gap_ms);
    if l.judged(hold) {
        let age = |at: u64| if at == 0 { "-".to_string() } else { now.saturating_sub(at).to_string() };
        tracing::info!(
            kind = "diag", spec = "SV-RULE-RTCP-NACK-DOWN", session = %row.conn.session, user = %row.conn.user,
            "in.ssrc" = row.ssrc, "in.hold" = hold.holds(), "in.why" = hold.name(), "in.ask_age_ms" = age(asked_at.unwrap_or(0)), "in.pli_age_ms" = age(k.pli_ms), "in.key_age_ms" = age(k.key_ms),
            "rtx hold judged"
        );
    }
    hold
}

pub fn drain_rtx(w: &Worker, row: &DownRow) {
    let Some(m) = media() else { return };
    let now = common::clock::steady_ms();
    let Some(rtx_ssrc) = row.rtx_ssrc else { return };
    let slot_ep = if row.slot { row.room.load().as_deref().and_then(|r| crate::ops::slot_of(r, row.kind)).map(|f| f.episode()) } else { None };
    let d = match row.nack.lock() {
        Ok(mut l) => {
            let hold = row_hold(row, &mut l, now);
            l.drain(now, hold, |out_seq| rtx_source(row, slot_ep, out_seq))
        }
        Err(_) => return,
    };
    for why in &d.refused {
        crate::ops::drop_count(match why {
            nack::Why::WaitKey => "rtx_wait_key",
            nack::Why::Old => "rtx_old",
            _ => "rtx_repeat",
        });
    }
    for (out_seq, RtxSrc { track, orig, ts_off, hlen, ts, marker }) in d.sent {
        let rtx_pt = row.rtx_pt_of(track.stream.codec_id);
        if rtx_pt == 0 {
            crate::ops::drop_count("nack_no_rtx");
            continue;
        }
        let rseq = row.rtx_seq.fetch_add(1, Ordering::AcqRel);
        let mut payload = Vec::with_capacity(orig.len() - hlen + 2);
        payload.extend_from_slice(&out_seq.to_be_bytes());
        payload.extend_from_slice(&orig[hlen..]);
        if track.stream.kind == Kind::Video
            && track.stream.codec_name().eq_ignore_ascii_case("VP8")
            && let Some(d) = crate::fwd::core::vp8_pic(&orig[hlen..])
        {
            let Ok((pid, tl0)) = row.rw.lock().map(|rw| rw.pic_out(Some(&d))) else { continue };
            crate::fwd::core::vp8_write(&mut payload[2..], &d, pid, tl0);
        }
        let csrc = row.conn.source_tag.then_some(track.stream.csrc);
        let b = Built { pt: rtx_pt, seq: rseq, ts: ts.wrapping_add(ts_off), ssrc: rtx_ssrc, csrc, marker, payload: &payload, padding: false, cluster: 0 };
        if send_built(w, m, row, b).is_some() {
            row.conn.tx.retransmitted.fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub struct Built<'a> {
    pub pt: u8,
    pub seq: u16,
    pub ts: u32,
    pub ssrc: u32,
    pub csrc: Option<u32>,
    pub marker: bool,
    pub payload: &'a [u8],
    pub padding: bool,
    pub cluster: u32,
}

pub fn send_built(w: &Worker, m: &crate::fwd::rt::Media, row: &DownRow, b: Built<'_>) -> Option<usize> {
    let Built { pt, seq, ts, ssrc, csrc, marker, payload, padding, cluster } = b;
    let conn = &row.conn;
    if conn.closed.load(Ordering::Acquire) {
        crate::ops::drop_count("transport_gone");
        return None;
    }
    if !conn.ready.load(Ordering::Acquire) {
        crate::ops::drop_count("egress_unready");
        return None;
    }
    let Some(path) = conn.send_ok(common::clock::steady_ms(), |id| m.tcp_open(id)) else {
        crate::ops::drop_count("egress_unready");
        return None;
    };
    let twcc = conn.twcc_seq.fetch_add(1, Ordering::AcqRel);
    let mut out = Vec::with_capacity(payload.len() + 40);
    out.push((if padding { 0xa0 } else { 0x80 }) | u8::from(csrc.is_some()));
    out.push(if marker { 0x80 | (pt & 0x7f) } else { pt & 0x7f });
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(&ts.to_be_bytes());
    out.extend_from_slice(&ssrc.to_be_bytes());
    if let Some(c) = csrc {
        out.extend_from_slice(&c.to_be_bytes());
    }
    let table = row.ext.load();
    let inp = ExtInput { mid: row.mid.as_bytes(), audio_level: None, t_us: mono_us(), twcc_seq: Some(twcc) };
    if ext_build(&table, &inp, &mut out) > 0 {
        out[0] |= 0x10;
    }
    out.extend_from_slice(payload);
    let enc = match conn.srtp_tx.lock() {
        Ok(mut g) => match g.as_mut() {
            Some(c) => c.encrypt_rtp(&out),
            None => {
                crate::ops::drop_count("egress_unready");
                return None;
            }
        },
        Err(_) => {
            crate::ops::drop_count("egress_unready");
            return None;
        }
    };
    let Ok(enc): Result<Bytes, _> = enc else {
        crate::ops::drop_count("srtp_protect_fail");
        return None;
    };
    if !m.send_on(&w.sock, path, &enc) {
        crate::ops::drop_count("send_fail");
        return None;
    }
    sent_twcc(conn, twcc, enc.len(), mono_us(), cluster);
    Some(enc.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rr_round_trip_is_the_time_since_the_sr_less_the_time_the_receiver_held_it() {
        assert_eq!(rr_rtt(1_250_000, 1_000_000, 65_536 / 5), Some(50_004),"정:RULE-SIM-TICK now − SR sent − DLSR(1/65536 s)");
        assert_eq!(rr_rtt(1_000_000, 1_000_000, 0), None, "정:RULE-SIM-TICK a zero round trip is no measurement");
        assert_eq!(rr_rtt(1_100_000, 1_000_000, 65_536), None, "정:RULE-SIM-TICK a DLSR longer than the elapsed time is no measurement");
        assert_eq!(rr_rtt(900_000, 1_000_000, 0), None);
    }

    #[test]
    fn nack_roundtrip() {
        let b = build_nack(7, &[10, 11, 13, 40]);
        let p = split(&b);
        assert_eq!(p.len(), 1);
        let (m, s) = parse_nack(p[0].body).unwrap();
        assert_eq!(m, 7);
        assert_eq!(s, vec![10, 11, 13, 40]);
    }

    #[test]
    fn twcc_roundtrip() {
        let mut t = TwccRecv::default();
        for (s, a) in [(10u16, 1_000_000i64), (11, 1_020_000), (13, 1_090_000)] {
            t.record(s, a);
        }
        let f = t.build().unwrap();
        let b = build_twcc(9, &f);
        assert_eq!(b.len() % 4, 0);
        let p = split(&b);
        let (base, arr) = parse_twcc(p[0].body).unwrap();
        assert_eq!(base, 10);
        assert_eq!(arr.len(), 4);
        assert!(arr[2].is_none());
        assert_eq!(arr[1].unwrap() - arr[0].unwrap(), 20_000);
    }

    #[test]
    fn twcc_media_ssrc_is_the_stream_that_last_sent() {
        let tr = Transport::new(1, "u", "", crate::link::Role::Both, 0, false);
        let media = |p: &[u8]| u32::from_be_bytes([p[8], p[9], p[10], p[11]]);
        twcc_in(&tr, 10, 1_000_000, 900);
        twcc_in(&tr, 11, 1_020_000, 4_000_000_000);
        let fb = twcc_feedbacks(&tr);
        assert_eq!(fb.len(), 1);
        assert_eq!(media(&fb[0]), 4_000_000_000, "S-sym-IMPL-RTCP-TERMINATE-15① the media SSRC is the stream of the last received packet, not the smallest uplink SSRC");
        twcc_in(&tr, 12, 1_040_000, 900);
        let fb = twcc_feedbacks(&tr);
        assert_eq!(media(&fb[0]), 900, "S-sym-IMPL-RTCP-TERMINATE-15② it follows the stream that is sending now");
        assert!(twcc_feedbacks(&tr).is_empty());
    }

    #[test]
    fn ingress_remb_goes_only_to_a_transport_without_transport_cc() {
        assert_eq!(ingress_remb(3, 5_000_000), None, "S-sym-IMPL-RTCP-TERMINATE-14① a transport that negotiated transport-cc gets no REMB");
        assert_eq!(ingress_remb(0, 5_000_000), Some(5_000_000), "S-sym-IMPL-RTCP-TERMINATE-14② without transport-cc the REMB carries the policy cap");
    }

    #[test]
    fn remb_mantissa() {
        let b = build_remb(2_000_000, &[5]);
        assert_eq!(&b[12..16], b"REMB");
        let exp = b[17] >> 2;
        let mant = (((b[17] & 3) as u64) << 16) | u16::from_be_bytes([b[18], b[19]]) as u64;
        assert_eq!(mant << exp, 2_000_000 >> exp << exp);
    }
}
