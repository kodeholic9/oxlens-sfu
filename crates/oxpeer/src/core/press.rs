// author: kodeholic (powered by Claude)
// spec: v1.14 · SDK:RULE-FLR-ROOM-SWITCH · SDK:IMPL-FLR-BUTTON · SDK:IMPL-AFF-SPEAKING-ROOM · SDK:RULE-PLAT-SERVER · model: claude-opus-5-6
//! 지금 발언이 진행 중인 방 — 발언 방이 사용자에 하나라 진행 중인 발언도 하나다. 누름 · 발언 방 고르기 · talk 입장이 `speaking_busy` 하나를 지난다.
//! 진행 중 = 요청 중(PREQ) · 말하는 중(PERM) · 앱이 그 방으로 옮기는 중(`Head`). 차례 대기(QUEUED) · 놓은 뒤(PREL)는 아니다. 누름 준비(`arming`)는 이 SDK 에 없다.
//! 앱이 고른 방은 `Head` 하나가 든다 — 막는 것이 없으므로 기다리는 쪽은 모두 같은 방이다. 되돌림 · 재구축 되찾기가 떠 있으면 끝난 뒤에 낸다(`sent` 거짓인 동안).

use serde_json::json;
use tokio::sync::oneshot;

use super::Core;
use crate::error::{Category, Error};
use crate::generated::floor_client::{CState, CSub, Cl};
use crate::generated::{aff_client as ac, floor_client as fc};

pub(crate) const BUSY: &str = "STATE_SPEAKING_ROOM_BUSY";

pub(crate) struct Head {
    pub room: String,
    pub sent: bool,
}

pub(crate) fn engaged(cs: CState) -> bool {
    matches!(cs, CState::PREQ | CState::PERM)
}

pub(crate) fn under_way<'a>(rooms: impl Iterator<Item = (&'a str, CState)>, head: Option<&'a str>, target: &str) -> Option<&'a str> {
    let on: Vec<&str> = rooms.filter(|(_, cs)| engaged(*cs)).map(|(r, _)| r).chain(head).collect();
    if on.contains(&target) { None } else { on.first().copied() }
}

pub(crate) fn turn_offered(f: &Cl) -> bool {
    f.cs == CState::QUEUED && f.sub == CSub::GRANTED
}

pub(crate) fn takes_turn(f: &Cl, fx: &[fc::Fx], moving_away: bool) -> bool {
    fx.contains(&fc::Fx::app_granted_queued) && turn_offered(f) && f.want && !moving_away
}

impl Core {
    pub(super) fn speaking_busy(&self, target: &str) -> Option<Error> {
        let on = under_way(self.rooms.values().map(|r| (r.id.as_str(), r.flr.cs)), self.head.as_ref().map(|h| h.room.as_str()), target)?;
        Some(Error { message: Some(format!("방 {on} 의 발언이 진행 중이라 발언 방을 바꿀 수 없다")), details: Some(json!({ "room": on })), ..Error::sdk(BUSY, Category::State) })
    }

    pub(super) fn moving_away(&self, room: &str) -> bool {
        (self.aff.wait != ac::AffWait::NONE && self.aff.want != room) || self.speaking_busy(room).is_some()
    }

    pub(super) fn set_speaking_room(&mut self, room: String, tx: oneshot::Sender<Result<(), Error>>) {
        if !self.rooms.contains_key(&room) {
            let _ = tx.send(Err(Error::sdk("NOT_JOINED", Category::State)));
            return;
        }
        if let Some(e) = self.speaking_busy(&room) {
            let _ = tx.send(Err(e));
            return;
        }
        if self.head.is_none() && self.aff.r#pub == room {
            let _ = tx.send(Ok(()));
            return;
        }
        self.aff_waiters.push(tx);
        if self.head.is_none() {
            self.head = Some(Head { room, sent: false });
            self.head_go();
        }
    }

    pub(super) fn head_go(&mut self) {
        if self.aff.wait != ac::AffWait::NONE {
            return;
        }
        let Some(h) = self.head.as_mut().filter(|h| !h.sent) else { return };
        let room = h.room.clone();
        if !self.rooms.contains_key(&room) {
            self.head_end(&Err(Error::sdk("NOT_JOINED", Category::State)));
            return;
        }
        if self.aff.r#pub == room {
            self.head_end(&Ok(()));
            return;
        }
        h.sent = true;
        let same = self.rooms.get(&room).and_then(|r| r.sfu.clone()) == self.rooms.get(&self.aff.r#pub).and_then(|r| r.sfu.clone());
        self.aff_enter("select", |s| ac::select(s, &room, same), "app");
    }

    pub(super) fn head_end(&mut self, r: &Result<(), Error>) {
        self.head = None;
        for w in self.aff_waiters.drain(..) {
            let _ = w.send(r.clone());
        }
    }
}

#[cfg(test)]
mod press_test {
    use super::*;

    #[test]
    fn a_room_is_under_way_while_it_asks_or_talks_and_not_while_it_waits_or_lets_go() {
        for cs in CState::ALL {
            let on = under_way([("a", *cs), ("b", CState::NOPERM)].into_iter(), None, "b");
            assert_eq!(on, matches!(cs, CState::PREQ | CState::PERM).then_some("a"), "{}", cs.as_str());
            assert_eq!(under_way([("a", *cs), ("b", CState::NOPERM)].into_iter(), None, "a"), None, "진행 중인 그 방은 막지 않는다 · {}", cs.as_str());
        }
    }

    #[test]
    fn the_room_the_app_is_moving_to_is_under_way_too() {
        let rooms = || [("a", CState::QUEUED), ("b", CState::NOPERM), ("c", CState::NOPERM)].into_iter();
        assert_eq!((under_way(rooms(), Some("b"), "a"), under_way(rooms(), Some("b"), "c"), under_way(rooms(), Some("b"), "b")), (Some("b"), Some("b"), None));
    }

    #[test]
    fn a_turn_that_comes_while_moving_away_is_not_taken() {
        let f = Cl { cs: CState::QUEUED, sub: CSub::GRANTED, want: true, ..fc::initial() };
        let came = [fc::Fx::app_granted_queued];
        assert_eq!((takes_turn(&f, &came, false), takes_turn(&f, &came, true)), (true, false));
        assert!(!takes_turn(&f, &[], false), "받지 않고 둔 차례를 뒤의 사건이 저절로 받지 않는다");
        assert!(!takes_turn(&Cl { want: false, ..f.clone() }, &came, false), "놓았으면 받지 않는다");
    }
}
