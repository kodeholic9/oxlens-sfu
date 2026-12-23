// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:RULE-RTCP-NACK-DOWN · 정:RULE-SIM-TICK · model: claude-opus-5-5
//! 하향 NACK 장부 — 다운링크 줄마다 최근 seq 의 재전송 횟수 · 마지막으로 청한 시각 · 키프레임을 청한 때. 재전송 여부(올 키프레임 기다림 · 나이 상한 · seq 마다 상한)와 반복 NACK 셈과 보낼 차례(대기줄 · 차례마다 줄당 2개 — 꺼낼 때 판정)를 한 장부가 정한다. 멈춤은 저장하지 않고 꺼낼 때마다 `rtx_hold` 로 유도한다. 시각은 인자.

use std::collections::{HashSet, VecDeque};

pub const MAX_PER_SEQ: u8 = 10;
pub const REPEAT_GAP_MS: u64 = 100;
pub const SLOTS: usize = 1024;
pub const FRESH_MS: u64 = 2_000;
pub const MAX_AGE_MS: u64 = 2_000;
pub const PER_TURN: usize = 2;
pub const TURN_MS: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    First,
    Repeat,
    Soon,
    Limit,
    Old,
    WaitKey,
}

impl Why {
    pub fn name(self) -> &'static str {
        match self {
            Why::First => "first",
            Why::Repeat => "repeat",
            Why::Soon => "soon",
            Why::Limit => "limit",
            Why::Old => "old",
            Why::WaitKey => "waitKey",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hold {
    #[default]
    NotAsked,
    NotPassed,
    Answered,
    Expired,
    Stale,
    KeyDue,
}

impl Hold {
    pub fn holds(self) -> bool {
        self == Hold::KeyDue
    }

    pub fn name(self) -> &'static str {
        match self {
            Hold::NotAsked => "not_asked",
            Hold::NotPassed => "not_passed",
            Hold::Answered => "answered",
            Hold::Expired => "expired",
            Hold::Stale => "stale",
            Hold::KeyDue => "key_due",
        }
    }
}

pub fn rtx_hold(asked_at: Option<u64>, now: u64, last_pli: u64, last_key: u64, gap: u64) -> Hold {
    let Some(asked_at) = asked_at else { return Hold::NotAsked };
    if last_pli == 0 {
        Hold::NotPassed
    } else if last_key > last_pli {
        Hold::Answered
    } else if now.saturating_sub(last_pli) >= gap {
        Hold::Expired
    } else if now.saturating_sub(asked_at) >= gap {
        Hold::Stale
    } else {
        Hold::KeyDue
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub send: bool,
    pub repeated: bool,
    pub why: Why,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    seq: u16,
    count: u8,
    at: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Ledger {
    cells: Vec<Option<Cell>>,
    pub repeats: u64,
    key_asked_at: Option<u64>,
    judged: Hold,
    queue: VecDeque<u16>,
    queued: HashSet<u16>,
}

#[derive(Debug)]
pub struct Drained<T> {
    pub sent: Vec<(u16, T)>,
    pub refused: Vec<Why>,
}

impl Ledger {
    pub fn enqueue(&mut self, seqs: &[u16]) -> bool {
        let idle = self.queue.is_empty();
        for &s in seqs {
            if self.queued.insert(s) {
                self.queue.push_back(s);
            }
        }
        idle
    }

    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    pub fn drain<T>(&mut self, now: u64, hold: Hold, mut look: impl FnMut(u16) -> Option<(u64, T)>) -> Drained<T> {
        let mut out = Drained { sent: Vec::new(), refused: Vec::new() };
        while out.sent.len() < PER_TURN {
            let Some(seq) = self.queue.pop_front() else { break };
            self.queued.remove(&seq);
            let Some((age, item)) = look(seq) else { continue };
            let st = self.step(seq, now, age, hold);
            if st.send {
                out.sent.push((seq, item));
            } else {
                out.refused.push(st.why);
            }
        }
        out
    }

    pub fn on_key_request(&mut self, now: u64) {
        self.key_asked_at = Some(now);
    }

    pub fn key_asked_at(&self) -> Option<u64> {
        self.key_asked_at
    }

    pub fn judged(&mut self, hold: Hold) -> bool {
        std::mem::replace(&mut self.judged, hold) != hold && hold != Hold::NotAsked
    }

    pub fn on_key_sent(&mut self) {
        self.key_asked_at = None;
    }

    pub fn step(&mut self, seq: u16, now: u64, age_ms: u64, hold: Hold) -> Step {
        if hold.holds() {
            return Step { send: false, repeated: false, why: Why::WaitKey };
        }
        if age_ms > MAX_AGE_MS {
            return Step { send: false, repeated: false, why: Why::Old };
        }
        if self.cells.is_empty() {
            self.cells = vec![None; SLOTS];
        }
        let i = seq as usize % SLOTS;
        let fresh = self.cells[i].filter(|c| c.seq == seq && now.saturating_sub(c.at) <= FRESH_MS);
        let Some(c) = fresh else {
            self.cells[i] = Some(Cell { seq, count: 1, at: now });
            return Step { send: true, repeated: false, why: Why::First };
        };
        if now.saturating_sub(c.at) < REPEAT_GAP_MS {
            return Step { send: false, repeated: false, why: Why::Soon };
        }
        if c.count >= MAX_PER_SEQ {
            return Step { send: false, repeated: false, why: Why::Limit };
        }
        self.cells[i] = Some(Cell { seq, count: c.count + 1, at: now });
        self.repeats += 1;
        Step { send: true, repeated: true, why: Why::Repeat }
    }
}
