// author: kodeholic (powered by Claude)
// spec: v1.6 · 운영:RULE-READ-SFUS · 운영:RULE-READ-ROOMS · 운영:RULE-READ-USERS · 운영:RULE-READ-SNAPSHOT · 운영:RULE-READ-DROPS · 운영:RULE-READ-TRANSIT · 운영:RULE-READ-ROOM-DETAIL · 운영:RULE-READ-ROOM-MATRIX · 운영:RULE-READ-NODE-ROOMS · 운영:RULE-READ-BUS · 운영:RULE-READ-BUS-ALL · 운영:RULE-READ-BUS-LINKS · 운영:RULE-READ-HISTORY · 운영:RULE-READ-USER-MEDIA · 운영:RULE-READ-USER-PROBE · 운영:RULE-READ-BOT-DIAG · 운영:RULE-CTL-SUPERVISOR · 운영:RULE-CTL-CUT · 운영:RULE-CTL-ROOM · 운영:RULE-CTL-LOG-LEVEL · 운영:RULE-FMT-NO-INVENT · 정:IMPL-OPS-CUT · 정:IMPL-OPS-DESTROY-REAP · 정:RULE-CHAT-EXT-SUB · 운영:RULE-RISK-CONFIRM · 운영:RULE-ERR-ADMIN-CODES · model: claude-opus-5-5
//! `/admin` — 읽기(유닛 · 방 · 세션 · 버림 · 체류 · 버스 · 사건 이력) · 제어(supervisor · 절단 · 퇴장 · 폭파 · 수준). 정본은 sfud 를 경유해 가져온다 · 못 닿은 곳은 `error`.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use common::envelope::{CallKind, Envelope, Reply};
use common::keyspace::Piece;
use common::policy::LoggingLevel;
use oxsig::msg::{BotProbeRes, ProbeParams, ProbeSession};
use oxsig::{Code, Failure};
use serde_json::{Value, json};

use super::Hub;
use super::supervisor::{Role, UnitState};
use crate::ses;

pub type AdminResult = Result<Value, Failure>;

fn admin_env(method: &str, path: &str, body: Value) -> Envelope {
    let mut e = Envelope::new(CallKind::Admin);
    e.method = Some(method.to_string());
    e.path = Some(path.to_string());
    e.body = body;
    e
}

async fn sfu_admin(hub: &Hub, node: &str, method: &str, path: &str, body: Value) -> Result<Value, Failure> {
    match hub.bus.call(node, &admin_env(method, path, body)).await {
        Reply::Ok { body } => Ok(body),
        Reply::Http { status, body } if status < 300 => Ok(body),
        Reply::Http { body, .. } => Err(serde_json::from_value::<Failure>(body).unwrap_or_else(|_| Code::SfuError.failure())),
        Reply::Fail { failure } => Err(failure),
    }
}

fn unit_row(hub: &Hub, u: &super::supervisor::UnitHandle) -> Value {
    let st = u.state();
    let mut o = json!({
        "unit": u.id,
        "unit_state": st.as_str(),
        "live": st == UnitState::Running,
        "node_live": hub.bus.view.lock().map(|v| v.node_live(&hub.node)).unwrap_or(false),
    });
    if let Some(e) = u.epoch() {
        o["sfu_id"] = json!(e);
    }
    if let Some(a) = &u.addr {
        o["addr"] = json!(a);
    }
    o
}

pub fn sfus(hub: &Hub) -> Value {
    let rows: Vec<Value> = hub.sup.sfu_units().iter().map(|u| unit_row(hub, u)).collect();
    json!({ "sfus": rows, "supervising": !hub.sup.units.is_empty() })
}

pub fn rooms(hub: &Hub) -> Value {
    let routing = hub.bus.view.lock().map(|v| v.routing.clone()).unwrap_or_default();
    let sessions = hub.ses.sessions();
    let rows: Vec<Value> = routing
        .iter()
        .map(|(r, loc)| {
            let ids: Vec<String> = sessions.iter().filter(|s| s.in_room(r) && !s.claims.hidden).map(|s| s.user_id.clone()).collect();
            json!({ "room_id": r, "node": loc.node, "sfu_id": loc.inst, "members": ids.len(), "member_ids": ids })
        })
        .collect();
    json!({ "total": rows.len(), "rooms": rows })
}

pub async fn users(hub: &Hub) -> Value {
    let mut rows = Vec::new();
    for s in hub.ses.sessions() {
        let mut links = Vec::new();
        for (node, epoch) in s.epochs() {
            match sfu_admin(hub, &node, "GET", &format!("/admin/users/{}/links", s.user_id), Value::Null).await {
                Ok(v) => {
                    if let Some(a) = v.get("links").and_then(|x| x.as_array()) {
                        links.extend(a.iter().cloned());
                    }
                }
                Err(f) if f.code == Code::PeerNotFound.num() => {}
                Err(f) => links.push(json!({ "sfu_id": epoch, "error": f.code })),
            }
        }
        rows.push(json!({
            "session": s.fp,
            "user_id": s.user_id,
            "participant_type": s.claims.participant_type,
            "hidden": s.claims.hidden,
            "links": links,
        }));
    }
    json!({ "total": rows.len(), "users": rows })
}

pub fn snapshot(hub: &Hub) -> Value {
    let (ready, _) = hub.ready();
    let rows: Vec<Value> = hub.sup.sfu_units().iter().map(|u| unit_row(hub, u)).collect();
    let rooms = hub.bus.view.lock().map(|v| v.routing.len()).unwrap_or(0);
    json!({
        "hub_id": hub.node,
        "ready": ready,
        "build": hub.build,
        "supervising": !hub.sup.units.is_empty(),
        "sfus": rows,
        "rooms": rooms,
        "users": hub.ses.sessions().len(),
    })
}

pub async fn drops(hub: &Hub) -> Value {
    let c = &hub.sender.counters;
    let gate = hub.hook.zgate.get();
    let mut mine = json!({
        "unit": "hub",
        "notice_no_socket": hub.ses.counters.notice_no_socket.load(Ordering::Relaxed),
        "notice_refused": hub.ses.counters.notice_refused.load(Ordering::Relaxed),
        "chat_fanout_fail": hub.ses.counters.chat_fanout_fail.load(Ordering::Relaxed),
        "session_end_fail": hub.ses.counters.session_end_fail.load(Ordering::Relaxed),
        "ext_refused": gate.map_or(0, |g| g.drops.refused.load(Ordering::Relaxed)),
        "ext_fanout_fail": hub.ses.counters.ext_fanout_fail.load(Ordering::Relaxed),
        "ext_queue_full": gate.map_or(0, |g| g.drops.queue_full.load(Ordering::Relaxed)),
        "ext_reply_timeout": gate.map_or(0, |g| g.drops.reply_timeout.load(Ordering::Relaxed)),
        "ext_given_up": gate.map_or(0, |g| g.drops.given_up.load(Ordering::Relaxed)),
        "ext_push_dropped": gate.map_or(0, |g| g.drops.push_dropped.load(Ordering::Relaxed)),
        "fact_queue_full": hub.hook.queue_full.load(Ordering::Relaxed),
        "fact_given_up": hub.hook.given_up.load(Ordering::Relaxed),
        "bus_ev_drop": hub.bus.ev_dropped(),
        "bus_malformed": hub.bus.malformed.load(Ordering::Relaxed),
        "log_queue_full": c.queue_full.load(Ordering::Relaxed),
        "log_spool_full": c.spool_full.load(Ordering::Relaxed),
    });
    if let Ok(codes) = hub.ses.counters.codes.lock() {
        for (k, v) in codes.iter() {
            mine[format!("code_{k}")] = json!(v);
        }
    }
    let mut units = vec![mine];
    units.extend(per_sfu_unit(hub, "/admin/drops").await);
    units.extend(per_room_unit(hub, "/admin/drops").await);
    json!({ "units": units })
}

async fn call_room_unit(u: &super::supervisor::UnitHandle, env: &Envelope) -> Reply {
    let client = u.handle.lock().ok().and_then(|h| h.as_ref().map(|l| l.client.clone()));
    let Some(mut c) = client else {
        return Reply::fail(Code::SfuUnavailable);
    };
    let req = common::envelope::handle::CallReq { envelope: env.encode() };
    match tokio::time::timeout(crate::bus::LOCAL_CALL_TIMEOUT, c.call(req)).await {
        Ok(Ok(r)) => Reply::decode(&r.into_inner().reply).unwrap_or_else(|_| Reply::fail(Code::SfuError)),
        Ok(Err(_)) => Reply::fail(Code::SfuUnavailable),
        Err(_) => Reply::fail(Code::SfuError),
    }
}

async fn per_room_unit(hub: &Hub, path: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for u in hub.sup.room_units() {
        if u.state() == UnitState::Disabled {
            continue;
        }
        match call_room_unit(&u, &admin_env("GET", path, Value::Null)).await {
            Reply::Ok { body: Value::Object(mut o) } => {
                o.insert("unit".into(), json!(u.id));
                if let Some(e) = u.epoch() {
                    o.insert("sfu_id".into(), json!(e));
                }
                out.push(Value::Object(o));
            }
            Reply::Fail { failure } => out.push(json!({ "unit": u.id, "error": failure.code })),
            _ => out.push(json!({ "unit": u.id, "error": Code::SfuError.num() })),
        }
    }
    out
}

async fn per_sfu_unit(hub: &Hub, path: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for u in hub.sup.sfu_units() {
        if u.state() != UnitState::Running {
            out.push(json!({ "unit": u.id, "error": Code::SfuUnavailable.num() }));
            continue;
        }
        match sfu_admin(hub, &hub.node, "GET", path, Value::Null).await {
            Ok(mut v) => {
                if let Some(o) = v.as_object_mut() {
                    o.insert("unit".into(), json!(u.id));
                    if let Some(e) = u.epoch() {
                        o.insert("sfu_id".into(), json!(e));
                    }
                }
                out.push(v);
            }
            Err(f) => out.push(json!({ "unit": u.id, "error": f.code })),
        }
    }
    out
}

pub async fn transit(hub: &Hub) -> Value {
    json!({ "units": per_sfu_unit(hub, "/admin/transit").await })
}

pub async fn room_snapshot(hub: &Hub, room: &str) -> AdminResult {
    let loc = crate::room::locate(&hub.bus, room)?;
    sfu_admin(hub, &loc.node, "GET", &format!("/admin/rooms/{room}/snapshot"), Value::Null).await
}

pub async fn room_matrix(hub: &Hub, room: &str, since: Option<&str>) -> AdminResult {
    let loc = crate::room::locate(&hub.bus, room)?;
    sfu_admin(hub, &loc.node, "GET", &format!("/admin/rooms/{room}/matrix"), json!({ "since": since })).await
}

pub async fn sfu_rooms(hub: &Hub, id: &str) -> AdminResult {
    let u = hub
        .sup
        .sfu_units()
        .into_iter()
        .find(|u| u.id == id || u.epoch().as_deref() == Some(id))
        .ok_or_else(no_unit)?;
    let epoch = u.epoch().ok_or_else(|| Code::SfuUnavailable.failure())?;
    let v = sfu_admin(hub, &hub.node, "GET", "/admin/rooms", Value::Null).await?;
    let rooms = v.get("rooms").cloned().unwrap_or(json!([]));
    let total = rooms.as_array().map(|a| a.len()).unwrap_or(0);
    Ok(json!({ "unit": u.id, "sfu_id": epoch, "rooms": rooms, "total": total }))
}

pub async fn bus_view(hub: &Hub, user: Option<&str>) -> AdminResult {
    let peers: Vec<Value> = hub.bus.peers().await.map_err(|c| c.failure())?.into_iter().map(|(z, w, l)| json!({ "node": z, "role": w, "links": l })).collect();
    let v = hub.bus.view.lock().map_err(|_| Code::InternalError.failure())?.clone();
    let mut nodes: Vec<Value> = v
        .nodes
        .iter()
        .filter(|(_, n)| n.live)
        .map(|(k, n)| {
            let mut o = json!({ "node": k, "inst": n.inst });
            if k == &hub.node {
                o["self"] = json!(true);
            }
            o
        })
        .collect();
    if v.self_declared && !v.nodes.contains_key(&hub.node) {
        nodes.push(json!({ "node": hub.node, "inst": hub.inst, "self": true }));
    }
    let rooms_seen: Vec<Value> = v
        .routing
        .iter()
        .filter(|(_, l)| l.node != hub.node)
        .map(|(r, l)| json!({ "room_id": r, "node": l.node, "inst": l.inst }))
        .collect();
    let isolated = v.isolated.map(|since| json!({ "since_ms": common::clock::wall_of(since), "held_rooms": v.held.iter().collect::<Vec<_>>() }));
    let last = v.last_event.as_ref().map(|e| json!({ "at_ms": common::clock::wall_of(e.at_ms), "kind": e.kind, "key": e.key }));
    let sess = v.sess.as_ref().map(|t| {
        let mut o = json!({ "following": t.following });
        if let Some(u) = user {
            o["user"] = json!(u);
            o["nodes"] = json!(t.nodes_of(&[u.to_string()]));
        }
        o
    });
    let mut ext_error = None;
    let ext = match hub.ses.chat.get() {
        Some(chat) if !chat.store.subs().is_empty() => match chat.ext_pending_counts().await {
            Ok(rows) => {
                json!(rows
                    .into_iter()
                    .map(|(key, pending)| {
                        let conns: Vec<Value> = hub.bus.ext_list(&key).into_iter().map(|(node, cid)| json!({ "node": node, "cid": cid })).collect();
                        json!({ "key": key, "conns": conns, "pending": pending })
                    })
                    .collect::<Vec<_>>())
            }
            Err(c) => {
                tracing::warn!(kind = "diag", spec = "SV-RULE-CHAT-EXT-SUB", code = c.num(), "ext pending count failed — bus view ext left null");
                ext_error = Some(c.num());
                Value::Null
            }
        },
        _ => Value::Null,
    };
    let mut out = json!({
        "node": hub.node,
        "inst": hub.inst,
        "namespace": hub.namespace,
        "listen": hub.bus.cfg_listen,
        "connect": hub.bus.cfg_connect,
        "peers": peers,
        "nodes": nodes,
        "rooms_seen": rooms_seen,
        "isolated": isolated,
        "last_event": last,
        "sess": sess,
        "ext": ext,
        "duplicates": v.duplicates,
    });
    if let Some(e) = ext_error {
        out["ext_error"] = json!(e);
    }
    Ok(out)
}

pub async fn bus_links(hub: &Hub) -> AdminResult {
    let links = hub.bus.links().await.map_err(|c| c.failure())?;
    let peers: Vec<Value> = links
        .into_iter()
        .map(|l| {
            let [control, declare, request, data] = l.queued;
            json!({
                "node": l.peer,
                "role": if l.router { "router" } else { "client" },
                "session": { "dialer": l.dialer, "boot": l.boot, "sno": l.sno },
                "age_ms": l.age_ms,
                "idle_ms": l.idle_ms,
                "queued": { "control": control, "declare": declare, "request": request, "data": data },
                "dropped": l.dropped,
                "refused": l.refused,
            })
        })
        .collect();
    let units: Vec<Value> = hub
        .sup
        .units
        .iter()
        .filter_map(|u| {
            let (role, on_bus) = u.role.on_bus()?;
            Some(json!({ "unit": u.id, "role": role, "peer": common::bus::peer_name(&hub.node, on_bus), "unit_state": u.state().as_str() }))
        })
        .collect();
    let isolated = hub.bus.view.lock().map_err(|_| Code::InternalError.failure())?.isolated.map(common::clock::wall_of);
    Ok(json!({
        "node": hub.node,
        "inst": hub.inst,
        "now": common::now_ms(),
        "lease_ms": hub.bus.lease_ms,
        "isolated_since_ms": isolated,
        "peers": peers,
        "units": units,
    }))
}

pub async fn bus_answer(hub: &Hub, user: Option<&str>) -> Value {
    bus_view(hub, user).await.unwrap_or_else(|f| json!({ "node": hub.node, "error": f.code }))
}

fn bus_row(node: &str, answer: Value) -> Value {
    match answer.get("error") {
        Some(e) => json!({ "node": node, "error": e }),
        None => json!({ "node": node, "bus": answer }),
    }
}

pub async fn bus_all(hub: &Hub, user: Option<&str>) -> Value {
    let mut rows = vec![bus_row(&hub.node, bus_answer(hub, user).await)];
    for (n, live) in hub.bus.known_nodes() {
        if n == hub.node {
            continue;
        }
        if !live {
            rows.push(json!({ "node": n, "error": Code::SfuUnavailable.num() }));
            continue;
        }
        match hub.bus.query(&n, "bus", user.unwrap_or_default().as_bytes().to_vec()).await {
            Ok(b) => match serde_json::from_slice::<Value>(&b) {
                Ok(v) => rows.push(bus_row(&n, v)),
                Err(_) => rows.push(json!({ "node": n, "error": Code::SfuError.num() })),
            },
            Err(c) => rows.push(json!({ "node": n, "error": c.num() })),
        }
    }
    json!({ "asked": hub.node, "nodes": rows })
}

pub async fn history_local(hub: &Hub, ask: super::logger::Ask) -> Value {
    let Some(dir) = hub.log_files.clone() else {
        return json!({ "node": hub.node, "error": Code::SfuUnavailable.num() });
    };
    match tokio::task::spawn_blocking(move || super::logger::read(&dir, &ask)).await {
        Ok(f) => json!({ "node": hub.node, "lines": f.lines, "boots": f.boots, "truncated": f.truncated }),
        Err(_) => json!({ "node": hub.node, "error": Code::InternalError.num() }),
    }
}

pub fn history_ask(q: &std::collections::HashMap<String, String>, logging: &common::policy::Logging, now: u64) -> Result<super::logger::Ask, Failure> {
    let bad = || Code::InvalidPayload.failure();
    let num = |k: &str| -> Result<Option<u64>, Failure> {
        match q.get(k) {
            None => Ok(None),
            Some(v) => v.parse().map(Some).map_err(|_| bad()),
        }
    };
    let flag = |k: &str| -> Result<bool, Failure> {
        match q.get(k).map(|s| s.as_str()) {
            None => Ok(false),
            Some("1") => Ok(true),
            Some(_) => Err(bad()),
        }
    };
    let text = |k: &str| q.get(k).filter(|s| !s.is_empty()).cloned();
    let (user, room) = (text("user"), text("room"));
    if user.is_none() && room.is_none() {
        return Err(bad());
    }
    let until = num("until")?.unwrap_or(now);
    let since = num("since")?.unwrap_or(until.saturating_sub(logging.history_window_secs as u64 * 1000));
    if since > until {
        return Err(bad());
    }
    Ok(super::logger::Ask {
        user,
        room,
        session: text("session"),
        since,
        until,
        diag: flag("diag")?,
        stat: flag("stat")?,
        max: logging.history_max_lines as usize,
    })
}

pub async fn history(hub: &Hub, ask: super::logger::Ask) -> Value {
    let body = serde_json::to_vec(&ask).unwrap_or_default();
    let mut rows = Vec::new();
    for (n, live) in hub.bus.known_nodes() {
        if n == hub.node {
            rows.push(history_local(hub, ask.clone()).await);
            continue;
        }
        if !live {
            rows.push(json!({ "node": n, "error": Code::SfuUnavailable.num() }));
            continue;
        }
        match hub.bus.query(&n, "history", body.clone()).await {
            Ok(b) => match serde_json::from_slice::<Value>(&b) {
                Ok(v) => rows.push(v),
                Err(_) => rows.push(json!({ "node": n, "error": Code::SfuError.num() })),
            },
            Err(c) => rows.push(json!({ "node": n, "error": c.num() })),
        }
    }
    json!({ "asked": hub.node, "nodes": rows })
}

pub fn bot_diag_ask(room: &str, q: &std::collections::HashMap<String, String>) -> Result<(Option<u64>, Option<u64>), Failure> {
    let bad = || Code::InvalidPayload.failure();
    if !common::botdiag::piece_ok(room) {
        return Err(bad());
    }
    let num = |k: &str| -> Result<Option<u64>, Failure> { q.get(k).map(|v| v.parse::<u64>().map_err(|_| bad())).transpose() };
    let (since, until) = (num("since")?, num("until")?);
    if let (Some(a), Some(b)) = (since, until)
        && a > b
    {
        return Err(bad());
    }
    Ok((since, until))
}

pub fn pick_diag_lines(text: &str, since: Option<u64>, until: Option<u64>, max: usize) -> (Vec<String>, bool) {
    let ts_of = |l: &str| serde_json::from_str::<Value>(l).ok().and_then(|v| v.get("ts").and_then(Value::as_u64));
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter(|l| match (since, until) {
            (None, None) => true,
            _ => ts_of(l).is_none_or(|t| since.is_none_or(|a| t >= a) && until.is_none_or(|b| t <= b)),
        })
        .map(str::to_string)
        .collect();
    let truncated = lines.len() > max;
    if truncated {
        lines.drain(..lines.len() - max);
    }
    (lines, truncated)
}

pub async fn bot_diag(hub: &Hub, room: &str, since: Option<u64>, until: Option<u64>) -> AdminResult {
    let max = hub.policy.logging.history_max_lines as usize;
    let Some(dir) = hub.data_root.as_deref().and_then(|r| common::botdiag::room_dir(r, room)) else {
        return Ok(json!({ "room_id": room, "files": [] }));
    };
    let read = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&dir) else { return out };
        let mut names: Vec<String> = rd.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).collect();
        names.sort();
        for name in names {
            let Some(node) = common::botdiag::node_of(&name) else { continue };
            if let Ok(raw) = std::fs::read(dir.join(&name)) {
                let (lines, truncated) = pick_diag_lines(&String::from_utf8_lossy(&raw), since, until, max);
                out.push(json!({ "node": node, "lines": lines, "truncated": truncated }));
            }
        }
        out
    })
    .await
    .map_err(|_| Code::InternalError.failure())?;
    Ok(json!({ "room_id": room, "files": read }))
}

pub async fn user_media(hub: &Hub, user: &str) -> AdminResult {
    let Some(u) = crate::bus::key_piece("user_id", user) else {
        return Err(Code::SessionNotFound.failure());
    };
    let others = hub.bus.sessions_of_user(u).await.map_err(|e| Code::SfuError.failure().with_message(e))?;
    let mut links = user_media_local(hub, user).await;
    for (node, _) in others {
        if node == hub.node {
            continue;
        }
        let b = hub.bus.query(&node, "media", user.as_bytes().to_vec()).await.map_err(|c| c.failure().with_message(node.clone()))?;
        let got = serde_json::from_slice::<Option<Vec<Value>>>(&b).map_err(|_| Code::SfuError.failure().with_message(node))?;
        if let Some(g) = got {
            links.get_or_insert_with(Vec::new).extend(g);
        }
    }
    let links = links.ok_or_else(|| Code::SessionNotFound.failure())?;
    Ok(json!({ "user_id": user, "now": common::now_ms(), "links": links }))
}

pub async fn user_media_local(hub: &Hub, user: &str) -> Option<Vec<Value>> {
    let s = hub.ses.session_of_user(user)?;
    let mut links = Vec::new();
    for (node, epoch) in s.epochs() {
        match sfu_admin(hub, &node, "GET", &format!("/admin/users/{user}/media"), Value::Null).await {
            Ok(v) => {
                if let Some(a) = v.get("links").and_then(|x| x.as_array()) {
                    links.extend(a.iter().cloned());
                }
            }
            Err(f) => links.push(json!({ "sfu_id": epoch, "error": f.code })),
        }
    }
    Some(links)
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct ProbeAsk {
    pub user: String,
    #[serde(default)]
    pub params: ProbeParams,
}

pub async fn probe_local(hub: &Hub, user: &str, params: ProbeParams) -> Vec<ProbeSession> {
    let Some(s) = hub.ses.session_of_user(user) else { return Vec::new() };
    let Some(c) = s.conn() else {
        return vec![ProbeSession { session: s.fp.clone(), result: None, timeout: Some(true) }];
    };
    match crate::aux::probe(&hub.ses.probes, &s.fp, &c, params).await {
        Some(r) => vec![ProbeSession { session: s.fp.clone(), result: Some(r), timeout: None }],
        None => vec![ProbeSession { session: s.fp.clone(), result: None, timeout: Some(true) }],
    }
}

pub async fn probe_sessions(hub: &Hub, user: Piece<'_>, params: ProbeParams) -> Result<Vec<ProbeSession>, Failure> {
    let others = hub.bus.sessions_of_user(user).await.map_err(|e| Code::SfuError.failure().with_message(e))?;
    let mut rows = probe_local(hub, user.as_str(), params).await;
    let ask = serde_json::to_vec(&ProbeAsk { user: user.to_string(), params }).unwrap_or_default();
    for (node, _) in others {
        if node == hub.node {
            continue;
        }
        let b = hub.bus.query(&node, "probe", ask.clone()).await.map_err(|c| c.failure().with_message(node.clone()))?;
        rows.extend(serde_json::from_slice::<Vec<ProbeSession>>(&b).map_err(|_| Code::SfuError.failure().with_message(node))?);
    }
    Ok(rows)
}

pub async fn probe(hub: &Arc<Hub>, user: &str) -> AdminResult {
    let Some(u) = crate::bus::key_piece("user_id", user) else {
        return Err(Code::SessionNotFound.failure());
    };
    let rows = probe_sessions(hub, u, ProbeParams::default()).await?;
    if rows.is_empty() {
        return Err(Code::SessionNotFound.failure());
    }
    Ok(serde_json::to_value(BotProbeRes { user_id: user.to_string(), sessions: rows }).unwrap_or_default())
}

pub fn sup_status(hub: &Hub) -> Value {
    let units: Vec<Value> = hub
        .sup
        .units
        .iter()
        .map(|u| {
            let (restarts, next) = u.rec.lock().map(|r| (r.restarts, r.next_retry_at)).unwrap_or((0, None));
            let st = u.state();
            let mut o = json!({ "id": u.id, "kind": u.kind.as_str(), "order": u.order.max(0), "state": st.as_str(), "restarts": restarts });
            if st == UnitState::Down
                && let Some(t) = next
            {
                o["next_retry_ms"] = json!(t.saturating_duration_since(std::time::Instant::now()).as_millis() as u64);
            }
            if let Some(e) = u.epoch() {
                o["epoch"] = json!(e);
            }
            o
        })
        .collect();
    json!({ "units": units, "supervising": !hub.sup.units.is_empty() })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmBy {
    Nothing,
    Epoch,
    HubId,
}

pub fn confirm_by(role: Role, which: &str) -> ConfirmBy {
    match (role, which) {
        (Role::Bus, "stop" | "kill") => ConfirmBy::HubId,
        (Role::Sfu | Role::Rec | Role::Bot, "kill") => ConfirmBy::Epoch,
        _ => ConfirmBy::Nothing,
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Confirm<'a> {
    pub if_epoch: Option<&'a str>,
    pub confirm: Option<&'a str>,
}

pub fn confirm_ok(by: ConfirmBy, given: Confirm<'_>, epoch: Option<&str>, hub_id: &str) -> Result<(), Failure> {
    let (name, got, have) = match by {
        ConfirmBy::Nothing => return Ok(()),
        ConfirmBy::Epoch => ("if_epoch", given.if_epoch, epoch.unwrap_or_default()),
        ConfirmBy::HubId => ("confirm", given.confirm, hub_id),
    };
    let want = got.ok_or_else(|| Code::MissingField.failure().with_message(name))?;
    if want != have {
        return Err(Code::PreconditionFailed.failure().with_details(json!({ "expected": want, "actual": have })));
    }
    Ok(())
}

pub fn no_unit() -> Failure {
    Code::PeerNotFound.failure().with_message("no such unit")
}

pub async fn sup_ctl(hub: &Hub, id: &str, which: &str, given: Confirm<'_>) -> AdminResult {
    let u = hub.sup.unit(id).ok_or_else(no_unit)?;
    let (state, identity) = u.state_and_identity();
    let refused = |why: String| Code::PreconditionFailed.failure().with_message(why).with_details(refused_details(u.role, which, (u.kind.as_str(), state.as_str())));
    if identity.is_none()
        && let Some(why) = super::supervisor::refusal(u.role, state, which)
    {
        return Err(refused(why.into()));
    }
    confirm_ok(confirm_by(u.role, which), given, identity.as_deref(), &hub.node)?;
    let (from, to) = hub.sup.request(id, which).await.map_err(refused)?;
    Ok(json!({ "id": id, "from": from.as_str(), "to": to.as_str() }))
}

fn refused_details(role: Role, which: &str, (kind, state): (&str, &str)) -> Value {
    if matches!(role, Role::Log | Role::Bus) {
        return json!({ "expected": "process | remote", "actual": kind });
    }
    let wants = match which {
        "load" => "Stopped | Blocked",
        "stop" => "Running | Down | Blocked",
        _ => "Running",
    };
    json!({ "expected": wants, "actual": state })
}

pub fn shutdown(hub: &Hub, confirm: Option<&str>) -> AdminResult {
    let c = confirm.ok_or_else(|| Code::MissingField.failure().with_message("confirm"))?;
    if c != hub.node {
        return Err(Code::PreconditionFailed.failure().with_details(json!({ "expected": c, "actual": hub.node })));
    }
    let _ = hub.shutdown.send("admin shutdown".into());
    Ok(json!({ "accepted": true, "order": ["clients", "units", "hub"] }))
}

pub async fn cut(hub: &Arc<Hub>, user: &str) -> AdminResult {
    let Some(u) = crate::bus::key_piece("user_id", user) else {
        return Err(Code::SessionNotFound.failure());
    };
    let others = hub.bus.sessions_of_user(u).await.map_err(|e| Code::SfuError.failure().with_message(e))?;
    let mut cut = ses::cut(&hub.ses, user).await;
    for (node, _) in others {
        if node == hub.node {
            continue;
        }
        let b = hub.bus.query(&node, "cut", user.as_bytes().to_vec()).await.map_err(|c| c.failure().with_message(node.clone()))?;
        cut.extend(serde_json::from_slice::<Vec<String>>(&b).map_err(|_| Code::SfuError.failure().with_message(node))?);
    }
    if cut.is_empty() {
        return Err(Code::SessionNotFound.failure());
    }
    let rows: Vec<Value> = cut.iter().map(|s| json!({ "session": s, "code": Code::SessionRevoked.num() })).collect();
    Ok(json!({ "user_id": user, "cut": rows, "total": rows.len() }))
}

pub async fn reap(hub: &Hub, room: &str, user: &str) -> AdminResult {
    let loc = crate::room::locate(&hub.bus, room)?;
    let mut e = admin_env("POST", &format!("/admin/rooms/{room}/reap/{user}"), Value::Null);
    e.target_user = Some(user.to_string());
    match hub.bus.call(&loc.node, &e).await {
        Reply::Ok { body } => Ok(body),
        Reply::Http { status, body } if status < 300 => Ok(body),
        Reply::Http { body, .. } => Err(serde_json::from_value(body).unwrap_or_else(|_| Code::SfuError.failure())),
        Reply::Fail { failure } => Err(failure),
    }
}

fn if_version_form(v: &str) -> bool {
    v.rsplit_once(':').is_some_and(|(epoch, seq)| !epoch.is_empty() && !seq.is_empty() && seq.bytes().all(|b| b.is_ascii_digit()) && seq.parse::<u64>().is_ok())
}

pub async fn destroy(hub: &Hub, room: &str, if_version: Option<&str>) -> AdminResult {
    let iv = if_version.ok_or_else(|| Code::MissingField.failure().with_message("if_version"))?;
    if !if_version_form(iv) {
        return Err(Code::InvalidPayload.failure().with_message("if_version — {epoch}:{seq}"));
    }
    let id = crate::room::room_id(room)?;
    let loc = hub.bus.room_route(id).ok_or_else(|| Code::RoomNotFound.failure())?;
    let v = sfu_admin(hub, &loc.node, "POST", &format!("/admin/rooms/{room}/destroy"), json!({ "if_version": iv })).await?;
    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    while hub.bus.room_route(id).is_some() && tokio::time::Instant::now() < until {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    Ok(v)
}

pub fn log_level_ask(body: &Value) -> Result<(LoggingLevel, Option<u32>), Failure> {
    let name: String = oxsig::code::need(body, "level")?;
    let lvl = LoggingLevel::parse(&name).ok_or_else(|| Code::InvalidPayload.failure().with_message("level"))?;
    let ttl: Option<u32> = oxsig::code::field(body, "ttl_secs")?;
    Ok((lvl, ttl))
}

pub fn level_env(lvl: LoggingLevel, until: Option<u64>) -> Envelope {
    let mut e = Envelope::new(CallKind::LogLevel);
    e.body = json!({ "level": lvl.as_str(), "until": until });
    e
}

pub async fn log_level(hub: &Hub, body: &Value) -> AdminResult {
    let (lvl, ttl) = log_level_ask(body)?;
    let from = hub.sender.level(common::clock::steady_ms());
    let until = ttl.map(|t| common::now_ms() + u64::from(t) * 1000);
    hub.sender.set_level(lvl, until.map(common::clock::steady_of));
    let mut units = vec!["hub".to_string()];
    for u in hub.sup.sfu_units() {
        if u.state() != UnitState::Running {
            continue;
        }
        if matches!(hub.bus.call_local(&level_env(lvl, until)).await, Reply::Ok { .. }) {
            units.push(u.id.clone());
        }
    }
    for u in hub.sup.room_units() {
        if u.state() != UnitState::Running {
            continue;
        }
        if matches!(call_room_unit(&u, &level_env(lvl, until)).await, Reply::Ok { .. }) {
            units.push(u.id.clone());
        }
    }
    Ok(json!({ "from": from.as_str(), "to": lvl.as_str(), "until": until, "units": units }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(kv: &[(&str, &str)]) -> std::collections::HashMap<String, String> {
        kv.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn history_ask_needs_user_or_room_and_well_formed_values() {
        let lg = common::policy::Logging::default();
        let now = 10_000_000;
        assert_eq!(history_ask(&q(&[]), &lg, now).unwrap_err().code, 1002);
        assert_eq!(history_ask(&q(&[("session", "abcd1234")]), &lg, now).unwrap_err().code, 1002);
        assert_eq!(history_ask(&q(&[("user", "u"), ("since", "x")]), &lg, now).unwrap_err().code, 1002);
        assert_eq!(history_ask(&q(&[("user", "u"), ("diag", "yes")]), &lg, now).unwrap_err().code, 1002);
        assert_eq!(history_ask(&q(&[("user", "u"), ("since", "9"), ("until", "8")]), &lg, now).unwrap_err().code, 1002);
        let a = history_ask(&q(&[("room", "r"), ("stat", "1")]), &lg, now).unwrap();
        assert_eq!((a.until, a.since), (now, now - lg.history_window_secs as u64 * 1000), "PL-KEY-LOGGING-HISTORY-WINDOW-SECS since 없으면 지금 − 값");
        assert_eq!(
            (a.max, a.stat, a.diag, a.user, a.room.as_deref()),
            (lg.history_max_lines as usize, true, false, None, Some("r")),
            "PL-KEY-LOGGING-HISTORY-MAX-LINES 상한 = 정책값"
        );
    }

    #[test]
    fn the_destroy_confirmation_must_be_epoch_colon_seq() {
        for ok in ["e1:0", "sfu-ab12:42", "a:b:7"] {
            assert!(if_version_form(ok), "stand check — {ok} is a room version");
        }
        for bad in ["garbage", "e1:", ":7", "e1:x1", "e1:+5", "e1:-1", ""] {
            assert!(!if_version_form(bad), "CP-CODE-PRECONDITION-FAILED④ {bad:?} is a malformed confirmation — 1002, not a stale value 3009");
        }
    }
}
