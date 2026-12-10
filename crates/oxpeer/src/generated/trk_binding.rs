// ★생성 파일 — spec/sdk/gen/binding.py 가 SDK 정의서 원천(areas/trk 의 입구 표 · 효과 표)에서 짓는다. 손으로 고치지 않는다.
// 위(연동규격서)가 지은 TRK 클라 상태기 Rust 판을 SDK 표면에 잇는다 — TS 판 결합과 같은 표 · 위가 효과를 바꾸면 아래 match 가 깨져 짓기가 멈춘다.
// 집행은 부르는 쪽이 plan() 의 목록대로 직접 한다 — 콜백을 주입하지 않는다.
#![allow(dead_code)]
use super::trk_client as F;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrkEvent { Muted, Track, }
impl TrkEvent {
    pub fn as_str(self) -> &'static str {
        match self { TrkEvent::Muted => "muted", TrkEvent::Track => "track", }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrkAction {}
impl TrkAction {
    pub fn as_str(self) -> &'static str {
        match self { }
    }
}

pub const FED: &[&str] = &["trackEvent", "trackState", "snapshot", "storeDrop"];
pub const NOT_FED: &[&str] = &[];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effect {
    pub event: Option<TrkEvent>,
    pub action: Option<TrkAction>,
    pub seam: Option<&'static str>,
}
pub fn effect(f: F::Fx) -> Effect {
    match f {
        F::Fx::app_tracks => Effect { event: Some(TrkEvent::Track), action: None, seam: None },
        F::Fx::app_track_state => Effect { event: Some(TrkEvent::Muted), action: None, seam: None },
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub state: F::St,
    pub label: &'static str,
    pub send: Vec<F::Tx>,
    pub seams: Vec<F::Seam>,
    pub timers: Vec<F::TimerName>,
    pub events: Vec<TrkEvent>,
    pub actions: Vec<TrkAction>,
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
