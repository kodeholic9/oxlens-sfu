// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-BOT-UNIT · 정:IMPL-SES-TOKEN-ISSUE · 연:RULE-ROOM-BOT-ROOM · 연:RULE-SES-BACKOFF-LADDER · 연:RULE-SES-EVICT-OLD · model: claude-opus-5-5
//! 방 작업 — 방마다 하나가 그 방의 oxpeer 세션과 종류의 방 일의 주인(수명 = `bot` 이 있는 방의 버스 토큰 한 차례) · 방 상세의 `bot` 이 등록된 종류면 든다(없으면 · 모르는 이름이면 들지 않는다) · 신원 `bot-{종류}-{node}-{room}`(방 상세 · BIND 마다 봇 계정으로 `/auth/token`) · `select:true` 로 든다 · 다시 붙기는 같은 세션 손잡이로 사다리 · `room_closed` 면 끝내고 그 차례를 기다린다(스스로 나가는 시한은 없다) · 방 작업마다 진단 하나(명단 · 화자를 넘기고 끝에 닫는 줄) · 방 일의 패닉 · 실패는 그 방만(창 안 상한을 넘으면 격리 — 방 토큰이 다시 설 때 풀림).

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use oxpeer::{Client, Config, Event};
use oxtapd::job::{Presence, panic_text, park, restart_after, rung, wait_or_gone};
use oxtapd::{Hub, Restart};
use tokio::sync::{mpsc, watch};

use crate::{Registry, RoomSession, SPEC};

pub const KIND_STOP_GRACE: Duration = Duration::from_secs(2);
pub const LEAVE_GRACE: Duration = Duration::from_secs(3);
pub const DIAG_STOP_GRACE: Duration = Duration::from_secs(5);

pub struct Env {
    pub hub: Hub,
    pub root: Option<std::path::PathBuf>,
    pub build: String,
    pub hub_base: String,
    pub ca: Option<Vec<u8>>,
    pub node: String,
    pub account: oxtapd::Account,
    pub registry: Arc<Registry>,
    pub restart: Restart,
    pub rooms: Arc<crate::Rooms>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum End {
    Gone,
    Closed,
    NotBot,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Leave {
    Stay,
    Closed,
    Rejoin,
    Reattach,
    Token,
}

pub fn on_event(room: &str, e: &Event) -> Leave {
    match e {
        Event::Forced { room: r, cause } if r == room && cause == "room_closed" => Leave::Closed,
        Event::Forced { room: r, .. } | Event::Left { room: r } | Event::JoinFailed { room: r, .. } if r == room => Leave::Rejoin,
        Event::Closed { .. } => Leave::Reattach,
        Event::TokenRequired => Leave::Token,
        _ => Leave::Stay,
    }
}

pub fn bot_of(detail: &oxsig::msg::GetRoomRes) -> Option<String> {
    detail.bot.clone().filter(|k| !k.is_empty())
}

async fn session_token(env: &Env, kind: &str, room: &str, want: &mut watch::Receiver<Presence>, turn: u64) -> Option<String> {
    let mut attempt = 0u32;
    loop {
        match crate::room_token(&env.hub, &env.account, &crate::bot_room_user(kind, &env.node, room)).await {
            Ok(t) => return Some(t),
            Err(e) => tracing::warn!(kind = "diag", spec = SPEC, room = %room, "room token not issued by the local gateway — {e}"),
        }
        if wait_or_gone(rung(attempt.max(1)), want, turn).await {
            return None;
        }
        attempt += 1;
    }
}

async fn room_kind(env: &Env, room: &str, want: &mut watch::Receiver<Presence>, turn: u64) -> Option<Option<String>> {
    let mut attempt = 0u32;
    loop {
        let read = match crate::room_token(&env.hub, &env.account, &crate::reader_user(&env.node, room)).await {
            Ok(t) => oxtapd::get_json(&env.hub, &format!("/rooms/{room}"), &t).await,
            Err(e) => {
                tracing::warn!(kind = "diag", spec = SPEC, room = %room, "room token not issued by the local gateway — {e}");
                None
            }
        };
        match read.map(|(st, b)| (st, serde_json::from_value::<oxsig::msg::GetRoomRes>(b))) {
            Some((200, Ok(d))) => return Some(bot_of(&d)),
            Some((200, Err(e))) => tracing::warn!(kind = "diag", spec = SPEC, room = %room, "room detail body not read: {e} — asked again"),
            Some((status, _)) => tracing::warn!(kind = "diag", spec = SPEC, room = %room, status, "room detail refused by the local gateway — asked again"),
            None => tracing::warn!(kind = "diag", spec = SPEC, room = %room, "room detail not read from the local gateway — asked again"),
        }
        if wait_or_gone(rung(attempt.max(1)), want, turn).await {
            return None;
        }
        attempt += 1;
    }
}

async fn join(client: &Client, room: &str, want: &mut watch::Receiver<Presence>, turn: u64) -> bool {
    let mut attempt = 0u32;
    loop {
        match client.join_speaking(room).await {
            Ok(()) => return true,
            Err(e) => tracing::warn!(kind = "diag", spec = SPEC, room = %room, "bot join failed: {e}"),
        }
        if wait_or_gone(rung(attempt.max(1)), want, turn).await {
            return false;
        }
        attempt += 1;
    }
}

async fn reattach(env: &Env, kind: &str, client: &Client, room: &str, want: &mut watch::Receiver<Presence>, turn: u64) -> bool {
    let mut attempt = 0u32;
    loop {
        if wait_or_gone(rung(attempt), want, turn).await {
            return false;
        }
        attempt += 1;
        let Some(t) = session_token(env, kind, room, want, turn).await else { return false };
        if let Err(e) = client.set_token(t) {
            tracing::warn!(kind = "diag", spec = SPEC, room = %room, "room session token not given to the session: {e}");
        }
        match client.connect().await {
            Ok(()) => return join(client, room, want, turn).await,
            Err(e) => tracing::warn!(kind = "diag", spec = SPEC, room = %room, "bot room session reconnect failed: {e}"),
        }
    }
}

pub async fn run_job(env: Arc<Env>, room: String, mut want: watch::Receiver<Presence>, turn: u64) -> End {
    let Some(asked) = room_kind(&env, &room, &mut want, turn).await else { return End::Gone };
    let Some(kind_name) = asked else { return End::NotBot };
    let Some(kind) = env.registry.get(&kind_name) else {
        tracing::warn!(kind = "diag", spec = SPEC, room = %room, bot_kind = %kind_name, "bot kind not registered in this unit — the room is not joined");
        return End::NotBot;
    };
    let Some(token) = session_token(&env, &kind_name, &room, &mut want, turn).await else { return End::Gone };
    let mut cfg = Config::new(&env.hub_base, &token);
    cfg.tls_pin_pem.clone_from(&env.ca);
    let mut attempt = 0u32;
    let (client, mut events, media, frames) = loop {
        match Client::open(cfg.clone()).await {
            Ok(x) => break x,
            Err(e) => {
                tracing::warn!(kind = "diag", spec = SPEC, room = %room, "bot room session not opened: {e}");
                if wait_or_gone(rung(attempt.max(1)), &mut want, turn).await {
                    return End::Gone;
                }
                attempt += 1;
                match session_token(&env, &kind_name, &room, &mut want, turn).await {
                    Some(t) => cfg.token = t,
                    None => return End::Gone,
                }
            }
        }
    };
    if !join(&client, &room, &mut want, turn).await {
        client.close().await;
        return End::Gone;
    }
    tracing::info!(kind = "diag", spec = SPEC, room = %room, bot_kind = %kind_name, "bot joined");
    let me = crate::bot_room_user(&kind_name, &env.node, &room);
    let (diag, diag_ctl, diag_task) = crate::diag::start(crate::diag::Runner {
        hub: env.hub.clone(),
        account: env.account.clone(),
        root: env.root.clone(),
        node: env.node.clone(),
        room: room.clone(),
        kind: kind_name.clone(),
        me: me.clone(),
        build: env.build.clone(),
    });
    diag.note("bot_joined", serde_json::Map::new());
    let (tx, rx) = mpsc::unbounded_channel::<Event>();
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<crate::Command>();
    env.rooms.open(&room, kind.clone(), cmd_tx.clone());
    let mut task = tokio::spawn(kind.run(RoomSession { room: room.clone(), me, client: client.clone(), events: rx, media, frames, commands: cmd_rx, diag: diag.clone() }));
    let (fresh_tx, mut fresh_rx) = mpsc::unbounded_channel::<String>();
    let mut asking: Option<tokio::task::JoinHandle<()>> = None;
    let end = loop {
        tokio::select! {
            r = want.changed() => if r.is_err() || !want.borrow().live(turn) { break End::Gone },
            r = &mut task => break match r {
                Ok(Ok(())) => End::Closed,
                Ok(Err(e)) => End::Failed(e),
                Err(j) => match j.try_into_panic() {
                    Ok(p) => End::Failed(format!("panic: {}", panic_text(&p))),
                    Err(e) => End::Failed(e.to_string()),
                },
            },
            Some(t) = fresh_rx.recv() => {
                asking = None;
                if let Err(e) = client.set_token(t) {
                    tracing::warn!(kind = "diag", spec = SPEC, room = %room, "room session token not given to the session: {e}");
                }
            }
            e = events.next() => {
                let Some(e) = e else { break End::Failed("session events closed".into()) };
                match on_event(&room, &e) {
                    Leave::Closed => {
                        tracing::info!(kind = "diag", spec = SPEC, room = %room, "room closed — the bot room job ends");
                        break End::Closed;
                    }
                    Leave::Rejoin => {
                        if wait_or_gone(rung(1), &mut want, turn).await || !join(&client, &room, &mut want, turn).await {
                            break End::Gone;
                        }
                    }
                    Leave::Reattach => {
                        tracing::warn!(kind = "diag", spec = SPEC, room = %room, "bot room session closed — reattaching");
                        if !reattach(&env, &kind_name, &client, &room, &mut want, turn).await {
                            break End::Gone;
                        }
                    }
                    Leave::Token => {
                        if asking.is_none() {
                            let (env2, room2, kind2, mut want2, ftx) = (env.clone(), room.clone(), kind_name.clone(), want.clone(), fresh_tx.clone());
                            asking = Some(tokio::spawn(async move {
                                if let Some(t) = session_token(&env2, &kind2, &room2, &mut want2, turn).await {
                                    let _ = ftx.send(t);
                                }
                            }));
                        }
                    }
                    Leave::Stay => {}
                }
                match &e {
                    Event::Participants { room: r, participants } if *r == room => {
                        let _ = diag_ctl.send(crate::diag::Ctl::Persons(crate::diag::persons_of(participants)));
                    }
                    Event::Speaker { room: r, user_id } if *r == room => {
                        let _ = diag_ctl.send(crate::diag::Ctl::Speaker(user_id.clone()));
                    }
                    _ => {}
                }
                let _ = tx.send(e);
            }
        }
    };
    env.rooms.close(&room, &cmd_tx);
    drop(cmd_tx);
    if let Some(h) = asking {
        h.abort();
    }
    drop(tx);
    if !task.is_finished() && tokio::time::timeout(KIND_STOP_GRACE, &mut task).await.is_err() {
        task.abort();
    }
    if end != End::Closed {
        let _ = tokio::time::timeout(LEAVE_GRACE, client.leave(&room)).await;
    }
    let _ = diag_ctl.send(crate::diag::Ctl::Stop(close_why(&end).to_string()));
    drop(diag);
    let _ = tokio::time::timeout(DIAG_STOP_GRACE, diag_task).await;
    client.close().await;
    end
}

pub fn close_why(end: &End) -> &'static str {
    match end {
        End::Closed => "room_closed",
        End::Gone | End::NotBot => "gone",
        End::Failed(_) => "failed",
    }
}

pub async fn room_actor(env: Arc<Env>, room: String, mut want: watch::Receiver<Presence>) {
    let mut hist: VecDeque<Instant> = VecDeque::new();
    let mut attempt = 0usize;
    let mut last_turn = 0u64;
    loop {
        let p = *want.borrow_and_update();
        if !p.up {
            if want.changed().await.is_err() {
                return;
            }
            continue;
        }
        if p.turn != last_turn {
            hist.clear();
            attempt = 0;
            last_turn = p.turn;
        }
        let turn = p.turn;
        let end = tokio::spawn(run_job(env.clone(), room.clone(), want.clone(), turn)).await;
        let why = match end {
            Ok(End::Gone) => {
                tracing::info!(kind = "diag", spec = SPEC, room = %room, "bot room job ended");
                continue;
            }
            Ok(End::Closed | End::NotBot) => {
                if !park(&mut want, turn).await {
                    return;
                }
                continue;
            }
            Ok(End::Failed(e)) => e,
            Err(j) => match j.try_into_panic() {
                Ok(p) => format!("panic: {}", panic_text(&p)),
                Err(e) => e.to_string(),
            },
        };
        match restart_after(&mut hist, Instant::now(), &env.restart, attempt) {
            Some(wait) => {
                attempt += 1;
                tracing::warn!(kind = "diag", spec = SPEC, room = %room, reason = "crash", "bot room job failed: {why} — reopened after backoff");
                wait_or_gone(wait, &mut want, turn).await;
            }
            None => {
                tracing::warn!(kind = "diag", spec = SPEC, room = %room, reason = "quarantine", "bot room quarantined: {why}");
                if !park(&mut want, turn).await {
                    return;
                }
            }
        }
    }
}
