// author: kodeholic (powered by Claude)
// spec: v1.6 · 운영:RULE-TOOL-ONE · 운영:RULE-TOOL-CONTRACT · 운영:RULE-READ-HISTORY · 운영:RULE-RISK-CONFIRM · 운영:RULE-CTL-SUPERVISOR · 운영:RULE-CTL-CUT · 운영:RULE-CTL-ROOM · 운영:RULE-CTL-LOG-LEVEL · 운영:RULE-READ-BUS-ALL · 운영:RULE-READ-BUS-LINKS · 운영:RULE-READ-USER-MEDIA · 운영:RULE-READ-BOT-DIAG · 운영:RULE-READ-ROOM-MATRIX · 정:CAND-OPS-ADMIN-OUTPUT · model: claude-opus-5-5
//! oxadmin — 운영 도구 하나 · 사람이 읽는 표가 기본(`--json` 은 raw) · 붙은 hub 를 매번 stderr 첫 줄에 · 되돌릴 수 없는 것은 도구가 먼저 읽은 판 값을 되싣는다 · `user` 는 두 번 읽어 Δ · `bot-diag` 는 봇 방 진단 파일들을 `ts` 로 합쳐 한 줄씩(사람 칸은 줄에 실린 값 그대로 — 모르면 `-`). · `transit` · `bus --user` · `bus --links`(붙은 hub 하나의 버스 연결) · https hub(`--hub-ca`) · 확인값은 대상마다(유닛 `kill` = `epoch` — `status` 에 없으면 싣지 않는다 · 버스 유닛 `stop` · `kill` · `shutdown` = `hub_id`) · `drops` · `transit` 은 닿은 유닛의 0 도 보인다 · 거절은 서버의 답 그대로(`details` 까지).

mod http;

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::{Value, json};

use http::Hub;

const USAGE: &str = "oxadmin [--hub <host:port|url>] [--hub-ca <hub 인증서 PEM>] [--json] [--api-key K --api-secret S] <명령>
  sfus | sfu <id> | rooms | room <id> | matrix <room> | users | user <id> [--interval-ms <ms>] | snapshot | drops | transit
  bus [--all] [--user <id>] | bus --links | unit list | unit show <id> | load <id> | stop <id> | kill <id> | shutdown
  probe <user> | user-cut <user> | reap <room> <user> | destroy <room> | log-level <level> [--ttl <secs>]
  history <user> [--session <지문>] [--room <R>] [--since <ms>] [--until <ms>] [--diag] [--stat] | history --room <R> …
  bot-diag <room> [--since <ms>] [--until <ms>]";

struct Opts {
    hub: Option<String>,
    hub_ca: Option<String>,
    json: bool,
    api_key: Option<String>,
    api_secret: Option<String>,
    interval_ms: u64,
    all: bool,
    links: bool,
    user: Option<String>,
    ttl: Option<u64>,
    pick: Vec<(&'static str, String)>,
    rest: Vec<String>,
}

fn opts(argv: Vec<String>) -> Result<Opts, String> {
    let mut o = Opts { hub: None, hub_ca: None, json: false, api_key: None, api_secret: None, interval_ms: 1_000, all: false, links: false, user: None, ttl: None, pick: Vec::new(), rest: Vec::new() };
    let mut it = argv.into_iter();
    while let Some(a) = it.next() {
        let mut val = |n: &str| it.next().ok_or_else(|| format!("{n} 에 값이 없다"));
        match a.as_str() {
            "--hub" => o.hub = Some(val("--hub")?),
            "--hub-ca" => o.hub_ca = Some(val("--hub-ca")?),
            "--user" => o.user = Some(val("--user")?),
            "--json" => o.json = true,
            "--api-key" => o.api_key = Some(val("--api-key")?),
            "--api-secret" => o.api_secret = Some(val("--api-secret")?),
            "--interval-ms" => o.interval_ms = val("--interval-ms")?.parse().map_err(|_| "--interval-ms 는 수".to_string())?,
            "--all" => o.all = true,
            "--links" => o.links = true,
            "--ttl" => o.ttl = Some(val("--ttl")?.parse().map_err(|_| "--ttl 은 수".to_string())?),
            "--session" => o.pick.push(("session", val("--session")?)),
            "--room" => o.pick.push(("room", val("--room")?)),
            "--since" => o.pick.push(("since", val("--since")?)),
            "--until" => o.pick.push(("until", val("--until")?)),
            "--diag" => o.pick.push(("diag", "1".into())),
            "--stat" => o.pick.push(("stat", "1".into())),
            "-h" | "--help" => return Err(USAGE.to_string()),
            x if x.starts_with("--") => return Err(format!("모르는 인자 {x}\n{USAGE}")),
            _ => o.rest.push(a),
        }
    }
    Ok(o)
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn cell(v: &Value) -> String {
    match v {
        Value::Null => "-".into(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "yes".into() } else { "no".into() },
        Value::Array(a) => a.iter().map(cell).collect::<Vec<_>>().join(","),
        x => x.to_string(),
    }
}

fn table(rows: &[Value], cols: &[&str]) {
    let cells: Vec<Vec<String>> = rows.iter().map(|r| cols.iter().map(|c| cell(r.get(*c).unwrap_or(&Value::Null))).collect()).collect();
    let mut w: Vec<usize> = cols.iter().map(|c| c.chars().count()).collect();
    for r in &cells {
        for (i, c) in r.iter().enumerate() {
            w[i] = w[i].max(c.chars().count());
        }
    }
    let line = |xs: Vec<String>| xs.iter().enumerate().map(|(i, x)| format!("{x:<width$}", width = w[i])).collect::<Vec<_>>().join("  ");
    println!("{}", line(cols.iter().map(|c| c.to_string()).collect()));
    for r in cells {
        println!("{}", line(r));
    }
    if rows.is_empty() {
        println!("(없음)");
    }
}

fn kv(v: &Value, keys: &[&str]) {
    for k in keys {
        println!("{k:<14} {}", cell(v.get(*k).unwrap_or(&Value::Null)));
    }
}

fn arr<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(|x| x.as_array()).map(|a| a.as_slice()).unwrap_or(&[])
}

struct Ctx {
    hub: Hub,
    json: bool,
}

impl Ctx {
    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        let r = self.hub.request(method, path, body.as_ref())?;
        if r.status >= 300 {
            let f = &r.body;
            let details = f.get("details").map(|d| format!(" details={d}")).unwrap_or_default();
            return Err(format!("HTTP {} — {} {} {}{details}", r.status, cell(f.get("code").unwrap_or(&Value::Null)), cell(f.get("name").unwrap_or(&Value::Null)), f.get("message").map(cell).unwrap_or_default()));
        }
        Ok(r.body)
    }

    fn get(&self, path: &str) -> Result<Value, String> {
        self.call("GET", path, None)
    }

    fn post(&self, path: &str, body: Option<Value>) -> Result<Value, String> {
        self.call("POST", path, body)
    }

    fn raw(&self, v: &Value) -> bool {
        if self.json {
            println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
        }
        self.json
    }
}

fn need<'a>(rest: &'a [String], i: usize, what: &str) -> Result<&'a str, String> {
    rest.get(i).map(|s| s.as_str()).ok_or_else(|| format!("{what} 가 필요하다\n{USAGE}"))
}

fn run(c: &Ctx, o: &Opts) -> Result<(), String> {
    let r = &o.rest;
    let cmd = r.first().map(|s| s.as_str()).ok_or_else(|| USAGE.to_string())?;
    match cmd {
        "sfus" => {
            let v = c.get("/admin/sfus")?;
            if !c.raw(&v) {
                table(arr(&v, "sfus"), &["unit", "sfu_id", "unit_state", "live", "node_live", "addr"]);
            }
        }
        "sfu" => {
            let id = need(r, 1, "유닛 id")?;
            let v = c.get(&format!("/admin/sfus/{}/rooms", enc(id)))?;
            if !c.raw(&v) {
                kv(&v, &["unit", "sfu_id", "total"]);
                table(arr(&v, "rooms"), &["room_id", "members"]);
            }
        }
        "rooms" => {
            let v = c.get("/admin/rooms")?;
            if !c.raw(&v) {
                table(arr(&v, "rooms"), &["room_id", "node", "sfu_id", "members", "member_ids"]);
                println!("total {}", cell(v.get("total").unwrap_or(&Value::Null)));
            }
        }
        "room" => {
            let id = need(r, 1, "방 id")?;
            let v = c.get(&format!("/admin/rooms/{}/snapshot", enc(id)))?;
            if !c.raw(&v) {
                let room = v.get("room").cloned().unwrap_or(Value::Null);
                kv(&room, &["room_id", "name", "capacity", "user_count", "hidden_count", "rec"]);
                let ver = room.get("version").cloned().unwrap_or(Value::Null);
                println!("{:<14} {}:{}", "version", cell(ver.get("epoch").unwrap_or(&Value::Null)), cell(ver.get("seq").unwrap_or(&Value::Null)));
                println!("\n참가자");
                table(arr(&room, "participants"), &["user_id", "participant_type", "select", "role"]);
                println!("\n트랙");
                table(arr(&room, "tracks"), &["type", "track_id", "kind", "user_id", "codec", "active", "muted", "simulcast"]);
                let f = room.get("floor").cloned().unwrap_or(Value::Null);
                println!("\n발언권");
                kv(&f, &["state", "speaker", "priority", "first_rtp_at", "last_rtp_at"]);
                table(arr(&f, "queue"), &["user_id", "priority"]);
                table(arr(&f, "timers"), &["name", "user_id", "at"]);
            }
        }
        "matrix" => matrix(c, need(r, 1, "방 id")?)?,
        "users" => {
            let v = c.get("/admin/users")?;
            if !c.raw(&v) {
                let rows: Vec<Value> = arr(&v, "users")
                    .iter()
                    .map(|u| {
                        let links: Vec<String> = arr(u, "links").iter().map(|l| format!("{}:{}:{}", cell(&l["sfu_id"]), cell(&l["ufrag"]), cell(&l["state"]))).collect();
                        json!({ "session": u["session"], "user_id": u["user_id"], "participant_type": u["participant_type"], "hidden": u["hidden"], "links": links })
                    })
                    .collect();
                table(&rows, &["session", "user_id", "participant_type", "hidden", "links"]);
            }
        }
        "user" => user(c, need(r, 1, "user id")?, o.interval_ms)?,
        "history" => history(c, r.get(1).map(|s| s.as_str()), &o.pick)?,
        "bot-diag" => bot_diag(c, need(r, 1, "방 id")?, &o.pick)?,
        "snapshot" => {
            let v = c.get("/admin/snapshot")?;
            if !c.raw(&v) {
                kv(&v, &["hub_id", "ready", "build", "supervising", "rooms", "users"]);
                table(arr(&v, "sfus"), &["unit", "sfu_id", "unit_state", "live", "node_live"]);
            }
        }
        "drops" => {
            let v = c.get("/admin/drops")?;
            if !c.raw(&v) {
                table(&per_unit_rows(&v), &["unit", "sfu_id", "name", "count"]);
            }
        }
        "transit" => {
            let v = c.get("/admin/transit")?;
            if !c.raw(&v) {
                table(&per_unit_rows(&v), &["unit", "sfu_id", "name", "count"]);
            }
        }
        "bus" if o.links && (o.all || o.user.is_some()) => return Err("bus --links 는 --all · --user 와 함께 쓰지 않는다 — 붙은 hub 하나의 연결을 보인다".into()),
        "bus" if o.links => bus_links(c)?,
        "bus" => bus(c, o.all, o.user.as_deref())?,
        "unit" => match r.get(1).map(|s| s.as_str()) {
            Some("list") => {
                let v = c.get("/admin/supervisor/status")?;
                if !c.raw(&v) {
                    table(arr(&v, "units"), &["id", "kind", "order", "state", "restarts", "epoch", "next_retry_ms"]);
                }
            }
            Some("show") => {
                let id = need(r, 2, "유닛 id")?;
                let v = c.get("/admin/supervisor/status")?;
                let u = arr(&v, "units").iter().find(|u| u["id"].as_str() == Some(id)).cloned().ok_or_else(|| format!("유닛 {id} 없음"))?;
                if !c.raw(&u) {
                    kv(&u, &["id", "kind", "order", "state", "restarts", "epoch", "next_retry_ms"]);
                }
            }
            _ => return Err(format!("unit list | unit show <id>\n{USAGE}")),
        },
        "load" | "stop" | "kill" => {
            let id = need(r, 1, "유닛 id")?;
            let q = if cmd == "load" { String::new() } else { confirm_query(c, cmd, id)? };
            let v = c.post(&format!("/admin/supervisor/{cmd}/{}{q}", enc(id)), None)?;
            if !c.raw(&v) {
                println!("{} {} → {}", cell(&v["id"]), cell(&v["from"]), cell(&v["to"]));
            }
        }
        "shutdown" => {
            let snap = c.get("/admin/snapshot")?;
            let hub_id = snap["hub_id"].as_str().map(|s| s.to_string()).ok_or("hub_id 를 못 읽었다")?;
            eprintln!("confirm={hub_id}");
            let v = c.post(&format!("/admin/supervisor/shutdown?confirm={}", enc(&hub_id)), None)?;
            if !c.raw(&v) {
                println!("accepted={} order={}", cell(&v["accepted"]), cell(&v["order"]));
            }
        }
        "probe" => {
            let u = need(r, 1, "user id")?;
            let v = c.get(&format!("/admin/users/{}/probe", enc(u)))?;
            if !c.raw(&v) {
                for s in arr(&v, "sessions") {
                    if s.get("timeout").and_then(|x| x.as_bool()).unwrap_or(false) {
                        println!("{}  무응답", cell(&s["session"]));
                    } else {
                        println!("{}  {}", cell(&s["session"]), s.get("result").map(|x| x.to_string()).unwrap_or_else(|| "-".into()));
                    }
                }
            }
        }
        "user-cut" => {
            let u = need(r, 1, "user id")?;
            let v = c.post(&format!("/admin/users/{}/cut", enc(u)), None)?;
            if !c.raw(&v) {
                println!("{v}");
            }
        }
        "reap" => {
            let room = need(r, 1, "방 id")?;
            let u = need(r, 2, "user id")?;
            let v = c.post(&format!("/admin/rooms/{}/reap/{}", enc(room), enc(u)), None)?;
            if !c.raw(&v) {
                let ver = &v["version"];
                println!("room={} user={} left={} version={}:{}", cell(&v["room_id"]), cell(&v["user_id"]), cell(&v["left"]), cell(&ver["epoch"]), cell(&ver["seq"]));
            }
        }
        "destroy" => {
            let room = need(r, 1, "방 id")?;
            let snap = c.get(&format!("/admin/rooms/{}/snapshot", enc(room)))?;
            let ver = &snap["room"]["version"];
            let (Some(e), Some(s)) = (ver["epoch"].as_str(), ver["seq"].as_u64()) else { return Err("방 version 을 못 읽었다".into()) };
            let iv = format!("{e}:{s}");
            eprintln!("if_version={iv}");
            let v = c.post(&format!("/admin/rooms/{}/destroy?if_version={}", enc(room), enc(&iv)), None)?;
            if !c.raw(&v) {
                println!("room={} destroyed={} notified={}", cell(&v["room_id"]), cell(&v["destroyed"]), cell(&v["notified"]));
            }
        }
        "log-level" => {
            let level = need(r, 1, "수준")?;
            let mut b = json!({ "level": level });
            if let Some(t) = o.ttl {
                b["ttl_secs"] = json!(t);
            }
            let v = c.post("/admin/log-level", Some(b))?;
            if !c.raw(&v) {
                println!("{} → {} until={} units={}", cell(&v["from"]), cell(&v["to"]), cell(&v["until"]), cell(&v["units"]));
            }
        }
        _ => return Err(format!("모르는 명령 {cmd}\n{USAGE}")),
    }
    Ok(())
}

pub fn per_unit_rows(v: &Value) -> Vec<Value> {
    let mut rows = Vec::new();
    for u in arr(v, "units") {
        let Some(o) = u.as_object() else { continue };
        for (k, x) in o {
            if !matches!(k.as_str(), "unit" | "sfu_id") {
                rows.push(json!({ "unit": u["unit"], "sfu_id": u["sfu_id"], "name": k, "count": x }));
            }
        }
    }
    rows
}

pub fn confirm_kind(units: &Value, cmd: &str, id: &str) -> Result<Option<&'static str>, String> {
    let u = arr(units, "units").iter().find(|u| u["id"].as_str() == Some(id)).ok_or_else(|| format!("유닛 {id} 없음"))?;
    Ok(match (u["kind"].as_str(), u["id"].as_str(), cmd) {
        (Some("inproc"), Some("bus"), "stop" | "kill") => Some("confirm"),
        (Some("process" | "remote"), _, "kill") => Some("if_epoch"),
        _ => None,
    })
}

fn confirm_query(c: &Ctx, cmd: &str, id: &str) -> Result<String, String> {
    let st = c.get("/admin/supervisor/status")?;
    match confirm_kind(&st, cmd, id)? {
        None => Ok(String::new()),
        Some("confirm") => {
            let snap = c.get("/admin/snapshot")?;
            let hub_id = snap["hub_id"].as_str().map(|s| s.to_string()).ok_or("hub_id 를 못 읽었다")?;
            eprintln!("confirm={hub_id}");
            Ok(format!("?confirm={}", enc(&hub_id)))
        }
        Some(_) => {
            let Some(epoch) = arr(&st, "units").iter().find(|u| u["id"].as_str() == Some(id)).and_then(|u| u["epoch"].as_str()) else { return Ok(String::new()) };
            eprintln!("if_epoch={epoch}");
            Ok(format!("?if_epoch={}", enc(epoch)))
        }
    }
}

fn user(c: &Ctx, u: &str, interval_ms: u64) -> Result<(), String> {
    let path = format!("/admin/users/{}/media", enc(u));
    let a = c.get(&path)?;
    std::thread::sleep(Duration::from_millis(interval_ms));
    let b = c.get(&path)?;
    if c.json {
        println!("{}", serde_json::to_string_pretty(&json!({ "first": a, "second": b, "interval_ms": interval_ms })).unwrap_or_default());
        return Ok(());
    }
    println!("user {u} · 두 번 읽음 간격 {interval_ms}ms");
    for (la, lb) in arr(&a, "links").iter().zip(arr(&b, "links")) {
        if let Some(e) = lb.get("error") {
            println!("sfu {} error {}", cell(&lb["sfu_id"]), cell(e));
            continue;
        }
        println!("sfu {} ufrag {} arev {} acked {}", cell(&lb["sfu_id"]), cell(&lb["ufrag"]), cell(&lb["arev"]), cell(&lb["acked"]));
        let ma = arr(la, "mlines");
        let rows: Vec<Value> = arr(lb, "mlines")
            .iter()
            .map(|m| {
                let mid = &m["entry"]["mid"];
                let prev = ma.iter().find(|x| &x["entry"]["mid"] == mid);
                let rw = &m["rewrite"];
                let pw = prev.map(|p| &p["rewrite"]);
                let seq_now = rw["last_seq"].as_u64();
                let seq_before = pw.and_then(|p| p["last_seq"].as_u64());
                let at_now = rw["last_at"].as_u64();
                let at_before = pw.and_then(|p| p["last_at"].as_u64());
                let delta = |a: Option<u64>, b: Option<u64>| match (a, b) {
                    (Some(x), Some(y)) => json!(y as i64 - x as i64),
                    _ => Value::Null,
                };
                let flow = match (seq_before, seq_now, at_before, at_now) {
                    (Some(x), Some(y), Some(t0), Some(t1)) if x != y || t0 != t1 => "흐름",
                    (Some(_), Some(_), _, _) => "멎음",
                    _ => "-",
                };
                let src = match &rw["src"] {
                    Value::Object(_) => format!("{}/{}", cell(&rw["src"]["user_id"]), cell(&rw["src"]["track_id"])),
                    x => cell(x),
                };
                json!({
                    "sfu_id": lb["sfu_id"], "mid": mid, "kind": m["entry"]["kind"], "track_id": m["entry"]["track_id"], "room_id": m["entry"]["room_id"],
                    "src": src, "switches": rw["switches"], "flow": flow,
                    "last_seq": seq_now, "Δseq": delta(seq_before, seq_now), "last_at": at_now, "Δat": delta(at_before, at_now),
                })
            })
            .collect();
        table(&rows, &["sfu_id", "mid", "kind", "track_id", "room_id", "src", "switches", "flow", "last_seq", "Δseq", "last_at", "Δat"]);
    }
    Ok(())
}

const HISTORY_KEYS: &[&str] = &["user", "session", "room", "epoch", "unit", "track", "ssrc", "seq", "floor_sequence", "mbcp_seq", "arev"];
const HISTORY_HEAD: &[&str] = &["ts", "mono", "node", "proc", "kind", "spec", "area", "key", "from", "to", "cause", "msg"];

type Fields = Vec<(String, String)>;

fn ts_us(f: &Fields) -> i64 {
    f.iter().find(|(k, _)| k == "ts").and_then(|(_, v)| chrono::DateTime::parse_from_rfc3339(v).ok()).map(|t| t.timestamp_micros()).unwrap_or(0)
}

fn field<'a>(f: &'a Fields, k: &str) -> &'a str {
    f.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str()).unwrap_or("")
}

fn jsonl(node: &str, f: &Fields) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("node".into(), json!(node));
    for (k, v) in f {
        m.insert(k.clone(), json!(v));
    }
    Value::Object(m)
}

pub fn keys_cell(f: &Fields) -> String {
    HISTORY_KEYS.iter().filter(|k| !field(f, k).is_empty()).map(|k| format!("{k}={}", field(f, k))).collect::<Vec<_>>().join(" ")
}

fn history(c: &Ctx, user: Option<&str>, pick: &[(&str, String)]) -> Result<(), String> {
    let mut q: Vec<String> = user.map(|u| format!("user={}", enc(u))).into_iter().collect();
    q.extend(pick.iter().map(|(k, v)| format!("{k}={}", enc(v))));
    let v = c.get(&format!("/admin/history?{}", q.join("&")))?;
    let mut notes: Vec<Value> = Vec::new();
    let mut boots: Vec<(String, Fields)> = Vec::new();
    let mut rows: Vec<(i64, String, Fields)> = Vec::new();
    for n in arr(&v, "nodes") {
        let node = cell(&n["node"]);
        if let Some(e) = n.get("error") {
            notes.push(json!({ "node": node, "error": e }));
            continue;
        }
        if n.get("truncated").and_then(|t| t.as_bool()) == Some(true) {
            notes.push(json!({ "node": node, "truncated": true }));
        }
        for b in arr(n, "boots") {
            boots.push((node.clone(), common::log::line::fields(b.as_str().unwrap_or(""))));
        }
        for l in arr(n, "lines") {
            let f = common::log::line::fields(l.as_str().unwrap_or(""));
            rows.push((ts_us(&f), node.clone(), f));
        }
    }
    rows.sort_by_key(|r| r.0);
    if c.json {
        for x in &notes {
            println!("{x}");
        }
        for (node, f) in boots.iter().map(|(n, f)| (n, f)).chain(rows.iter().map(|(_, n, f)| (n, f))) {
            println!("{}", jsonl(node, f));
        }
        return Ok(());
    }
    println!("asked {}", cell(v.get("asked").unwrap_or(&Value::Null)));
    for x in &notes {
        match x.get("error") {
            Some(e) => println!("★node {} 못 닿음 — error {}", cell(&x["node"]), cell(e)),
            None => println!("★node {} 잘림 — 앞(오래된 쪽)을 잘랐다(정책 logging.history_max_lines)", cell(&x["node"])),
        }
    }
    let boot_rows: Vec<Value> = boots
        .iter()
        .map(|(n, f)| json!({ "node": n, "proc": field(f, "proc"), "epoch": field(f, "epoch"), "build": field(f, "build"), "ts": field(f, "ts") }))
        .collect();
    println!("\n기동");
    table(&boot_rows, &["node", "proc", "epoch", "build", "ts"]);
    let t0 = rows.first().map(|r| r.0).unwrap_or(0);
    let lines: Vec<Value> = rows
        .iter()
        .map(|(t, n, f)| {
            let step = if field(f, "area").is_empty() {
                String::new()
            } else {
                format!("{} {} {}→{}", field(f, "area"), field(f, "key"), field(f, "from"), field(f, "to"))
            };
            let keys = keys_cell(f);
            let rest: Vec<String> =
                f.iter().filter(|(k, _)| !HISTORY_HEAD.contains(&k.as_str()) && !HISTORY_KEYS.contains(&k.as_str())).map(|(k, v)| format!("{k}={v}")).collect();
            let msg = [field(f, "msg").to_string(), rest.join(" ")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
            json!({
                "+ms": format!("{:.1}", (*t - t0) as f64 / 1000.0),
                "node/proc": format!("{n}/{}", field(f, "proc")),
                "kind": field(f, "kind"),
                "spec": field(f, "spec"),
                "step": step,
                "cause": field(f, "cause"),
                "keys": keys,
                "msg": msg,
            })
        })
        .collect();
    println!("\n사건 {}", lines.len());
    table(&lines, &["+ms", "node/proc", "kind", "spec", "step", "cause", "keys", "msg"]);
    Ok(())
}

fn bus(c: &Ctx, all: bool, user: Option<&str>) -> Result<(), String> {
    let uq = user.map(|u| format!("user={}", enc(u)));
    if !all {
        let v = c.get(&match &uq {
            Some(q) => format!("/admin/bus?{q}"),
            None => "/admin/bus".to_string(),
        })?;
        if !c.raw(&v) {
            kv(&v, &["node", "inst", "namespace", "listen", "connect"]);
            println!("\npeers");
            table(arr(&v, "peers"), &["node", "role", "links"]);
            println!("\nnodes");
            table(arr(&v, "nodes"), &["node", "inst", "self"]);
            println!("\nrooms_seen");
            table(arr(&v, "rooms_seen"), &["room_id", "node", "inst"]);
            println!("\nisolated {}", cell(v.get("isolated").unwrap_or(&Value::Null)));
            println!("last_event {}", cell(v.get("last_event").unwrap_or(&Value::Null)));
            println!("sess {}", cell(v.get("sess").unwrap_or(&Value::Null)));
            println!("\next");
            match v.get("ext").and_then(Value::as_array) {
                Some(rows) => table(rows, &["key", "pending", "conns"]),
                None => println!("{}", cell(v.get("ext").unwrap_or(&Value::Null))),
            }
        }
        return Ok(());
    }
    let v = c.get(&match &uq {
        Some(q) => format!("/admin/bus?all=1&{q}"),
        None => "/admin/bus?all=1".to_string(),
    })?;
    if c.raw(&v) {
        return Ok(());
    }
    let views = bus_views(&v);
    let rows: Vec<Value> = views
        .iter()
        .map(|(n, s)| match s {
            Some((s, r)) => json!({ "node": n, "sees": s, "rooms": r.len() }),
            None => json!({ "node": n, "sees": "error", "rooms": "error" }),
        })
        .collect();
    table(&rows, &["node", "sees", "rooms"]);
    if bus_agree(&views) {
        println!("합의: 전 node 가 같은 것을 본다");
        return Ok(());
    }
    println!("불일치: node 마다 보는 것이 다르다(또는 못 닿은 node 가 있다)");
    let diff = rooms_diff(&views);
    if !diff.is_empty() {
        println!("\nrooms_seen 다름");
        table(&diff, &["room", "seen_by", "missing_on"]);
    }
    Ok(())
}

fn bus_links(c: &Ctx) -> Result<(), String> {
    let v = c.get("/admin/bus/links")?;
    if c.raw(&v) {
        return Ok(());
    }
    kv(&v, &["node", "inst", "lease_ms", "isolated_since_ms"]);
    println!("\npeers");
    table(&link_rows(&v), &["node", "role", "session", "age_ms", "idle_ms", "control", "declare", "request", "data", "dropped", "refused"]);
    println!("\nunits");
    table(arr(&v, "units"), &["unit", "role", "peer", "unit_state"]);
    Ok(())
}

fn link_rows(v: &Value) -> Vec<Value> {
    arr(v, "peers")
        .iter()
        .map(|p| {
            let (s, q) = (&p["session"], &p["queued"]);
            json!({
                "node": p["node"], "role": p["role"], "session": format!("{}/{}/{}", cell(&s["dialer"]), cell(&s["boot"]), cell(&s["sno"])),
                "age_ms": p["age_ms"], "idle_ms": p["idle_ms"],
                "control": q["control"], "declare": q["declare"], "request": q["request"], "data": q["data"],
                "dropped": p["dropped"], "refused": p["refused"],
            })
        })
        .collect()
}

type BusView = (String, Option<(Vec<String>, BTreeSet<String>)>);

fn bus_views(v: &Value) -> Vec<BusView> {
    arr(v, "nodes")
        .iter()
        .map(|n| {
            let seen = n.get("bus").map(|b| {
                let mut nodes: Vec<String> = arr(b, "nodes").iter().map(|x| format!("{}/{}", cell(&x["node"]), cell(&x["inst"]))).collect();
                nodes.sort();
                let rooms: BTreeSet<String> = arr(b, "rooms_seen").iter().map(|x| format!("{}@{}/{}", cell(&x["room_id"]), cell(&x["node"]), cell(&x["inst"]))).collect();
                (nodes, rooms)
            });
            (cell(&n["node"]), seen)
        })
        .collect()
}

fn bus_agree(views: &[BusView]) -> bool {
    let first = views.first().and_then(|x| x.1.as_ref()).map(|x| x.0.clone());
    !views.is_empty() && views.iter().all(|(_, s)| s.as_ref().map(|x| x.0.clone()) == first) && first.is_some() && rooms_diff(views).is_empty()
}

fn room_owner(room: &str) -> &str {
    room.rsplit_once('@').map(|(_, at)| at.split_once('/').map_or(at, |(n, _)| n)).unwrap_or("")
}

fn rooms_diff(views: &[BusView]) -> Vec<Value> {
    let all: BTreeSet<&String> = views.iter().filter_map(|(_, s)| s.as_ref()).flat_map(|(_, r)| r.iter()).collect();
    all.into_iter()
        .filter_map(|room| {
            let (with, without): (Vec<&BusView>, Vec<&BusView>) =
                views.iter().filter(|(n, s)| s.is_some() && n != room_owner(room)).partition(|(_, s)| s.as_ref().is_some_and(|(_, r)| r.contains(room)));
            (!without.is_empty()).then(|| json!({ "room": room, "seen_by": with.iter().map(|x| x.0.clone()).collect::<Vec<_>>(), "missing_on": without.iter().map(|x| x.0.clone()).collect::<Vec<_>>() }))
        })
        .collect()
}

const MATRIX_BITS: &[(u32, &str)] = &[
    (0, "SUB_DOWN"),
    (1, "PUB_DOWN"),
    (2, "CONNECTING"),
    (8, "PUB_SILENT"),
    (9, "NO_FLOOR"),
    (10, "PUB_MUTED"),
    (16, "CODEC_UNABLE"),
    (17, "SUB_PAUSED"),
    (18, "UNPLACED"),
    (19, "NOT_READY"),
    (20, "GATE_LEAK"),
    (21, "KEY_REPEAT"),
    (22, "KEY_STARVED"),
    (23, "KEY_WAIT"),
    (24, "BWE_PAUSE"),
    (25, "LAYER_GONE"),
    (26, "LAYER_LOW"),
    (27, "SENT_ZERO"),
    (28, "DEGRADED"),
    (29, "FLOW"),
];
const MATRIX_FLOW: u64 = 1 << 29;

fn matrix_names(bits: &Value) -> String {
    let b = bits.as_u64().unwrap_or(0);
    let v: Vec<&str> = MATRIX_BITS.iter().filter(|(n, _)| b & (1 << n) != 0).map(|(_, s)| *s).collect();
    if v.is_empty() { "-".into() } else { v.join("|") }
}

fn matrix(c: &Ctx, room: &str) -> Result<(), String> {
    let path = format!("/admin/rooms/{}/matrix", enc(room));
    let first = c.get(&path)?;
    let v = if first["settled"] == true {
        first
    } else {
        std::thread::sleep(Duration::from_millis(first["period_ms"].as_u64().unwrap_or(1_000) + 200));
        c.get(&path)?
    };
    if c.raw(&v) {
        return Ok(());
    }
    kv(&v, &["room_id", "sfu_id", "now", "hidden_count", "omitted", "floor"]);
    let (people, tracks) = (arr(&v, "people"), arr(&v, "tracks"));
    let named = |rows: &[Value]| -> Vec<Value> {
        rows.iter()
            .map(|r| {
                let mut r = r.clone();
                r["state"] = json!(matrix_names(&r["bits"]));
                r
            })
            .collect()
    };
    println!("\n사람");
    table(&named(people), &["user_id", "participant_type", "state", "sub_heard_at", "pub_heard_at"]);
    println!("\n트랙");
    table(&named(tracks), &["track_id", "user_id", "kind", "duplex", "codec", "ssrc", "state"]);
    let mut flowing = 0;
    let mut rows = Vec::new();
    for mut r in named(arr(&v, "cells")) {
        if r["bits"].as_u64() == Some(MATRIX_FLOW) {
            flowing += 1;
            continue;
        }
        let of = |k: &str, l: &[Value], f: &str| r[k].as_u64().and_then(|i| l.get(i as usize)).map(|x| x[f].clone()).unwrap_or(Value::Null);
        let (to, from, kind) = (of("u", people, "user_id"), of("t", tracks, "user_id"), of("t", tracks, "kind"));
        r["to"] = to;
        r["from"] = from;
        r["kind"] = kind;
        rows.push(r);
    }
    println!("\n칸 — FLOW 만 참 {flowing} · 나머지 {}", rows.len());
    table(&rows, &["to", "from", "kind", "state", "why", "sent", "expected", "waited_ms", "plis", "keys", "layer", "cap", "mid", "ssrc"]);
    Ok(())
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let o = match opts(argv) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let ca = match o.hub_ca.as_deref().map(std::fs::read).transpose() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("[oxadmin] --hub-ca: {e}");
            std::process::exit(2);
        }
    };
    let hub = match Hub::resolve_with(o.hub.as_deref(), std::env::var("OXADMIN_URL").ok(), ca.as_deref()) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("[oxadmin] {e}");
            std::process::exit(2);
        }
    };
    eprintln!("[oxadmin] hub={} ({})", hub.url, hub.source);
    let token = match (&o.api_key, &o.api_secret) {
        (Some(k), Some(s)) => match http::sign(k, s) {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("[oxadmin] 서명 실패: {e}");
                std::process::exit(2);
            }
        },
        _ => None,
    };
    if token.is_none() && !hub.loopback() {
        eprintln!("[oxadmin] 원격 hub 는 --api-key · --api-secret 로 서명해야 한다");
        std::process::exit(2);
    }
    let c = Ctx { hub: hub.with_token(token), json: o.json };
    if let Err(e) = run(&c, &o) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod bus_tests {
    use super::*;

    fn view(rooms: &[(&str, &str)]) -> Value {
        json!({ "nodes": [{ "node": "node-a", "inst": "1" }, { "node": "node-b", "inst": "2" }, { "node": "node-c", "inst": "3" }], "rooms_seen": rooms.iter().map(|(r, n)| json!({ "room_id": r, "node": n, "inst": "9" })).collect::<Vec<_>>() })
    }

    fn all(a: &[(&str, &str)], b: &[(&str, &str)], c: &[(&str, &str)]) -> Value {
        json!({ "nodes": [{ "node": "node-a", "bus": view(a) }, { "node": "node-b", "bus": view(b) }, { "node": "node-c", "bus": view(c) }] })
    }

    #[test]
    fn owner_does_not_list_its_own_room_and_that_is_agreement() {
        let v = bus_views(&all(&[("r1", "node-c")], &[("r1", "node-c")], &[]));
        assert!(bus_agree(&v), "rooms_seen 은 자기 방을 빼고 낸다 — 주인 node 에 없는 것은 어긋남이 아니다");
        assert!(rooms_diff(&v).is_empty());
    }

    #[test]
    fn same_nodes_but_a_room_left_on_one_node_is_not_agreement() {
        let v = bus_views(&all(&[("r1", "node-c")], &[], &[]));
        assert!(!bus_agree(&v), "node 목록이 같아도 남의 방 라우팅이 한 node 에만 남으면 합의가 아니다");
        let d = rooms_diff(&v);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0]["room"], "r1@node-c/9");
        assert_eq!(d[0]["missing_on"], json!(["node-b"]));
    }

    #[test]
    fn unreachable_node_is_not_agreement() {
        assert!(bus_agree(&bus_views(&all(&[], &[], &[]))));
        let mut v = all(&[], &[], &[]);
        v["nodes"][1].as_object_mut().unwrap().remove("bus");
        assert!(!bus_agree(&bus_views(&v)));
    }
}

fn bot_diag(c: &Ctx, room: &str, pick: &[(&str, String)]) -> Result<(), String> {
    let q: Vec<String> = pick.iter().filter(|(k, _)| matches!(*k, "since" | "until")).map(|(k, v)| format!("{k}={}", enc(v))).collect();
    let path = if q.is_empty() { format!("/admin/rooms/{}/bot-diag", enc(room)) } else { format!("/admin/rooms/{}/bot-diag?{}", enc(room), q.join("&")) };
    let v = c.get(&path)?;
    let mut rows: Vec<(u64, String, Value)> = Vec::new();
    let mut cut: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    for f in arr(&v, "files") {
        let node = cell(&f["node"]);
        if f.get("truncated").and_then(Value::as_bool) == Some(true) {
            cut.push(node.clone());
        }
        let raw: Vec<&str> = arr(f, "lines").iter().filter_map(Value::as_str).collect();
        let r = read_diag_file(&raw);
        if r.broken > 0 {
            notes.push(format!("★node {node} 깨진 줄 {}", r.broken));
        }
        for u in &r.unclosed {
            notes.push(format!("★node {node} 여는 줄 ts={} {}", u.open_ts, if u.last { "닫힘 기록 없음(아직 열림 또는 비정상 종료)" } else { "닫힘 기록 없음(비정상 종료 추정)" }));
        }
        rows.extend(r.lines.into_iter().map(|l| (l["ts"].as_u64().unwrap_or(0), node.clone(), l)));
    }
    rows.sort_by_key(|r| r.0);
    if c.json {
        for n in &cut {
            eprintln!("★node {n} 잘림 — 앞(오래된 쪽)을 잘랐다(정책 logging.history_max_lines)");
        }
        for n in &notes {
            eprintln!("{n}");
        }
        for (_, node, l) in &rows {
            let mut o = l.clone();
            if let Some(m) = o.as_object_mut() {
                m.insert("node".into(), json!(node));
            }
            println!("{o}");
        }
        return Ok(());
    }
    println!("room {room} · 파일 {} · 줄 {}", arr(&v, "files").len(), rows.len());
    for n in &cut {
        println!("★node {n} 잘림 — 앞(오래된 쪽)을 잘랐다(정책 logging.history_max_lines)");
    }
    for n in &notes {
        println!("{n}");
    }
    let t0 = rows.first().map(|r| r.0).unwrap_or(0);
    for (t, node, l) in &rows {
        println!("{}", diag_row(*t - t0.min(*t), t0, node, l));
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
pub struct Unclosed {
    pub open_ts: u64,
    pub last: bool,
}

pub struct DiagFile {
    pub lines: Vec<Value>,
    pub broken: usize,
    pub unclosed: Vec<Unclosed>,
}

pub fn read_diag_file(raw: &[&str]) -> DiagFile {
    let mut out = DiagFile { lines: Vec::new(), broken: 0, unclosed: Vec::new() };
    let mut open: Option<u64> = None;
    for t in raw {
        let Ok(l) = serde_json::from_str::<Value>(t) else {
            out.broken += 1;
            continue;
        };
        if !l.is_object() {
            out.broken += 1;
            continue;
        }
        match l["line"].as_str() {
            Some("open") => {
                if let Some(ts) = open.replace(l["ts"].as_u64().unwrap_or(0)) {
                    out.unclosed.push(Unclosed { open_ts: ts, last: false });
                }
            }
            Some("close") => open = None,
            _ => {}
        }
        out.lines.push(l);
    }
    if let Some(ts) = open {
        out.unclosed.push(Unclosed { open_ts: ts, last: true });
    }
    out
}

fn short(v: &Value) -> String {
    match v {
        Value::Null => "-".into(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "y".into() } else { "n".into() },
        Value::Number(n) => n.as_f64().map(|f| if f.fract() == 0.0 { format!("{f}") } else { format!("{f:.3}") }).unwrap_or_else(|| n.to_string()),
        x => x.to_string(),
    }
}

fn events_cell(l: &Value) -> String {
    arr(l, "events")
        .iter()
        .map(|e| {
            let extra: Vec<String> = e.as_object().map(|o| o.iter().filter(|(k, _)| !matches!(k.as_str(), "at" | "what")).map(|(k, v)| format!("{k}={}", short(v))).collect()).unwrap_or_default();
            if extra.is_empty() { cell(&e["what"]) } else { format!("{}({})", cell(&e["what"]), extra.join(",")) }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn bot_cell(b: &Value) -> String {
    let v = &b["voice"];
    let mut out = vec![format!("voice={}", short(&v["state"]))];
    if let Some(l) = v.get("last") {
        out.push(format!("last={}/{}/{}", short(&l["heard"]), short(&l["sent"]), short(&l["tail"])));
    }
    for m in arr(b, "video") {
        out.push(format!("vid[in={} key={} out={} fail={} pli={}{}{}]", short(&m["frames_in"]), short(&m["keyframes_in"]), short(&m["frames_out"]), short(&m["write_fail"]), short(&m["pli_carried"]), m.get("key_size").map(|k| format!(" {}", short(k))).unwrap_or_default(), if m["muted"].as_bool() == Some(true) { " muted" } else { "" }));
    }
    if let Some(c) = b.get("cap") {
        out.push(format!("cap={}", short(c)));
    }
    out.join(" ")
}

pub fn person_cell(p: &Value, t0: u64) -> String {
    let user = cell(&p["user_id"]);
    if let Some(e) = p.get("error") {
        return format!("{user}: 못 물음 {}", e);
    }
    let mut parts = Vec::new();
    for s in arr(p, "sessions") {
        if s.get("timeout").and_then(Value::as_bool) == Some(true) {
            parts.push(format!("{user}: 무응답"));
            continue;
        }
        let r = &s["result"];
        let mut f = Vec::new();
        if let Some(c) = s.get("clock_sync") {
            f.push(format!("clk[rtt={} off={}]", short(&c["rtt_ms"]), short(&c["offset_ms"])));
        }
        for t in arr(r, "pub_tracks").iter().filter(|t| t["kind"].as_str() == Some("audio")) {
            let mut x = format!("mic={} gate={} cap={}", short(&t["mic"]), short(&t["gate"]), short(&t["capture"]));
            if let Some(d) = t.get("device_label") {
                x.push_str(&format!(" dev=\"{}\"", short(d)));
            }
            if let Some(w) = t.get("warm") {
                x.push_str(&format!(" warm={}ms@{}", short(&w["ms"]), short(&w["at"])));
            }
            if let Some(sr) = t.get("media_source") {
                x.push_str(&format!(" tx-lvl={} tx-e={}", short(&sr["audioLevel"]), short(&sr["totalAudioEnergy"])));
            }
            if let Some(fr) = t.get("frames") {
                x.push_str(&format!(" tx-f={}", frames_cell(fr)));
            }
            if let Some(o) = t.get("frames_off") {
                x.push_str(&format!(" tx-f=off:{}", short(o)));
            }
            if let Some(st) = t.get("settings") {
                x.push_str(&format!(" set[ec={} ns={} agc={} sr={} ch={}]", short(&st["echoCancellation"]), short(&st["noiseSuppression"]), short(&st["autoGainControl"]), short(&st["sampleRate"]), short(&st["channelCount"])));
            }
            if let Some(ri) = t.get("remote_inbound") {
                x.push_str(&format!(" rr[rtt={} lost={} frac={} jit={}]", short(&ri["roundTripTime"]), short(&ri["packetsLost"]), short(&ri["fractionLost"]), short(&ri["jitter"])));
            }
            f.push(x);
        }
        for t in arr(r, "pub_tracks").iter().filter(|t| t["kind"].as_str() == Some("video")) {
            if let Some(fr) = t.get("frames") {
                f.push(format!("tx-vf={}", frames_cell(fr)));
            }
        }
        for t in arr(r, "sub_tracks") {
            match t["kind"].as_str() {
                Some("audio") => {
                    let pl = &t["playout"];
                    f.push(format!(
                        "rx-a[{} pkt={} lvl={} e={} dur={} conceal={}/{} play={} mu={} vol={} rs={} adv={}]",
                        short(&t["track_id"]), short(&t["packetsReceived"]), short(&t["audioLevel"]), short(&t["totalAudioEnergy"]), short(&t["totalSamplesDuration"]), short(&t["concealedSamples"]), short(&t["silentConcealedSamples"]),
                        if pl.is_null() { "-".into() } else if pl["paused"].as_bool() == Some(true) { "paused".to_string() } else { "playing".to_string() },
                        short(&pl["muted"]), short(&pl["volume"]), short(&pl["ready_state"]), short(&pl["advancing"])
                    ));
                    if t.get("insertedSamplesForDeceleration").is_some() || t.get("removedSamplesForAcceleration").is_some() {
                        f.push(format!("neteq[dec={} acc={}]", short(&t["insertedSamplesForDeceleration"]), short(&t["removedSamplesForAcceleration"])));
                    }
                    if let Some(fr) = t.get("frames") {
                        f.push(format!("rx-f={}", frames_cell(fr)));
                    }
                    if let Some(o) = t.get("frames_off") {
                        f.push(format!("rx-f=off:{}", short(o)));
                    }
                    if let Some(ps) = t.get("playout_stats") {
                        f.push(format!("po[delay={} n={} synth={}/{}]", short(&ps["totalPlayoutDelay"]), short(&ps["totalSamplesCount"]), short(&ps["synthesizedSamplesDuration"]), short(&ps["synthesizedSamplesEvents"])));
                    }
                }
                Some("video") => {
                    let vw = &t["view"];
                    let vis = arr(vw, "items").iter().filter(|e| e["visible"].as_bool() == Some(true)).count();
                    let ask = &t["ask"];
                    f.push(format!(
                        "rx-v[{} dec={} el={} vis={} paused={} ask={}:{}]",
                        short(&t["track_id"]), short(&t["framesDecoded"]), short(&vw["elements"]), if vw.is_null() { "-".into() } else { vis.to_string() }, short(&t["paused"]), short(&ask["by"]), short(&ask["why"])
                    ));
                    if t.get("freezeCount").is_some() {
                        f.push(format!("freeze={}/{}s", short(&t["freezeCount"]), short(&t["totalFreezesDuration"])));
                    }
                    for rd in arr(vw, "items").iter().filter_map(|e| e.get("render")) {
                        f.push(format!("paint[fps={} p95={} over66={} mt95={}]", short(&rd["fps"]), short(&rd["interval"]["p95"]), short(&rd["over66"]), short(&rd["media_interval"]["p95"])));
                    }
                    if let Some(fr) = t.get("frames") {
                        f.push(format!("rx-vf={}", frames_cell(fr)));
                    }
                }
                _ => {}
            }
        }
        let a = &r["state"]["audio"];
        if !a.is_null() {
            f.push(format!("allow={} sink={}", short(&a["playback_allowed"]), short(&a["sink_id"])));
        }
        if let Some(pg) = r["state"].get("page") {
            f.push(format!("page={}", short(&pg["visibility"])));
        }
        let tr = arr(r, "transitions");
        if !tr.is_empty() {
            let sdk: Vec<String> = tr.iter().filter(|t| t["label"].as_str().is_some_and(|l| l.starts_with("SDK."))).map(|t| format!("{}:{}→{}({})", short(&t["label"]), short(&t["from"]), short(&t["to"]), short(&t["cause"]))).collect();
            f.push(format!("tr={}[{}]", tr.len(), sdk.join(" ")));
        }
        for t in arr(r, "talks") {
            f.push(talk_cell(t, t0));
        }
        for pa in arr(&r["network"], "paths") {
            f.push(format!("path={}/{}→{} rtt={}", short(&pa["local"]["candidateType"]), short(&pa["local"]["protocol"]), short(&pa["remote"]["candidateType"]), short(&pa["currentRoundTripTime"])));
        }
        let pe = arr(r, "page_events");
        if !pe.is_empty() {
            f.push(format!("page[{}]", pe.iter().map(|e| format!("{}{}", short(&e["type"]), at_cell(&e["at"], t0))).collect::<Vec<_>>().join(" ")));
        }
        let ac = arr(r, "actions");
        if !ac.is_empty() {
            f.push(format!("act[{}]", ac.iter().map(|a| format!("{}#{}{}:{}", short(&a["method"]), short(&a["seq"]), at_cell(&a["at"], t0), short(&a["result"]))).collect::<Vec<_>>().join(" ")));
        }
        if let Some(h) = r.get("hardware") {
            f.push(format!("hw[{} {} cores={} mem={} net={}]", short(&h["device"]["model"]), short(&h["device"]["platformVersion"]), short(&h["cores"]), short(&h["memory_gb"]), short(&h["connection"]["effectiveType"])));
        }
        parts.push(format!("{user}: {}", f.join(" ")));
    }
    parts.join(" ; ")
}

fn frames_cell(fr: &Value) -> String {
    format!("{}/{}ms/p95={}/over={}/seq={}/empty={}", short(&fr["n"]), short(&fr["ms"]), short(&fr["arrival"]["p95"]), short(&fr["arrival"]["over"]), short(&fr["seq_breaks"]), short(&fr["empty"]))
}

fn at_cell(at: &Value, t0: u64) -> String {
    at.as_f64().map(|a| format!("@+{}", (a as i64) - (t0 as i64))).unwrap_or_default()
}

fn talk_cell(t: &Value, t0: u64) -> String {
    let mut x = format!("talk-{}{}~{}[{}", short(&t["dir"]), at_cell(&t["from"], t0), at_cell(&t["to"], t0).trim_start_matches('@'), frames_cell(&t["frames"]));
    if let Some(d) = t.get("dtx_frames") {
        x.push_str(&format!(" dtx={}", short(d)));
    }
    if let Some(lb) = t.get("loopback") {
        x.push_str(&format!(" loop={}→{}ms head={} tail={} mid={} extra={}", short(&lb["sent_ms"]), short(&lb["got_ms"]), short(&lb["start_loss_ms"]), short(&lb["end_loss_ms"]), short(&lb["mid_lost_frames"]), short(&lb["extra_after"])));
    }
    x.push(']');
    x
}

fn diag_row(dt: u64, t0: u64, node: &str, l: &Value) -> String {
    let what = cell(&l["line"]);
    let why = l.get("why").map(cell).unwrap_or_default();
    let mut s = format!("+{dt:>7}ms {node} {what:<5} {why:<9}");
    let ev = events_cell(l);
    if !ev.is_empty() {
        s.push_str(&format!(" · {ev}"));
    }
    if what == "open" {
        s.push_str(&format!(" · kind={} bot={} build={}", cell(&l["kind"]), cell(&l["bot_user"]), cell(&l["build"])));
    }
    if l.get("bot").is_some_and(|b| !b.is_null()) {
        s.push_str(&format!(" · bot {}", bot_cell(&l["bot"])));
    }
    for p in arr(l, "probes") {
        s.push_str(&format!(" · {}", person_cell(p, t0)));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_diag_counts_broken_lines_and_names_runs_without_a_close() {
        let raw = [
            r#"{"line":"open","ts":10,"n":0}"#,
            r#"{"line":"probe","ts":11,"n":1}"#,
            r#"{"line":"probe","ts":12,"n":"#,
            r#"{"line":"open","ts":20,"n":0}"#,
            r#"{"line":"close","ts":30,"n":1}"#,
            r#"[1,2]"#,
            r#"{"line":"open","ts":40,"n":0}"#,
        ];
        let r = read_diag_file(&raw);
        assert_eq!(r.broken, 2, "운영:RULE-TOOL-ONE bot-diag 깨진 줄은 줄로 보이지 않고 센다");
        assert_eq!(r.lines.len(), 5);
        assert_eq!(r.unclosed, vec![Unclosed { open_ts: 10, last: false }, Unclosed { open_ts: 40, last: true }], "운영:RULE-TOOL-ONE bot-diag 닫힘 기록 없음 — 다음 여는 줄이 온 실행 · 파일 끝 실행");
        let clean = read_diag_file(&[r#"{"line":"open","ts":1}"#, r#"{"line":"close","ts":2}"#]);
        assert_eq!((clean.broken, clean.unclosed.len()), (0, 0));
    }

    #[test]
    fn person_cell_shows_clock_sync_frames_off_and_sender_reports() {
        let p = json!({ "user_id": "u1", "sessions": [{ "session": "s", "clock_sync": { "rtt_ms": 8, "offset_ms": -3 }, "result": {
            "pub_tracks": [{ "kind": "audio", "frames_off": "occupied", "settings": { "echoCancellation": true, "noiseSuppression": false, "autoGainControl": true, "sampleRate": 48000, "channelCount": 1 }, "remote_inbound": { "roundTripTime": 0.02, "packetsLost": 3, "fractionLost": 0.0, "jitter": 0.004 } }],
            "sub_tracks": [{ "kind": "audio", "track_id": "t1", "frames_off": "disabled", "playout_stats": { "totalPlayoutDelay": 12.5, "totalSamplesCount": 96000, "synthesizedSamplesDuration": 0.12, "synthesizedSamplesEvents": 2 } }]
        } }] });
        let c = person_cell(&p, 0);
        for want in ["clk[rtt=8 off=-3]", "tx-f=off:occupied", "set[ec=y ns=n agc=y sr=48000 ch=1]", "rr[rtt=0.020 lost=3", "rx-f=off:disabled", "po[delay=12.500 n=96000 synth=0.120/2]"] {
            assert!(c.contains(want), "운영:RULE-TOOL-ONE bot-diag 칸 {want} — {c}");
        }
    }

    #[test]
    fn person_cell_shows_what_the_line_carries_and_dash_for_unknown() {
        let p = json!({ "user_id": "u1", "sessions": [{ "session": "s", "result": {
            "pub_tracks": [{ "kind": "audio", "mic": "cold", "gate": "closed", "capture": "cold", "device_label": "Mic A", "warm": { "at": 5, "ms": 412 } }],
            "sub_tracks": [{ "kind": "audio", "track_id": "t1", "packetsReceived": 10, "concealedSamples": 3, "silentConcealedSamples": 1, "playout": { "paused": true, "muted": false, "volume": 1, "ready_state": 4, "advancing": false } },
                           { "kind": "video", "track_id": "t2", "framesDecoded": 9, "paused": true, "view": { "elements": 1, "items": [{ "visible": false }] }, "ask": { "by": "adaptive", "why": "hidden" } }],
            "state": { "audio": { "playback_allowed": true } },
            "transitions": [{ "label": "SDK.adaptive", "from": "shown", "to": "hidden", "cause": "hidden" }]
        } }] });
        let c = person_cell(&p, 0);
        for want in ["mic=cold gate=closed cap=cold", "dev=\"Mic A\"", "warm=412ms@5", "rx-a[t1 pkt=10 lvl=- e=- dur=- conceal=3/1 play=paused mu=n vol=1 rs=4 adv=n]", "rx-v[t2 dec=9 el=1 vis=0 paused=y ask=adaptive:hidden]", "allow=y", "tr=1[SDK.adaptive:shown→hidden(hidden)]"] {
            assert!(c.contains(want), "{want} in {c}");
        }
        let q = json!({ "user_id": "u1", "sessions": [{ "session": "s", "result": {
            "talks": [{ "dir": "rx", "from": 1000, "to": 2000, "frames": { "n": 41, "ms": 840, "arrival": { "p95": 22.0, "over": 0 }, "seq_breaks": 0, "empty": 0 }, "loopback": { "sent_ms": 1000, "got_ms": 840, "start_loss_ms": 60, "end_loss_ms": 100, "mid_lost_frames": 1, "extra_after": 6 } }],
            "page_events": [{ "type": "visibilitychange" }],
            "actions": [{ "seq": 7, "at": 900, "method": "ptt.press", "result": "ok" }],
            "hardware": { "device": { "model": "SM-S918N", "platformVersion": "14.0.0" }, "cores": 8 },
            "network": { "paths": [{ "local": { "candidateType": "srflx", "protocol": "udp" }, "remote": { "candidateType": "host" }, "currentRoundTripTime": 0.02 }] }
        } }] });
        let d = person_cell(&q, 0);
        for want in ["talk-rx@+1000~+2000[41/840ms/p95=22/over=0/seq=0/empty=0 loop=1000→840ms head=60 tail=100 mid=1 extra=6]", "page[visibilitychange]", "act[ptt.press#7@+900:ok]", "hw[SM-S918N 14.0.0 cores=8 mem=- net=-]", "path=srflx/udp→host rtt=0.020"] {
            assert!(d.contains(want), "{want} in {d}");
        }
        assert_eq!(person_cell(&json!({ "user_id": "u", "sessions": [{ "session": "s", "timeout": true }] }), 0), "u: 무응답");
        assert!(person_cell(&json!({ "user_id": "u", "error": { "status": 404, "code": 3002 } }), 0).starts_with("u: 못 물음"));
    }
}


#[cfg(test)]
mod ctl_tests {
    use super::*;

    #[test]
    fn drops_and_transit_show_every_name_of_a_reached_unit_even_at_zero() {
        let v = json!({ "units": [{ "unit": "hub", "log_queue_full": 0, "bus_ev_drop": 0 }, { "unit": "n1", "sfu_id": "e1", "le_1ms": 3 }, { "unit": "rec-n1", "error": 5001 }] });
        let rows = per_unit_rows(&v);
        let names: Vec<(String, String)> = rows.iter().map(|r| (cell(&r["unit"]), cell(&r["name"]))).collect();
        assert!(names.contains(&("hub".into(), "log_queue_full".into())) && names.contains(&("hub".into(), "bus_ev_drop".into())), "운영:RULE-READ-DROPS 유닛마다 — 닿은 유닛의 0 도 보인다(「(없음)」과 갈린다): {names:?}");
        assert!(names.contains(&("rec-n1".into(), "error".into())), "못 닿은 유닛은 error 로");
        assert!(rows.iter().any(|r| r["name"] == "le_1ms" && r["sfu_id"] == "e1"), "운영:RULE-TOOL-ONE transit — 구간 칸 그대로");
    }

    #[test]
    fn the_tool_reads_the_confirmation_each_target_needs() {
        let st = json!({ "units": [{ "id": "bus", "kind": "inproc" }, { "id": "log", "kind": "inproc" }, { "id": "n1", "kind": "process", "epoch": "e1" }, { "id": "rec-n1", "kind": "process", "epoch": "e2" }, { "id": "far", "kind": "remote" }] });
        assert_eq!(confirm_kind(&st, "stop", "bus"), Ok(Some("confirm")), "운영:RULE-RISK-CONFIRM — 버스 유닛 stop 은 node 종료라 hub id");
        assert_eq!(confirm_kind(&st, "kill", "bus"), Ok(Some("confirm")));
        assert_eq!(confirm_kind(&st, "kill", "rec-n1"), Ok(Some("if_epoch")), "녹음 · 봇 유닛 kill 도 epoch");
        assert_eq!(confirm_kind(&st, "kill", "far"), Ok(Some("if_epoch")));
        assert_eq!(confirm_kind(&st, "stop", "n1"), Ok(None), "process 유닛 stop 은 되돌릴 수 있음");
        assert_eq!(confirm_kind(&st, "kill", "log"), Ok(None), "로거는 서버가 거절한다 — 확인값을 지어 싣지 않는다");
        assert!(confirm_kind(&st, "kill", "nope").is_err());
    }

    #[test]
    fn kill_sends_what_status_shows_and_prints_the_answer_as_it_came() {
        use std::io::{Read, Write};
        for (unit, sent, answer, wants) in [
            (json!({ "id": "n1", "kind": "process", "state": "Blocked" }), "/admin/supervisor/kill/n1", (409, json!({ "code": 3009, "name": "PRECONDITION_FAILED", "message": "not running", "details": { "expected": "Running", "actual": "Blocked" } })), vec!["HTTP 409", "3009", "not running", r#""actual":"Blocked""#]),
            (json!({ "id": "n1", "kind": "process", "state": "Stopping" }), "/admin/supervisor/kill/n1", (400, json!({ "code": 1003, "name": "MISSING_FIELD", "message": "if_epoch" })), vec!["HTTP 400", "1003", "if_epoch"]),
            (json!({ "id": "n1", "kind": "process", "state": "Running", "epoch": "e1" }), "/admin/supervisor/kill/n1?if_epoch=e1", (200, json!({ "id": "n1", "from": "Running", "to": "Down" })), vec![]),
        ] {
            let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
            let port = l.local_addr().expect("addr").port();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                for mut s in l.incoming().flatten() {
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).unwrap_or(0);
                    let line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or_default().to_string();
                    let (status, body) = if line.starts_with("GET /admin/supervisor/status ") { (200, json!({ "units": [unit] })) } else { answer.clone() };
                    let _ = tx.send(line);
                    let body = body.to_string();
                    let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                }
            });
            let hub = Hub::resolve_with(Some(&format!("127.0.0.1:{port}")), None, None).expect("hub");
            let out = run(&Ctx { hub, json: false }, &opts(vec!["kill".into(), "n1".into()]).expect("opts"));
            let got: Vec<String> = rx.try_iter().collect();
            assert_eq!(got, ["GET /admin/supervisor/status HTTP/1.1".to_string(), format!("POST {sent} HTTP/1.1")], "O-sym-RULE-TOOL-CONTRACT-3① status 에 epoch 가 있을 때만 확인값을 싣고, 없으면 확인값 없이 보낸다: {out:?}");
            assert_eq!(out.is_ok(), wants.is_empty(), "{out:?}");
            let shown = out.err().unwrap_or_default();
            for want in wants {
                assert!(shown.contains(want), "O-sym-RULE-TOOL-CONTRACT-3② 서버의 답을 그대로 보인다 — {want}: {shown}");
            }
        }
    }

    #[test]
    fn history_rows_carry_epoch_and_unit_as_correlation_keys() {
        let f = common::log::line::fields("ts=T mono=1 node=n1 proc=hub kind=ev spec=SV-STATE-UNIT-STATE room=r1 epoch=e9 unit=rec-n1 area=OPS key=rec-n1 from=Starting to=Running cause=hello");
        assert_eq!(keys_cell(&f), "room=r1 epoch=e9 unit=rec-n1", "운영:RULE-TOOL-ONE history 칸 — 상관 키(규격 차례) · epoch · unit 이 표에 보인다");
    }
}
