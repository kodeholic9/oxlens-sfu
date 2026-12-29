// author: kodeholic (powered by Claude)
// spec: v1.14 · SDK:IMPL-SES-API · SDK:IMPL-SES-EVENTS · SDK:IMPL-SES-CLOCK · 연:DEV-SES-TOKEN-PROVIDER · 연:DEV-SES-GIVE-UP-CLOSES · model: claude-opus-5-6
//! 세션 — 입구 표 · 효과 표 · 이음매 · 시계(SDK:IMPL-SES-API · SDK:IMPL-SES-EVENTS · SDK:IMPL-SES-CLOCK).
//! 절차는 위 세션 클라 상태기(generated/session_client) · 이벤트는 결합(generated/session_binding)이 정한다.
//! 토큰은 앱이 맡긴 함수로 구한다 — 부르는 중이면 함께 기다린다(연:DEV-SES-TOKEN-PROVIDER) · 세션이 끝나면 놓는 절차는 `release` 하나다(연:DEV-SES-GIVE-UP-CLOSES).

use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use super::{Cmd, Core, Tk};
use crate::api::{Event, Health, LinkState, SessionInfo, SessionState};
use crate::error::{Category, Error};
use crate::generated::ws_wire::{BindReq, Op, ResumeReq};
use crate::generated::{room_client as rc, sdk_defaults as dflt, session_binding as sb, session_client as sc};
use crate::sig::{Outcome, Purpose};

pub(crate) const TOKEN_REFUSED: &str = "TOKEN_REFUSED";
pub(crate) const TOKEN_FAILED: &str = "TOKEN_FAILED";
const CODE_TOKEN_EXPIRED: i64 = 2003;

pub(crate) struct TokenCall {
    seq: u64,
    session: bool,
    waiters: Vec<oneshot::Sender<Result<String, Error>>>,
    _task: AbortOnDrop,
}

enum TokenWaiter {
    Session,
    Http(oneshot::Sender<Result<String, Error>>),
}

struct AbortOnDrop(AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn token_limit() -> Duration {
    Duration::from_millis(sc::timer_ms(sc::TimerName::TToken).unwrap_or(10_000) as u64)
}

fn token_fault(name: &str, message: Option<String>) -> Error {
    Error { message, ..Error::sdk(name, Category::Auth) }
}

pub(crate) async fn fresh_token(cmd: &mpsc::UnboundedSender<Cmd>, used: String) -> Result<String, Error> {
    let (tx, rx) = oneshot::channel();
    if cmd.send(Cmd::FreshToken(used, tx)).is_err() {
        return Err(Error::closed("CLOSED"));
    }
    match tokio::time::timeout(token_limit(), rx).await {
        Ok(Ok(r)) => r,
        _ => Err(token_fault(TOKEN_FAILED, None)),
    }
}

impl Core {

    pub(super) fn connect(&mut self, tx: oneshot::Sender<Result<(), Error>>) {
        if self.ses.cs == sc::Conn::ACTIVE {
            let _ = tx.send(Ok(()));
            return;
        }
        self.connect_waiters.push(tx);
        self.closing = false;
        if self.ses.cs == sc::Conn::DISCONNECTED {
            self.failure = None;
        }
        let s = sc::connect(&self.ses);
        if s.is_some() {
            self.ses_step("connect", s, "app");
        }
    }

    pub(super) fn drop_fault(&self) -> Error {
        Error::closed(if self.closing { "CLOSED" } else { "TRANSPORT" })
    }

    pub(super) fn close_for_app(&mut self) {
        self.closing = true;
        self.reason = None;
        self.failure = None;
        let s = sc::disconnect(&self.ses);
        if s.is_some() {
            self.ses_step("disconnect", s, "app");
        } else {
            self.release();
        }
    }

    fn release(&mut self) {
        self.fetching = None;
        self.timers.stop_where(|t| *t != Tk::LogStat);
        for (_, tx) in self.parked.drain(..) {
            let _ = tx.send(Err(Error::closed("CLOSED")));
        }
        self.pub_forget_all();
        self.pub_mids.clear();
        self.rooms.clear();
        self.links.clear();
        self.jitter_rooms.clear();
        self.jobs.clear();
        self.talk_sources.clear();
        self.aff = crate::generated::aff_client::initial();
        let why = self.drop_fault();
        for tx in self.aff_waiters.drain(..) {
            let _ = tx.send(Err(why.clone()));
        }
        self.join_mode = None;
        self.sync_outs();
        self.rebuild_routes();
    }


    fn token_call(&mut self) -> TokenCall {
        self.token_seq += 1;
        let (seq, provider, cmd) = (self.token_seq, self.provider.clone(), self.cmd_tx.clone());
        let call = tokio::spawn(async move { provider.call().await });
        let inner = AbortOnDrop(call.abort_handle());
        let task = tokio::spawn(async move {
            let _inner = inner;
            let answer = match call.await {
                Ok(Ok(t)) => Ok(t),
                Ok(Err(e)) => Err(e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let _ = cmd.send(Cmd::TokenAnswer(seq, answer));
        });
        TokenCall { seq, session: false, waiters: Vec::new(), _task: AbortOnDrop(task.abort_handle()) }
    }

    fn ask_token(&mut self, who: TokenWaiter) {
        let mut call = match self.fetching.take() {
            Some(c) => c,
            None => self.token_call(),
        };
        match who {
            TokenWaiter::Session => call.session = true,
            TokenWaiter::Http(tx) => call.waiters.push(tx),
        }
        self.fetching = Some(call);
    }

    pub(super) fn token_answer(&mut self, seq: u64, answer: Result<Option<String>, String>) {
        if self.fetching.as_ref().is_none_or(|c| c.seq != seq) {
            return;
        }
        let Some(mut call) = self.fetching.take() else { return };
        self.timers.stop(&Tk::TokenLimit);
        let got = match answer {
            Ok(Some(t)) if !t.is_empty() => Ok(t),
            Ok(Some(_)) => Err(token_fault(TOKEN_FAILED, None)),
            Ok(None) => Err(token_fault(TOKEN_REFUSED, None)),
            Err(why) => Err(token_fault(TOKEN_FAILED, Some(why))),
        };
        if let Ok(t) = &got {
            self.token.clone_from(t);
        }
        for w in call.waiters.drain(..) {
            let _ = w.send(got.clone());
        }
        if !call.session {
            return;
        }
        let (tok, end, cause) = match got {
            Ok(_) => (sc::Token::VALID, false, "token".to_string()),
            Err(e) => {
                let r = (sc::Token::NONE, e.name == TOKEN_REFUSED, e.name.clone());
                self.token_failed(e);
                r
            }
        };
        let s = sc::token_res(&self.ses, tok, end);
        if s.is_some() {
            self.ses_step("tokenRes", s, &cause);
        }
    }

    pub(super) fn fresh_token_ask(&mut self, used: &str, tx: oneshot::Sender<Result<String, Error>>) {
        if !self.token.is_empty() && self.token != used {
            let _ = tx.send(Ok(self.token.clone()));
            return;
        }
        let fresh = self.fetching.is_none();
        self.ask_token(TokenWaiter::Http(tx));
        if fresh {
            self.timers.start(Tk::TokenLimit, token_limit());
        }
    }

    pub(super) fn token_limit_due(&mut self) {
        if self.fetching.as_ref().is_some_and(|c| !c.session) {
            self.fetching = None;
        }
    }

    fn token_failed(&mut self, e: Error) {
        self.reason = Some((0, e.name.clone()));
        self.failure = Some(e);
    }


    pub(super) fn ses_step(&mut self, entry: &'static str, step: Option<sc::Step>, cause: &str) -> bool {
        let Some(step) = step else {
            self.impossible("SES", "session", self.ses.cs.as_str(), entry);
            return false;
        };
        let prev = self.ses.clone();
        let resumed = step.fx.contains(&sc::Fx::app_resumed);
        let plan = sb::plan(step);
        self.ses = plan.state.clone();
        self.record("SES", "session", prev.cs.as_str(), self.ses.cs.as_str(), plan.label, cause);
        for tx in &plan.send {
            self.ses_send(tx);
        }
        self.sock_follow(&prev);
        let up = self.ses.cs == sc::Conn::ACTIVE && prev.cs != sc::Conn::ACTIVE;
        let over = self.ses.cs == sc::Conn::DISCONNECTED && prev.cs != sc::Conn::DISCONNECTED;
        let mut ended = std::mem::take(&mut self.ended);
        if up {
            self.sig.session_up(resumed, &mut ended);
        }
        if over {
            self.sig.session_end(&mut ended);
        }
        self.ended = ended;
        self.watch_requests();
        self.ses_clock(entry, &prev, &plan.timers);
        for sm in &plan.seams {
            self.ses_seam(sm.fx);
        }
        if over {
            self.release();
        }
        if up {
            self.reason = None;
            self.failure = None;
        }
        self.surface();
        if up {
            for tx in self.connect_waiters.drain(..) {
                let _ = tx.send(Ok(()));
            }
        }
        for a in &plan.actions {
            match a {
                sb::SessionAction::TokenProvider => self.ask_token(TokenWaiter::Session),
            }
        }
        for e in &plan.events {
            match e {
                sb::SessionEvent::Session => {
                    if over && entry != "disconnect" && prev.est {
                        self.tell_closed(entry);
                    }
                }
                sb::SessionEvent::Closed => self.tell_closed(entry),
                sb::SessionEvent::Rebuilt => self.emit(Event::Rebuilt),
            }
        }
        if up {
            for (room, tx) in std::mem::take(&mut self.parked) {
                self.join(room, tx);
            }
            let servers: Vec<String> = self.links.keys().cloned().collect();
            for s in servers {
                self.link_session_back(&s);
            }
        }
        if over {
            let fault = self.failure.clone().unwrap_or_else(|| Error::closed(if entry == "expire" { "BACKOFF_EXHAUSTED" } else { "CLOSED" }));
            for tx in self.connect_waiters.drain(..) {
                let _ = tx.send(Err(fault.clone()));
            }
        }
        true
    }

    fn sock_follow(&mut self, prev: &sc::St) {
        let mut ended = std::mem::take(&mut self.ended);
        if self.ses.sock == sc::Sock::OPENING && prev.sock != sc::Sock::OPENING {
            let tx = self.sock_tx.clone();
            self.sig.connect(&tx, &mut ended);
        }
        if self.ses.sock == sc::Sock::CLOSED && prev.sock != sc::Sock::CLOSED {
            self.sig.close(&mut ended);
        }
        self.ended = ended;
    }

    fn ses_send(&mut self, tx: &sc::Tx) {
        match tx {
            sc::Tx::Bind { session_id, .. } => {
                let req = BindReq {
                    token: Some(self.token.clone()),
                    session_id: session_id.and_then(|id| self.sids.str(id).map(str::to_string)),
                    client_ver: None,
                    pc_mode: Some(crate::generated::ws_wire::PcMode::V1pc),
                    source_tag: Some(true),
                };
                self.request(Op::Bind, super::to_body(&req), Purpose::Bind);
            }
            sc::Tx::Resume => self.request(Op::Resume, super::to_body(&ResumeReq {}), Purpose::Resume),
            sc::Tx::Heartbeat => self.request(Op::Heartbeat, Value::Null, Purpose::Heartbeat),
            sc::Tx::Leave => {
                let mut ended = std::mem::take(&mut self.ended);
                self.sig.send_leave(&mut ended);
                self.ended = ended;
            }
        }
    }


    pub(super) fn sock_open(&mut self, sgen: u64) {
        if !self.sig.opened(sgen) {
            return;
        }
        let s = sc::sock_open(&self.ses);
        self.ses_step("sockOpen", s, "ws.open");
    }

    pub(super) fn sock_closed(&mut self, sgen: u64) {
        let mut ended = std::mem::take(&mut self.ended);
        let r = self.sig.closed(sgen, &mut ended);
        self.ended = ended;
        let Some(leave) = r else { return };
        self.dropped(leave);
    }

    pub(super) fn sock_cut(&mut self) {
        let mut ended = std::mem::take(&mut self.ended);
        self.sig.close(&mut ended);
        self.ended = ended;
        self.dropped(None);
    }

    fn dropped(&mut self, leave: Option<Value>) {
        let code = leave.as_ref().and_then(|b| b.get("code")).and_then(Value::as_u64).unwrap_or(0) as u16;
        let name = leave.as_ref().and_then(|b| b.get("name")).and_then(Value::as_str).unwrap_or("TRANSPORT").to_string();
        self.reason = Some((code, name.clone()));
        self.failure = Some(if leave.is_some() { Error::coded(code, &name, Category::Closed, false) } else { Error::closed("TRANSPORT") });
        let s = sc::drop(&self.ses, i64::from(code));
        self.ses_step("drop", Some(s), "ws.close");
    }

    pub(super) fn bind_reply(&mut self, o: Outcome) {
        let (ok, body) = match o {
            Outcome::Ok(b) => (true, b),
            Outcome::Fail(b) => (false, b),
            _ => return,
        };
        let code = if ok { 0 } else { body.get("code").and_then(Value::as_i64).unwrap_or(5003) };
        let sid = if ok { body.get("session_id").and_then(Value::as_str).unwrap_or("").to_string() } else { String::new() };
        let m = sc::BindResMsg {
            code,
            part: if ok { sc::Part::res } else { sc::Part::fail },
            heartbeat_interval: body.get("heartbeat_interval").and_then(Value::as_i64).unwrap_or(0),
            pc_mode: if body.get("pc_mode").and_then(Value::as_str) == Some("1pc") { sc::PcMode::V1pc } else { sc::PcMode::V2pc },
            resume_window_ms: body.get("resume_window_ms").and_then(Value::as_i64).unwrap_or(0),
            session_id: if ok { self.sids.id(&sid) } else { 0 },
        };
        if ok {
            self.user_id = body.get("user_id").and_then(Value::as_str).map(str::to_string);
            self.session_id = Some(sid);
            self.log.bind(self.session_id.as_deref(), self.user_id.as_deref());
        } else if code != CODE_TOKEN_EXPIRED {
            self.failure = Some(Error::from_failure(&body));
            self.reason = Some((0, "BIND_FAILED".into()));
        } else if self.ses.asked {
            self.token_failed(token_fault(TOKEN_FAILED, None));
        }
        let s = sc::bind_res(&self.ses, &m);
        self.ses_step("bindRes", s, if ok { "BIND.res" } else { "BIND.fail" });
    }

    pub(super) fn resume_reply(&mut self, o: Outcome) {
        let ok = match o {
            Outcome::Ok(b) => {
                self.resume_body = Some(b);
                true
            }
            Outcome::Fail(_) => false,
            _ => return,
        };
        let s = sc::resume_res(&self.ses, &sc::ResumeResMsg { part: if ok { sc::Part::res } else { sc::Part::fail } });
        self.ses_step("resumeRes", s, if ok { "RESUME.res" } else { "RESUME.fail" });
        self.resume_body = None;
    }


    fn ses_clock(&mut self, entry: &str, prev: &sc::St, start: &[sc::TimerName]) {
        let armed = sc::armed(&self.ses);
        for t in sc::TimerName::ALL {
            let tk = Tk::Ses(*t);
            if !armed.contains(t) {
                self.timers.stop(&tk);
                continue;
            }
            if start.contains(t) || !self.timers.armed(&tk) {
                let ms = self.ses_ms(*t);
                self.timers.start(tk, Duration::from_millis(ms));
            }
        }
        if entry == "drop" && prev.hb {
            self.dropped_at = Some(Instant::now());
        }
        if self.ses.cs != sc::Conn::ACTIVE {
            self.timers.stop(&Tk::WsProbe);
        }
        self.ses_window_arm();
    }

    fn ses_ms(&self, t: sc::TimerName) -> u64 {
        let s = &self.ses;
        match t {
            sc::TimerName::THb if s.hb_ms > 0 => s.hb_ms as u64,
            sc::TimerName::Backoff => {
                let w = sc::LADDER.waits;
                let i = (s.tries.max(0) as usize).min(w.len() - 1);
                let jitter = if s.tries >= sc::LADDER.jitter_from - 1 { rand_below(sc::LADDER.jitter_ms as u64) } else { 0 };
                w[i] as u64 + jitter
            }
            _ => sc::timer_ms(t).unwrap_or(10_000) as u64,
        }
    }

    pub(super) fn ses_expired(&mut self, t: sc::TimerName) {
        if t == sc::TimerName::TBind {
            self.reason = Some((0, "BIND_TIMEOUT".into()));
            self.failure = Some(Error::closed("BIND_TIMEOUT"));
        }
        if t == sc::TimerName::TToken {
            self.fetching = None;
            self.timers.stop(&Tk::TokenLimit);
            self.token_failed(token_fault(TOKEN_FAILED, None));
        }
        let s = sc::expire(&self.ses, t);
        self.ses_step("expire", s, "timer");
    }

    fn ses_window_arm(&mut self) {
        if self.ses.cs != sc::Conn::RESUMING || self.ses.late {
            self.timers.stop(&Tk::Window);
            return;
        }
        if self.timers.armed(&Tk::Window) {
            return;
        }
        let win = Duration::from_millis(if self.ses.win_ms > 0 { self.ses.win_ms as u64 } else { 60_000 });
        let since = self.dropped_at.map(|t| t.elapsed()).unwrap_or_default();
        self.timers.start(Tk::Window, win.saturating_sub(since));
    }

    pub(super) fn ses_window(&mut self) {
        let s = sc::late(&self.ses);
        self.ses_step("late", s, "clock");
    }


    pub(super) fn ws_probe(&mut self) -> bool {
        if self.ses.cs != sc::Conn::ACTIVE {
            return false;
        }
        if self.timers.armed(&Tk::WsProbe) {
            return true;
        }
        self.probe_since = Some(Instant::now());
        self.request(Op::Heartbeat, Value::Null, Purpose::Heartbeat);
        self.timers.start(Tk::WsProbe, Duration::from_millis(dflt::WS_PROBE_TIMEOUT_MS as u64));
        true
    }

    pub(super) fn ws_heard(&mut self) {
        if !self.timers.armed(&Tk::WsProbe) || self.sig.last_rx() < self.probe_since {
            return;
        }
        self.timers.stop(&Tk::WsProbe);
        self.links_ws_alive();
    }

    pub(super) fn ws_probe_due(&mut self) {
        self.sock_cut();
    }


    fn ses_seam(&mut self, fx: sc::SeamFx) {
        let rooms: Vec<String> = self.rooms.keys().cloned().collect();
        let servers: Vec<String> = self.links.keys().cloned().collect();
        match fx {
            sc::SeamFx::floor_down_all => rooms.iter().for_each(|r| self.floor_down(r)),
            sc::SeamFx::rooms_down_all => {
                self.timers.stop(&Tk::Jitter);
                self.jitter_rooms.clear();
                rooms.iter().for_each(|r| self.room_down_all(r));
            }
            sc::SeamFx::rooms_close_all => rooms.iter().for_each(|r| self.room_close_all(r)),
            sc::SeamFx::media_close_all => servers.iter().for_each(|s| self.link_close_all(s)),
            sc::SeamFx::media_repair => servers.iter().for_each(|s| self.link_repair(s)),
            sc::SeamFx::rooms_rejoin => self.rejoin_all(rooms),
            sc::SeamFx::rooms_snapshot => self.resume_snapshots(),
            sc::SeamFx::aff_resume_check => {
                let body = self.resume_body.clone().unwrap_or(Value::Null);
                self.aff_resume_check(&body);
            }
            sc::SeamFx::pub_reregister_all => self.pub_reregister_all(),
            sc::SeamFx::pub_resume_check => {
                let body = self.resume_body.clone().unwrap_or(Value::Null);
                self.pub_resume_check(&body);
            }
        }
    }

    fn resume_snapshots(&mut self) {
        let body = self.resume_body.clone().unwrap_or(Value::Null);
        if let Some(ts) = body.get("mline_tables").and_then(Value::as_array) {
            for t in ts {
                let server = t.get("sfu_id").and_then(Value::as_str).unwrap_or("").to_string();
                if let Some(l) = self.links.get_mut(&server) {
                    l.pending_table = Some(t.clone());
                }
            }
        }
        let rooms: Vec<String> = self.rooms.keys().cloned().collect();
        for r in rooms {
            let snap = body.get("snapshot").and_then(|s| s.get(&r)).cloned();
            self.room_resume_snap(&r, snap);
        }
        let listed: Vec<String> = body.get("snapshot").and_then(Value::as_object).map(|m| m.keys().cloned().collect()).unwrap_or_default();
        for id in listed {
            if !self.rooms.contains_key(&id) {
                self.room_orphan(&id);
            }
        }
    }


    fn tell_closed(&mut self, entry: &str) {
        let (code, name) = match (&self.failure, &self.reason) {
            (Some(f), _) if entry == "bindRes" => (f.code, f.name.clone()),
            (_, Some(r)) => r.clone(),
            _ => (0, "TRANSPORT".into()),
        };
        self.emit(Event::Closed { code, name, retryable: entry == "expire" });
    }


    pub(crate) fn session_info(&self) -> SessionInfo {
        let state = match self.ses.cs {
            sc::Conn::DISCONNECTED => SessionState::Disconnected,
            sc::Conn::CONNECTING => SessionState::Connecting,
            sc::Conn::ACTIVE => SessionState::Active,
            sc::Conn::RESUMING => SessionState::Resuming,
        };
        let recovering = self.ses.cs == sc::Conn::RESUMING || self.rooms.values().any(|r| r.rebuilding) || self.links.values().any(|l| l.st.ever_up && !matches!(l.state(), LinkState::Up | LinkState::Lost));
        let health = if self.ses.cs != sc::Conn::ACTIVE || self.links.values().any(|l| l.blocked || l.lost()) {
            Health::Offline
        } else if self.rooms.values().any(|r| r.rebuilding) || self.links.values().any(|l| l.state() == LinkState::Rebuilding) {
            Health::Recovering
        } else if self.links.values().any(|l| matches!(l.state(), LinkState::Wobbly | LinkState::Restarting)) {
            Health::Degraded
        } else {
            Health::Ok
        };
        let pc_mode = (self.ses.cs == sc::Conn::ACTIVE || self.session_id.is_some()).then(|| self.ses.pcm.as_str().to_string());
        SessionInfo { state, recovering, reason: self.reason.clone(), user_id: self.user_id.clone(), pc_mode, health }
    }

    pub(crate) fn surface(&mut self) {
        let i = self.session_info();
        if self.last_info.as_ref() == Some(&i) {
            return;
        }
        self.last_info = Some(i.clone());
        self.emit(Event::Session(i));
    }

    pub(super) fn offline(&self) -> bool {
        self.ses.cs != sc::Conn::ACTIVE
    }

    pub(super) fn to_rejoin(&self, room: &str) -> bool {
        self.rooms.get(room).is_some_and(|r| !r.closed && r.st.rs == rc::RoomSt::NONE && r.st.want)
    }
}

pub(crate) fn rand_below(n: u64) -> u64 {
    if n == 0 {
        return 0;
    }
    let mut b = [0u8; 8];
    let _ = getrandom::fill(&mut b);
    u64::from_le_bytes(b) % n
}
