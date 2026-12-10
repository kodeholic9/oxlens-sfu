// ★생성 파일 — spec/sdk/gen/binding.py 가 SDK 정의서 원천(areas/flr 의 입구 표 · 효과 표)에서 짓는다. 손으로 고치지 않는다.
// 위(연동규격서)가 지은 FLR 클라 상태기 Rust 판을 SDK 표면에 잇는다 — TS 판 결합과 같은 표 · 위가 효과를 바꾸면 아래 match 가 깨져 짓기가 멈춘다.
// 집행은 부르는 쪽이 plan() 의 목록대로 직접 한다 — 콜백을 주입하지 않는다.
#![allow(dead_code)]
use super::floor_client as F;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PttEvent { Denied, Granted, Queued, Revoked, Speaker, State, }
impl PttEvent {
    pub fn as_str(self) -> &'static str {
        match self { PttEvent::Denied => "denied", PttEvent::Granted => "granted", PttEvent::Queued => "queued", PttEvent::Revoked => "revoked", PttEvent::Speaker => "speaker", PttEvent::State => "state", }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PttAction { PlaybackRender, }
impl PttAction {
    pub fn as_str(self) -> &'static str {
        match self { PttAction::PlaybackRender => "playback.render", }
    }
}

pub const FED: &[&str] = &["press", "release", "intent", "queuePosition", "rtpTx", "rtpRx", "pubSelect", "pubAway", "leave", "join", "down", "dcDown", "dcUp", "expire", "receive"];
pub const NOT_FED: &[&str] = &[];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effect {
    pub event: Option<PttEvent>,
    pub action: Option<PttAction>,
    pub seam: Option<&'static str>,
}
pub fn effect(f: F::Fx) -> Effect {
    match f {
        F::Fx::media_render => Effect { event: None, action: Some(PttAction::PlaybackRender), seam: None },
        F::Fx::app_granted => Effect { event: Some(PttEvent::Granted), action: None, seam: None },
        F::Fx::app_granted_queued => Effect { event: Some(PttEvent::Granted), action: None, seam: None },
        F::Fx::app_denied => Effect { event: Some(PttEvent::Denied), action: None, seam: None },
        F::Fx::app_queued => Effect { event: Some(PttEvent::Queued), action: None, seam: None },
        F::Fx::app_revoked => Effect { event: Some(PttEvent::Revoked), action: None, seam: None },
        F::Fx::app_speaker => Effect { event: Some(PttEvent::Speaker), action: None, seam: None },
        F::Fx::app_speaker_none => Effect { event: Some(PttEvent::Speaker), action: None, seam: None },
        F::Fx::app_request_timeout => Effect { event: Some(PttEvent::State), action: None, seam: None },
        F::Fx::app_queue_timeout => Effect { event: Some(PttEvent::State), action: None, seam: None },
        F::Fx::app_grant_expired => Effect { event: Some(PttEvent::State), action: None, seam: None },
        F::Fx::app_floor_unreliable => Effect { event: Some(PttEvent::State), action: None, seam: None },
        F::Fx::app_floor_reliable => Effect { event: Some(PttEvent::State), action: None, seam: None },
        F::Fx::mic_close => Effect { event: None, action: None, seam: Some("PUB") },
        F::Fx::mic_open => Effect { event: None, action: None, seam: Some("PUB") },
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub state: F::Cl,
    pub label: &'static str,
    pub send: Vec<F::Tx>,
    pub ack: Vec<F::Ack>,
    pub routed: Vec<F::Fx>,
    pub timers: Vec<F::TimerName>,
    pub events: Vec<PttEvent>,
    pub actions: Vec<PttAction>,
}
pub fn plan(step: F::Step) -> Plan {
    let mut events = Vec::new();
    let mut actions = Vec::new();
    let mut routed = Vec::new();
    for f in &step.fx {
        let e = effect(*f);
        if e.seam.is_some() {
            routed.push(*f);
        }
        events.extend(e.event);
        actions.extend(e.action);
    }
    Plan { state: step.s, label: step.label, send: step.out, ack: step.ack, routed, timers: step.start, events, actions }
}
