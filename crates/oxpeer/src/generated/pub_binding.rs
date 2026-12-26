// ★생성 파일 — spec/sdk/gen/binding.py 가 SDK 정의서 원천(areas/pub 의 입구 표 · 효과 표)에서 짓는다. 손으로 고치지 않는다.
// 위(연동규격서)가 지은 PUB 클라 상태기 Rust 판을 SDK 표면에 잇는다 — TS 판 결합과 같은 표 · 위가 효과를 바꾸면 아래 match 가 깨져 짓기가 멈춘다.
// 집행은 부르는 쪽이 plan() 의 목록대로 직접 한다 — 콜백을 주입하지 않는다.
#![allow(dead_code)]
use super::publish_client as F;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PubEvent { DuplexApplied, DuplexFailed, Ended, PublishFailed, Published, }
impl PubEvent {
    pub fn as_str(self) -> &'static str {
        match self { PubEvent::DuplexApplied => "duplexApplied", PubEvent::DuplexFailed => "duplexFailed", PubEvent::Ended => "ended", PubEvent::PublishFailed => "publishFailed", PubEvent::Published => "published", }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PubAction { GateClose, GateOpen, TransceiverInactive, }
impl PubAction {
    pub fn as_str(self) -> &'static str {
        match self { PubAction::GateClose => "gate.close", PubAction::GateOpen => "gate.open", PubAction::TransceiverInactive => "transceiver.inactive", }
    }
}

pub const FED: &[&str] = &["on", "nego", "pubRes", "attach", "off", "revoked", "reregister", "floorOpen", "floorClose", "resumeCheck", "dropServer", "linkLost", "roomGone", "noRoom", "moveOut", "moveIn", "setDuplex", "reqExpired", "setDuplexRes"];
pub const NOT_FED: &[&str] = &[];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effect {
    pub event: Option<PubEvent>,
    pub action: Option<PubAction>,
    pub seam: Option<&'static str>,
}
pub fn effect(f: F::Fx) -> Effect {
    match f {
        F::Fx::app_publishing => Effect { event: Some(PubEvent::Published), action: None, seam: None },
        F::Fx::app_publish_failed => Effect { event: Some(PubEvent::PublishFailed), action: None, seam: None },
        F::Fx::app_revoked => Effect { event: Some(PubEvent::Ended), action: None, seam: None },
        F::Fx::app_stopped => Effect { event: Some(PubEvent::Ended), action: None, seam: None },
        F::Fx::app_duplex => Effect { event: Some(PubEvent::DuplexApplied), action: None, seam: None },
        F::Fx::app_duplex_failed => Effect { event: Some(PubEvent::DuplexFailed), action: None, seam: None },
        F::Fx::track_attach => Effect { event: None, action: Some(PubAction::GateOpen), seam: None },
        F::Fx::track_detach => Effect { event: None, action: Some(PubAction::GateClose), seam: None },
        F::Fx::transceiver_inactive => Effect { event: None, action: Some(PubAction::TransceiverInactive), seam: None },
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub state: F::St,
    pub label: &'static str,
    pub send: Vec<F::Tx>,
    pub seams: Vec<F::Seam>,
    pub timers: Vec<F::TimerName>,
    pub events: Vec<PubEvent>,
    pub actions: Vec<PubAction>,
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
