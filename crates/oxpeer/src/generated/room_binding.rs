// ★생성 파일 — spec/sdk/gen/binding.py 가 SDK 정의서 원천(areas/room 의 입구 표 · 효과 표)에서 짓는다. 손으로 고치지 않는다.
// 위(연동규격서)가 지은 ROOM 클라 상태기 Rust 판을 SDK 표면에 잇는다 — TS 판 결합과 같은 표 · 위가 효과를 바꾸면 아래 match 가 깨져 짓기가 멈춘다.
// 집행은 부르는 쪽이 plan() 의 목록대로 직접 한다 — 콜백을 주입하지 않는다.
#![allow(dead_code)]
use super::room_client as F;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoomEvent { Forced, JoinFailed, Joined, Left, Participants, }
impl RoomEvent {
    pub fn as_str(self) -> &'static str {
        match self { RoomEvent::Forced => "forced", RoomEvent::JoinFailed => "joinFailed", RoomEvent::Joined => "joined", RoomEvent::Left => "left", RoomEvent::Participants => "participants", }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoomAction { RequestAbandon, ResyncAbandon, }
impl RoomAction {
    pub fn as_str(self) -> &'static str {
        match self { RoomAction::RequestAbandon => "request.abandon", RoomAction::ResyncAbandon => "resync.abandon", }
    }
}

pub const FED: &[&str] = &["join", "joinRes", "retryDue", "leave", "leaveRes", "delta", "roomEvent", "snapshot", "subRooms", "downAll", "closeAll", "rejoin", "resumeSnap", "reqExpired"];
pub const NOT_FED: &[&str] = &[];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effect {
    pub event: Option<RoomEvent>,
    pub action: Option<RoomAction>,
    pub seam: Option<&'static str>,
}
pub fn effect(f: F::Fx) -> Effect {
    match f {
        F::Fx::app_joined => Effect { event: Some(RoomEvent::Joined), action: None, seam: None },
        F::Fx::app_join_failed => Effect { event: Some(RoomEvent::JoinFailed), action: None, seam: None },
        F::Fx::app_bug => Effect { event: Some(RoomEvent::JoinFailed), action: None, seam: None },
        F::Fx::app_left => Effect { event: Some(RoomEvent::Left), action: None, seam: None },
        F::Fx::app_members => Effect { event: Some(RoomEvent::Participants), action: None, seam: None },
        F::Fx::app_room_gone => Effect { event: Some(RoomEvent::Forced), action: None, seam: None },
        F::Fx::http_abandon => Effect { event: None, action: Some(RoomAction::ResyncAbandon), seam: None },
        F::Fx::ws_abandon => Effect { event: None, action: Some(RoomAction::RequestAbandon), seam: None },
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub state: F::St,
    pub label: &'static str,
    pub send: Vec<F::Tx>,
    pub seams: Vec<F::Seam>,
    pub timers: Vec<F::TimerName>,
    pub events: Vec<RoomEvent>,
    pub actions: Vec<RoomAction>,
}
pub fn plan(step: F::Step) -> Plan {
    let mut events = Vec::new();
    let mut actions = Vec::new();
    for f in &step.fx {
        let e = effect(*f);
        events.extend(e.event);
        actions.extend(e.action);
    }
    Plan { state: step.s, label: step.label, send: step.out, seams: step.seams, timers: step.start, events, actions }
}
