// ★생성 파일 — spec/sdk/gen/binding.py 가 SDK 정의서 원천(areas/link 의 입구 표 · 효과 표)에서 짓는다. 손으로 고치지 않는다.
// 위(연동규격서)가 지은 LINK 클라 상태기 Rust 판을 SDK 표면에 잇는다 — TS 판 결합과 같은 표 · 위가 효과를 바꾸면 아래 match 가 깨져 짓기가 멈춘다.
// 집행은 부르는 쪽이 plan() 의 목록대로 직접 한다 — 콜백을 주입하지 않는다.
#![allow(dead_code)]
use super::link_client as F;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkEvent { Link, }
impl LinkEvent {
    pub fn as_str(self) -> &'static str {
        match self { LinkEvent::Link => "link", }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkAction { DcReopen, PeerClose, SdpRestart, }
impl LinkAction {
    pub fn as_str(self) -> &'static str {
        match self { LinkAction::DcReopen => "dc.reopen", LinkAction::PeerClose => "peer.close", LinkAction::SdpRestart => "sdp.restart", }
    }
}

pub const FED: &[&str] = &["iceDisc", "iceBack", "waitOver", "linkEvent", "online", "hbRes", "restartRes", "applyTimeout", "applied", "assocLost", "dcClosed", "reopened", "rebuilt", "negoRes", "mlineEvent", "stable", "revive", "closeAll", "roomLeft", "repair", "epochChanged", "pubLost", "renego", "tableCarried", "serverIce"];
pub const NOT_FED: &[&str] = &[];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effect {
    pub event: Option<LinkEvent>,
    pub action: Option<LinkAction>,
    pub seam: Option<&'static str>,
}
pub fn effect(f: F::Fx) -> Effect {
    match f {
        F::Fx::app_link_ok => Effect { event: Some(LinkEvent::Link), action: None, seam: None },
        F::Fx::app_link_shaky => Effect { event: Some(LinkEvent::Link), action: None, seam: None },
        F::Fx::app_link_reviving => Effect { event: Some(LinkEvent::Link), action: None, seam: None },
        F::Fx::app_link_rebuilding => Effect { event: Some(LinkEvent::Link), action: None, seam: None },
        F::Fx::app_link_blocked => Effect { event: Some(LinkEvent::Link), action: None, seam: None },
        F::Fx::app_link_failed => Effect { event: Some(LinkEvent::Link), action: None, seam: None },
        F::Fx::conn_close => Effect { event: None, action: Some(LinkAction::PeerClose), seam: None },
        F::Fx::dc_reopen => Effect { event: None, action: Some(LinkAction::DcReopen), seam: None },
        F::Fx::sdp_restart => Effect { event: None, action: Some(LinkAction::SdpRestart), seam: None },
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub state: F::St,
    pub label: &'static str,
    pub send: Vec<F::Tx>,
    pub seams: Vec<F::Seam>,
    pub timers: Vec<F::TimerName>,
    pub events: Vec<LinkEvent>,
    pub actions: Vec<LinkAction>,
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
