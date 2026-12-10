// author: kodeholic (powered by Claude)
// spec: v1.14 · SDK:RULE-PLAT-REC-API · model: claude-opus-5-5
//! 라이브 레코드 통(지점 ① — SDK:RULE-PLAT-REC-API) · ★넘치면 꼬리 읽기로 강등(역압).
//!
//! 기록기는 통이 차면 그 통에 더 보내지 않고(`degraded = (넘친 첫 순번, 그때 열린 파트)`) 보낼 손잡이를 놓는다 — 기록기 · 다른 통은 막히지 않는다.
//! 통 쪽은 버퍼에 남은 것을 다 꺼낸 뒤 손잡이가 닫힌 것을 보고, 넘친 첫 순번부터 그 파트를 처음부터 다시 읽는다(닫힌 청크까지 —
//! 쓰는 중인 청크는 길이 자리가 아직 비어 있어 거기서 멈추고 tick 마다 다시 본다). 순번으로 앞 것을 거른다. 기록기가 닫히고 마지막 파트에 Footer 가 있으면 끝.
//! ★닫는 중인 청크도 같다 — 기록기(`mcap` 0.26)는 바깥 길이 · 청크 머리를 `!0` 으로 먼저 적고 닫을 때 되돌아가 고쳐 쓰므로, 바깥 길이는 고쳐졌는데
//! 안쪽 레코드 길이(`compressed_size`)는 아직 `!0` 인 순간이 읽힌다. 그 길이가 넘치거나 청크 몸보다 크면 오류가 아니라 「아직 없음」 —
//! 오프셋을 그 청크 앞에 두고 다음 tick 에 다시 본다(SDK:RULE-PLAT-REC-API 역압 · context 202611/20261118d).

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc;

use super::{Channel, Record};

const MAGIC: &[u8; 8] = b"\x89MCAP0\r\n";
const OP_FOOTER: u8 = 0x02;
const OP_CHANNEL: u8 = 0x04;
const OP_MESSAGE: u8 = 0x05;
const OP_CHUNK: u8 = 0x06;

#[derive(Default)]
pub(crate) struct Shared {
    pub(crate) state: Mutex<SubState>,
}

#[derive(Default)]
pub(crate) struct SubState {
    pub(crate) raw: Option<(PathBuf, String)>,
    pub(crate) tick: Duration,
    pub(crate) degraded: Option<(u32, u32)>,
    pub(crate) stopped: bool,
    pub(crate) closed: bool,
}

pub struct Records {
    rx: mpsc::Receiver<Record>,
    shared: Arc<Shared>,
    tail: Option<Tail>,
}

impl Records {
    pub(crate) fn new(rx: mpsc::Receiver<Record>, shared: Arc<Shared>) -> Records {
        Records { rx, shared, tail: None }
    }

    pub async fn next(&mut self) -> Option<Record> {
        loop {
            if let Some(t) = self.tail.as_mut() {
                return t.next(&self.shared).await;
            }
            if let Some(r) = self.rx.recv().await {
                return Some(r);
            }
            let st = self.shared.state.lock().ok()?;
            let (Some((from, part)), Some((dir, id))) = (st.degraded, st.raw.clone()) else { return None };
            let tick = st.tick.max(Duration::from_millis(20));
            drop(st);
            self.tail = Some(Tail { dir, id, from, part, cur: None, buf: VecDeque::new(), tick });
        }
    }

    pub fn degraded(&self) -> bool {
        self.tail.is_some()
    }

    pub fn stopped(&self) -> bool {
        self.shared.state.lock().map(|s| s.stopped).unwrap_or(false)
    }
}

struct Tail {
    dir: PathBuf,
    id: String,
    from: u32,
    part: u32,
    cur: Option<TailPart>,
    buf: VecDeque<Record>,
    tick: Duration,
}

impl Tail {
    async fn next(&mut self, shared: &Shared) -> Option<Record> {
        loop {
            if let Some(r) = self.buf.pop_front() {
                return Some(r);
            }
            let path = self.dir.join(format!("{}-{:04}.mcap", self.id, self.part));
            if self.cur.is_none() && path.exists() {
                self.cur = Some(TailPart { path: path.clone(), off: 0, topics: HashMap::new(), done: false });
            }
            if let Some(c) = self.cur.as_mut() {
                if c.poll(self.from, &mut self.buf).is_err() {
                    return None;
                }
                if !self.buf.is_empty() {
                    continue;
                }
                if c.done {
                    self.part += 1;
                    self.cur = None;
                    let next = self.dir.join(format!("{}-{:04}.mcap", self.id, self.part));
                    if next.exists() {
                        continue;
                    }
                }
            }
            if shared.state.lock().map(|s| s.closed).unwrap_or(true) && self.cur.as_ref().is_none_or(|c| c.done) {
                let next = self.dir.join(format!("{}-{:04}.mcap", self.id, self.part));
                if !next.exists() {
                    return None;
                }
                continue;
            }
            tokio::time::sleep(self.tick).await;
        }
    }
}

struct TailPart {
    path: PathBuf,
    off: u64,
    topics: HashMap<u16, Channel>,
    done: bool,
}

impl TailPart {
    fn poll(&mut self, from: u32, out: &mut VecDeque<Record>) -> std::io::Result<()> {
        let mut f = File::open(&self.path)?;
        f.seek(SeekFrom::Start(self.off))?;
        let mut b = Vec::new();
        f.read_to_end(&mut b)?;
        let mut at = 0usize;
        if self.off == 0 {
            if b.len() < MAGIC.len() {
                return Ok(());
            }
            if &b[..8] != MAGIC {
                return Err(std::io::Error::other("MCAP 매직이 아니다"));
            }
            at = 8;
        }
        while let Some((op, body, next)) = record_at(&b, at) {
            match op {
                OP_CHUNK => {
                    if !self.chunk(body, from, out)? {
                        break;
                    }
                }
                OP_FOOTER => {
                    self.done = true;
                    at = next;
                    break;
                }
                _ => self.one(op, body, from, out),
            }
            at = next;
        }
        self.off += at as u64;
        Ok(())
    }

    fn chunk(&mut self, body: &[u8], from: u32, out: &mut VecDeque<Record>) -> std::io::Result<bool> {
        let bad = || std::io::Error::other("청크 꼴");
        let n = u32::from_le_bytes(body.get(28..32).ok_or_else(bad)?.try_into().map_err(|_| bad())?) as usize;
        if n != 0 {
            return Err(std::io::Error::other("압축 청크는 꼬리 읽기 밖"));
        }
        let at = 32 + n;
        let len = u64::from_le_bytes(body.get(at..at + 8).ok_or_else(bad)?.try_into().map_err(|_| bad())?);
        let Some(end) = usize::try_from(len).ok().and_then(|l| (at + 8).checked_add(l)).filter(|&e| e <= body.len()) else {
            return Ok(false);
        };
        let recs = &body[at + 8..end];
        let mut i = 0;
        while let Some((op, b, next)) = record_at(recs, i) {
            self.one(op, b, from, out);
            i = next;
        }
        Ok(true)
    }

    fn one(&mut self, op: u8, body: &[u8], from: u32, out: &mut VecDeque<Record>) {
        match op {
            OP_CHANNEL if body.len() >= 8 => {
                let id = u16::from_le_bytes([body[0], body[1]]);
                let n = u32::from_le_bytes([body[4], body[5], body[6], body[7]]) as usize;
                if let Some(t) = 8usize.checked_add(n).and_then(|e| body.get(8..e)).and_then(|t| std::str::from_utf8(t).ok()).and_then(Channel::parse) {
                    self.topics.insert(id, t);
                }
            }
            OP_MESSAGE if body.len() >= 22 => {
                let id = u16::from_le_bytes([body[0], body[1]]);
                let seq = u32::from_le_bytes([body[2], body[3], body[4], body[5]]);
                let t = u64::from_le_bytes(body[6..14].try_into().unwrap_or([0; 8]));
                if (seq.wrapping_sub(from) as i32) < 0 {
                    return;
                }
                if let Some(ch) = self.topics.get(&id) {
                    out.push_back(Record { sequence: seq, log_time: t, channel: ch.clone(), data: body[22..].to_vec() });
                }
            }
            _ => {}
        }
    }
}

fn record_at(b: &[u8], at: usize) -> Option<(u8, &[u8], usize)> {
    let op = *b.get(at)?;
    let len = u64::from_le_bytes(b.get(at + 1..at + 9)?.try_into().ok()?);
    let end = (at as u64 + 9).checked_add(len)?;
    if end > b.len() as u64 {
        return None;
    }
    Some((op, &b[at + 9..end as usize], end as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(op: u8, body: &[u8]) -> Vec<u8> {
        [&[op][..], &(body.len() as u64).to_le_bytes(), body].concat()
    }

    fn channel(id: u16, topic: &str) -> Vec<u8> {
        rec(OP_CHANNEL, &[&id.to_le_bytes()[..], &0u16.to_le_bytes(), &(topic.len() as u32).to_le_bytes(), topic.as_bytes()].concat())
    }

    fn message(id: u16, seq: u32) -> Vec<u8> {
        rec(OP_MESSAGE, &[&id.to_le_bytes()[..], &seq.to_le_bytes(), &u64::from(seq).to_le_bytes(), &0u64.to_le_bytes(), b"x"].concat())
    }

    fn chunk(recs: &[u8], inner: u64) -> Vec<u8> {
        let head = [&0u64.to_le_bytes()[..], &0u64.to_le_bytes(), &(recs.len() as u64).to_le_bytes(), &0u32.to_le_bytes(), &0u32.to_le_bytes()].concat();
        rec(OP_CHUNK, &[&head[..], &inner.to_le_bytes(), recs].concat())
    }

    fn part(name: &str, bytes: &[u8]) -> TailPart {
        let path = std::env::temp_dir().join(format!("oxpeer-live-{name}-{}.mcap", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        TailPart { path, off: 0, topics: HashMap::new(), done: false }
    }

    fn seqs(out: &VecDeque<Record>) -> Vec<u32> {
        out.iter().map(|r| r.sequence).collect()
    }

    #[test]
    fn a_closing_chunk_is_read_on_the_next_tick_not_an_error() {
        let r1 = [channel(1, "rtp/7"), message(1, 1)].concat();
        let first = chunk(&r1, r1.len() as u64);
        let recs = [message(1, 2), message(1, 3)].concat();
        let done = chunk(&recs, recs.len() as u64);
        let closed_at = (MAGIC.len() + first.len()) as u64;
        let whole = [&MAGIC[..], &first, &done].concat();
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("placeholder", [&MAGIC[..], &first, &chunk(&recs, !0)].concat()),
            ("overflow", [&MAGIC[..], &first, &chunk(&recs, u64::MAX - 30)].concat()),
            ("longer", [&MAGIC[..], &first, &chunk(&recs, recs.len() as u64 + 100)].concat()),
            ("half", whole[..whole.len() - 7].to_vec()),
        ];
        for (name, bytes) in cases {
            let mut p = part(name, &bytes);
            let mut out = VecDeque::new();
            p.poll(0, &mut out).unwrap_or_else(|e| panic!("{name} — 닫는 중인 청크가 오류가 됐다: {e}"));
            assert_eq!(seqs(&out), vec![1], "{name} — 닫힌 청크만 낸다");
            assert_eq!(p.off, closed_at, "{name} — 오프셋은 닫는 중인 청크 앞에 선다");
            p.poll(0, &mut out).unwrap();
            assert_eq!((seqs(&out), p.off), (vec![1], closed_at), "{name} — 다시 봐도 아직 없음 · 겹쳐 내지 않는다");
            std::fs::write(&p.path, &whole).unwrap();
            p.poll(0, &mut out).unwrap();
            assert_eq!(seqs(&out), vec![1, 2, 3], "{name} — 다 적힌 다음 tick 에 그 청크를 읽는다");
            assert_eq!(p.off, whole.len() as u64);
            let _ = std::fs::remove_file(&p.path);
        }
    }
}
