// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:RULE-BUS-SHAPE · 정:RULE-BUS-KEYSPACE · 정:RULE-BUS-PRESENCE · 정:RULE-BUS-EVENTS · 정:RULE-BUS-REQUEST · 정:IMPL-BUS-FAULTS · 정:RULE-BUS-PUBLIC · 정:CAND-BUS-REQUEST-TIMEOUT · 정:RULE-OPS-DROPS · 정:IMPL-CHAT-FANOUT · 정:RULE-CHAT-EXT-SUB · model: claude-opus-5-5
//! hub 의 버스 — oxmesh router(임베드 · 202610/20261031e) · 토큰 선언 · 방 → node 맵 · 관심 구독 · node 안 Handle · node 사이 요청 · 3rd 연결 위치 토큰(`ext`)을 쥐었다가 연결이 닫히면 놓는다(세션이 다시 서면 그물이 전량 다시 선언).

pub mod placement;
pub mod view;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::envelope::handle::handle_client::HandleClient;
use common::envelope::handle::{CallReq, HelloReq};
use common::envelope::{CallKind, Envelope, Notice, Reply};
use common::keyspace::{Keys, Parsed, Piece};
use oxmesh::{Mesh, Token, TokenEvent};
use oxsig::Code;
use tokio::sync::mpsc;

pub use view::{TokenEv, View};

pub const NODE_CALL_TIMEOUT: Duration = Duration::from_secs(10);
pub const SESS_GET_TIMEOUT: Duration = Duration::from_secs(2);
pub const LOCAL_CALL_TIMEOUT: Duration = Duration::from_secs(10);

pub fn key_piece<'a>(what: &str, s: &'a str) -> Option<Piece<'a>> {
    Piece::new(s)
        .map_err(|f| tracing::info!(kind = "diag", spec = "SV-RULE-BUS-KEYSPACE", what = %what, "in.why" = %f, "outside value is not a key piece — no bus lookup"))
        .ok()
}

pub enum BusEvent {
    RoomNotice { room: String, notice: Notice },
    UserNotice { user: String, notice: Notice },
    RoomDropped(String),
    Query(Query),
}

pub struct Query(oxmesh::Query);

impl Query {
    pub fn key_expr(&self) -> &str {
        self.0.key_expr()
    }

    pub fn payload(&self) -> &[u8] {
        self.0.payload()
    }

    pub fn reply(&self, key: &str, payload: Vec<u8>) {
        self.0.reply(key, payload);
    }

    pub fn reply_err(&self, key: &str, payload: Vec<u8>) {
        self.0.reply_err(key, payload);
    }
}

pub struct BusCfg {
    pub listen: Vec<String>,
    pub advertise: Vec<String>,
    pub connect: Vec<String>,
    pub namespace: String,
}

#[derive(Clone)]
pub struct Local {
    pub client: HandleClient<tonic::transport::Channel>,
    pub epoch: String,
    pub unit: String,
}

pub struct Forward(tokio::task::AbortHandle);

impl Drop for Forward {
    fn drop(&mut self) {
        self.0.abort();
    }
}

type SubMap = Mutex<HashMap<String, (usize, Option<Forward>)>>;

pub struct Link {
    pub peer: String,
    pub router: bool,
    pub dialer: String,
    pub boot: u64,
    pub sno: u64,
    pub age_ms: u64,
    pub idle_ms: u64,
    pub queued: [usize; 4],
    pub dropped: u64,
    pub refused: u64,
}

pub struct Bus {
    pub keys: Keys,
    pub node: String,
    pub inst: String,
    pub cfg_listen: Vec<String>,
    pub cfg_connect: Vec<String>,
    pub view: Mutex<View>,
    session: Mesh,
    pub lease_ms: u64,
    tx: mpsc::UnboundedSender<BusEvent>,
    node_token: Mutex<Option<Token>>,
    sess_tokens: Mutex<HashMap<String, Token>>,
    ext_tokens: Mutex<HashMap<String, Token>>,
    facts_tokens: Mutex<HashMap<String, Token>>,
    owned: Mutex<HashSet<String>>,
    room_subs: SubMap,
    user_subs: SubMap,
    local: Mutex<Option<Local>>,
    keep: Mutex<Vec<Forward>>,
    interest_turn: tokio::sync::Mutex<()>,
    pub malformed: Arc<AtomicU64>,
    pub facts_changed: tokio::sync::Notify,
}

enum Ev {
    Room(String),
    User(String),
}

impl Bus {
    pub fn ev_dropped(&self) -> u64 {
        self.session.dropped()
    }

    pub fn count_malformed(&self) {
        self.malformed.fetch_add(1, Ordering::Relaxed);
    }

    pub async fn open(
        node: &str,
        inst: &str,
        grace_ms: u64,
        z: BusCfg,
    ) -> Result<(Arc<Bus>, mpsc::UnboundedReceiver<BusEvent>), String> {
        let mut mc = oxmesh::Config::router(node);
        mc.listen = z.listen.iter().map(|l| oxmesh::endpoint(l).to_string()).collect();
        mc.advertise = z.advertise.iter().map(|l| oxmesh::endpoint(l).to_string()).collect();
        mc.connect = z.connect.iter().map(|c| oxmesh::endpoint(c).to_string()).collect();
        let lease_ms = mc.lease.as_millis() as u64;
        let session = Mesh::open(mc).await.map_err(|e| format!("mesh open: {e}"))?;
        let (tx, rx) = mpsc::unbounded_channel();
        let bus = Arc::new(Bus {
            keys: Keys::new(&z.namespace),
            node: node.to_string(),
            inst: inst.to_string(),
            cfg_listen: z.listen,
            cfg_connect: z.connect,
            view: Mutex::new(View::new(node, inst, grace_ms)),
            session,
            lease_ms,
            tx,
            node_token: Mutex::new(None),
            sess_tokens: Mutex::new(HashMap::new()),
            ext_tokens: Mutex::new(HashMap::new()),
            facts_tokens: Mutex::new(HashMap::new()),
            owned: Mutex::new(HashSet::new()),
            room_subs: Mutex::new(HashMap::new()),
            user_subs: Mutex::new(HashMap::new()),
            local: Mutex::new(None),
            keep: Mutex::new(Vec::new()),
            interest_turn: tokio::sync::Mutex::new(()),
            malformed: Arc::new(AtomicU64::new(0)),
            facts_changed: tokio::sync::Notify::new(),
        });
        bus.start().await?;
        Ok((bus, rx))
    }

    async fn token_sub(self: &Arc<Self>, key: String) -> Result<Forward, String> {
        let me = Arc::downgrade(self);
        let keys = self.keys.clone();
        let sess = key == self.keys.sess_all();
        let ext = key == self.keys.ext_all();
        let facts = key == self.keys.facts_all();
        let mut sub = self.session.token_sub(&key, true).await.map_err(|e| format!("token sub: {e}"))?;
        let h = tokio::spawn(async move {
            while let Some(ev) = sub.recv().await {
                let Some(b) = me.upgrade() else { break };
                match ev {
                    TokenEvent::Put(k) => {
                        if let Some(room) = b.on_token_sample(&keys, &k, true) {
                            let b = b.clone();
                            tokio::spawn(async move { b.own_room(&room).await });
                        }
                    }
                    TokenEvent::Delete(k) => {
                        let _ = b.on_token_sample(&keys, &k, false);
                    }
                    TokenEvent::BatchEnd if sess => {
                        if let Ok(mut v) = b.view.lock() {
                            v.sessions_followed();
                        }
                    }
                    TokenEvent::BatchEnd if ext => {
                        if let Ok(mut v) = b.view.lock() {
                            v.ext_followed();
                        }
                    }
                    TokenEvent::BatchEnd if facts => {
                        if let Ok(mut v) = b.view.lock() {
                            v.facts_followed();
                        }
                    }
                    TokenEvent::BatchEnd => {}
                }
            }
        });
        Ok(Forward(h.abort_handle()))
    }

    async fn start(self: &Arc<Self>) -> Result<(), String> {
        let node_sub = self.token_sub(self.keys.node_all()).await?;
        let room_sub = self.token_sub(self.keys.room_all()).await?;
        if let Ok(mut k) = self.keep.lock() {
            k.push(node_sub);
            k.push(room_sub);
        }
        let mut q = self.session.queryable(&self.keys.q_node_serve(&self.node)).await.map_err(|e| format!("queryable: {e}"))?;
        let tx = self.tx.clone();
        let qh = tokio::spawn(async move {
            while let Some(query) = q.recv().await {
                if tx.send(BusEvent::Query(Query(query))).is_err() {
                    break;
                }
            }
        });
        if let Ok(mut k) = self.keep.lock() {
            k.push(Forward(qh.abort_handle()));
        }
        let me = Arc::downgrade(self);
        let watch = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let Some(b) = me.upgrade() else { break };
                let linked = b.linked().await;
                let (s, link, live) = match b.view.lock() {
                    Ok(mut v) => {
                        let now = common::clock::steady_ms();
                        let link = v.on_link(linked, now);
                        let s = v.settle(now);
                        let live: Vec<String> = v.nodes.iter().filter(|(_, n)| n.live).map(|(k, n)| format!("{k}/{}", n.inst)).collect();
                        (s, link, live.join(","))
                    }
                    Err(_) => (view::Settled::default(), None, String::new()),
                };
                if link == Some(true) {
                    tracing::info!(kind = "diag", spec = "SV-RULE-BUS-PRESENCE", "bus isolated — no router session heard within half a lease (live view {live})");
                }
                if link == Some(false) {
                    tracing::info!(kind = "diag", spec = "SV-RULE-BUS-PRESENCE", "bus isolation over — a router session heard again (live view {live})");
                }
                for r in s.dropped_rooms {
                    let why = if s.released.contains(&r) { "held room released — not redeclared after isolation" } else { "room token delete settled" };
                    tracing::info!(kind = "diag", spec = "SV-RULE-BUS-EVENTS", room = %r, "drop candidate: {why} (live view {live})");
                    tracing::info!(kind = "diag", spec = "SV-RULE-BUS-EVENTS", room = %r, "room token gone — local routing dropped");
                    let _ = b.tx.send(BusEvent::RoomDropped(r));
                }
            }
        });
        if let Ok(mut k) = self.keep.lock() {
            k.push(Forward(watch.abort_handle()));
        }
        Ok(())
    }

    fn on_token_sample(&self, keys: &Keys, key: &str, put: bool) -> Option<String> {
        let parsed = keys.parse(key);
        let facts = matches!(&parsed, Some(Parsed::Facts { .. }));
        let own = match &parsed {
            Some(Parsed::Room { room, node, .. }) if put && node == &self.node => Some(room.clone()),
            _ => None,
        };
        let ev = match parsed {
            Some(Parsed::Node { node, inst }) if put => TokenEv::NodePut { node, inst },
            Some(Parsed::Node { node, inst }) => TokenEv::NodeDel { node, inst },
            Some(Parsed::Room { room, node, inst }) if put => TokenEv::RoomPut { room, node, inst },
            Some(Parsed::Room { room, node, inst }) => TokenEv::RoomDel { room, node, inst },
            Some(Parsed::Sess { user, node, sid }) if put => TokenEv::SessPut { user, node, sid },
            Some(Parsed::Sess { user, node, sid }) => TokenEv::SessDel { user, node, sid },
            Some(Parsed::Ext { key, node, cid }) if put => TokenEv::ExtPut { key, node, cid },
            Some(Parsed::Ext { key, node, cid }) => TokenEv::ExtDel { key, node, cid },
            Some(Parsed::Facts { key, node, cid }) if put => TokenEv::FactsPut { key, node, cid },
            Some(Parsed::Facts { key, node, cid }) => TokenEv::FactsDel { key, node, cid },
            _ => {
                self.count_malformed();
                return None;
            }
        };
        if let Ok(mut v) = self.view.lock() {
            v.on_token(ev, common::clock::steady_ms());
        }
        if facts {
            self.facts_changed.notify_waiters();
        }
        own
    }

    pub async fn own_room(&self, room: &str) -> bool {
        let fresh = self.owned.lock().map(|mut g| g.insert(room.to_string())).unwrap_or(false);
        if fresh {
            self.interest_room(room, 1).await;
        }
        fresh
    }

    pub async fn disown_room(&self, room: &str) {
        let had = self.owned.lock().map(|mut g| g.remove(room)).unwrap_or(false);
        if had {
            self.interest_room(room, -1).await;
        }
    }

    pub fn owns(&self, room: &str) -> bool {
        self.owned.lock().map(|g| g.contains(room)).unwrap_or(false)
    }

    pub async fn follow_facts(self: &Arc<Self>) -> Result<(), String> {
        if let Ok(mut v) = self.view.lock() {
            v.follow_facts();
        }
        let sub = self.token_sub(self.keys.facts_all()).await?;
        if let Ok(mut k) = self.keep.lock() {
            k.push(sub);
        }
        Ok(())
    }

    pub fn facts_list(&self, key: &str) -> Vec<(String, String)> {
        self.view.lock().ok().and_then(|v| v.facts.as_ref().map(|t| t.list(key))).unwrap_or_default()
    }

    pub async fn declare_facts(&self, key: &str, cid: &str) -> Result<(), String> {
        let t = self.session.declare_token(&self.keys.facts_token(key, &self.node, cid)).await.map_err(|e| format!("facts token: {e}"))?;
        if let Ok(mut g) = self.facts_tokens.lock() {
            g.insert(cid.to_string(), t);
        }
        Ok(())
    }

    pub fn facts_declared(&self) -> usize {
        self.facts_tokens.lock().map(|g| g.len()).unwrap_or(0)
    }

    pub fn undeclare_facts(&self, cid: &str) {
        if let Ok(mut g) = self.facts_tokens.lock() {
            g.remove(cid);
        }
    }

    pub async fn follow_sessions(self: &Arc<Self>) -> Result<(), String> {
        if let Ok(mut v) = self.view.lock() {
            v.follow_sessions();
        }
        let sub = self.token_sub(self.keys.sess_all()).await?;
        if let Ok(mut k) = self.keep.lock() {
            k.push(sub);
        }
        Ok(())
    }

    pub async fn follow_ext(self: &Arc<Self>) -> Result<(), String> {
        if let Ok(mut v) = self.view.lock() {
            v.follow_ext();
        }
        let sub = self.token_sub(self.keys.ext_all()).await?;
        if let Ok(mut k) = self.keep.lock() {
            k.push(sub);
        }
        Ok(())
    }

    pub fn ext_list(&self, key: &str) -> Vec<(String, String)> {
        self.view.lock().ok().and_then(|v| v.ext.as_ref().map(|t| t.list(key))).unwrap_or_default()
    }

    pub fn ext_following(&self) -> Option<bool> {
        self.view.lock().ok().and_then(|v| v.ext.as_ref().map(|t| t.following))
    }

    pub fn follows_sessions(&self) -> bool {
        self.view.lock().map(|v| v.sess.as_ref().is_some_and(|t| t.following)).unwrap_or(false)
    }

    pub fn fanout_scope(&self, roster: Option<Result<Vec<String>, Code>>) -> Option<Vec<String>> {
        self.view.lock().ok().and_then(|v| v.fanout_scope(roster))
    }

    pub async fn declare_self(&self) -> Result<(), String> {
        let t = self.session.declare_token(&self.keys.node_token(&self.node, &self.inst)).await.map_err(|e| format!("node token: {e}"))?;
        if let Ok(mut g) = self.node_token.lock() {
            g.replace(t);
        }
        if let Ok(mut v) = self.view.lock() {
            v.self_declared = true;
        }
        Ok(())
    }

    pub fn self_declared(&self) -> bool {
        self.view.lock().map(|v| v.self_declared).unwrap_or(false)
    }

    pub async fn declare_sess(&self, user: &str, sid: &str) {
        let key = self.keys.sess_token(user, &self.node, sid);
        if let Ok(t) = self.session.declare_token(&key).await
            && let Ok(mut g) = self.sess_tokens.lock()
        {
            g.insert(sid.to_string(), t);
        }
    }

    pub fn undeclare_sess(&self, sid: &str) {
        if let Ok(mut g) = self.sess_tokens.lock() {
            g.remove(sid);
        }
    }

    pub async fn declare_ext(&self, key: &str, cid: &str) -> Result<(), String> {
        let t = self.session.declare_token(&self.keys.ext_token(key, &self.node, cid)).await.map_err(|e| format!("ext token: {e}"))?;
        if let Ok(mut g) = self.ext_tokens.lock() {
            g.insert(cid.to_string(), t);
        }
        Ok(())
    }

    pub fn undeclare_ext(&self, cid: &str) {
        if let Ok(mut g) = self.ext_tokens.lock() {
            g.remove(cid);
        }
    }

    pub async fn ext_conns(&self) -> Result<Vec<(String, String, String)>, String> {
        let keys = self.session.tokens(&self.keys.ext_all(), SESS_GET_TIMEOUT).await.map_err(|e| format!("ext tokens: {e}"))?;
        let mut out: Vec<(String, String, String)> = keys
            .iter()
            .filter_map(|k| match self.keys.parse(k) {
                Some(Parsed::Ext { key, node, cid }) => Some((key, node, cid)),
                _ => None,
            })
            .collect();
        out.sort();
        Ok(out)
    }

    pub async fn find_sess(&self, sid: Piece<'_>) -> Result<Option<(String, String)>, String> {
        let sel = self.keys.sess_of_sid(sid);
        let keys = self.session.tokens(&sel, SESS_GET_TIMEOUT).await.map_err(|e| format!("sess tokens: {e}"))?;
        Ok(keys.iter().find_map(|k| match self.keys.parse(k) {
            Some(Parsed::Sess { user, node, .. }) => Some((user, node)),
            _ => None,
        }))
    }

    pub async fn session_users(&self) -> Result<Vec<String>, String> {
        let keys = self.session.tokens(&self.keys.sess_all(), SESS_GET_TIMEOUT).await.map_err(|e| format!("sess tokens: {e}"))?;
        Ok(keys
            .iter()
            .filter_map(|k| match self.keys.parse(k) {
                Some(Parsed::Sess { user, .. }) => Some(user),
                _ => None,
            })
            .collect())
    }

    pub async fn sessions_of_user(&self, user: Piece<'_>) -> Result<Vec<(String, String)>, String> {
        let sel = self.keys.sess_of_user(user);
        let keys = self.session.tokens(&sel, SESS_GET_TIMEOUT).await.map_err(|e| format!("sess tokens: {e}"))?;
        Ok(keys
            .iter()
            .filter_map(|k| match self.keys.parse(k) {
                Some(Parsed::Sess { node, sid, .. }) => Some((node, sid)),
                _ => None,
            })
            .collect())
    }

    async fn interest(&self, which: Ev, delta: i32) {
        let _turn = self.interest_turn.lock().await;
        let (map, name, key) = match &which {
            Ev::Room(r) => (&self.room_subs, r.clone(), self.keys.ev_room(r)),
            Ev::User(u) => (&self.user_subs, u.clone(), self.keys.ev_user(u)),
        };
        if delta < 0 {
            if let Ok(mut g) = map.lock()
                && let Some(e) = g.get_mut(&name)
            {
                e.0 = e.0.saturating_sub(1);
                if e.0 == 0 {
                    g.remove(&name);
                }
            }
            return;
        }
        let bumped = map
            .lock()
            .map(|mut g| match g.get_mut(&name) {
                Some(e) => {
                    e.0 += 1;
                    true
                }
                None => {
                    g.insert(name.clone(), (1, None));
                    false
                }
            })
            .unwrap_or(true);
        if bumped {
            return;
        }
        let tx = self.tx.clone();
        let n2 = name.clone();
        let is_room = matches!(which, Ev::Room(_));
        let bad = self.malformed.clone();
        let sub = self.session.subscribe(&key).await.map(|mut s| {
            let h = tokio::spawn(async move {
                while let Some(x) = s.recv().await {
                    let Ok(n) = serde_json::from_slice::<Notice>(&x.payload) else {
                        bad.fetch_add(1, Ordering::Relaxed);
                        continue;
                    };
                    let ev = if is_room {
                        BusEvent::RoomNotice { room: n2.clone(), notice: n }
                    } else {
                        BusEvent::UserNotice { user: n2.clone(), notice: n }
                    };
                    let _ = tx.send(ev);
                }
            });
            Forward(h.abort_handle())
        });
        let Ok(mut g) = map.lock() else { return };
        match (sub, g.get_mut(&name)) {
            (Ok(sub), Some(e)) if e.1.is_none() => e.1 = Some(sub),
            (Err(err), Some(e)) if e.1.is_none() => {
                tracing::warn!(kind = "diag", spec = "SV-RULE-BUS-EVENTS", key = %name, "interest subscriber: {err}");
                g.remove(&name);
            }
            _ => {}
        }
    }

    pub async fn interest_room(&self, room: &str, delta: i32) {
        self.interest(Ev::Room(room.to_string()), delta).await
    }

    pub async fn interest_user(&self, user: &str, delta: i32) {
        self.interest(Ev::User(user.to_string()), delta).await
    }

    pub fn interested(&self, room: &str) -> usize {
        self.room_subs.lock().ok().and_then(|g| g.get(room).map(|e| e.0)).unwrap_or(0)
    }

    pub fn set_local(&self, l: Option<Local>) {
        if let Ok(mut g) = self.local.lock() {
            let _old = std::mem::replace(&mut *g, l);
        }
    }

    pub fn local(&self) -> Option<Local> {
        self.local.lock().ok().and_then(|g| g.clone())
    }

    pub async fn hello(
        addr: &str,
        node: &str,
        hub_inst: &str,
    ) -> Result<(HandleClient<tonic::transport::Channel>, String, String), String> {
        let mut c = HandleClient::connect(format!("http://{addr}")).await.map_err(|e| e.to_string())?;
        let r = c
            .hello(HelloReq { node: node.to_string(), hub_inst: hub_inst.to_string() })
            .await
            .map_err(|e| e.to_string())?
            .into_inner();
        Ok((c, r.epoch, r.build))
    }

    pub async fn call_local(&self, env: &Envelope) -> Reply {
        let created = match env.kind {
            CallKind::CreateRoom => env.body.get("room_id").and_then(|r| r.as_str()).map(str::to_string),
            _ => None,
        };
        let fresh = match &created {
            Some(r) => self.own_room(r).await,
            None => false,
        };
        let reply = self.call_unit(env).await;
        if let (Some(r), true, Reply::Fail { .. }) = (&created, fresh, &reply) {
            self.disown_room(r).await;
        }
        reply
    }

    async fn call_unit(&self, env: &Envelope) -> Reply {
        let Some(mut l) = self.local() else {
            return Reply::fail(Code::SfuUnavailable);
        };
        let fut = l.client.call(CallReq { envelope: env.encode() });
        match tokio::time::timeout(LOCAL_CALL_TIMEOUT, fut).await {
            Ok(Ok(r)) => Reply::decode(&r.into_inner().reply).unwrap_or_else(|_| Reply::fail(Code::SfuError)),
            Ok(Err(_)) => Reply::fail(Code::SfuUnavailable),
            Err(_) => Reply::fail(Code::SfuError),
        }
    }

    pub async fn call(&self, node: &str, env: &Envelope) -> Reply {
        if node == self.node {
            return self.call_local(env).await;
        }
        let live = self.view.lock().map(|v| v.node_live(node)).unwrap_or(false);
        if !live {
            return Reply::fail(Code::SfuUnavailable);
        }
        match self.query(node, "call", env.encode()).await {
            Ok(b) => Reply::decode(&b).unwrap_or_else(|_| Reply::fail(Code::SfuError)),
            Err(c) => Reply::fail(c),
        }
    }

    pub async fn query(&self, node: &str, what: &str, payload: Vec<u8>) -> Result<Vec<u8>, Code> {
        self.query_for(node, what, payload, NODE_CALL_TIMEOUT).await
    }

    pub async fn query_for(&self, node: &str, what: &str, payload: Vec<u8>, timeout: Duration) -> Result<Vec<u8>, Code> {
        if node != self.node && !self.view.lock().map(|v| v.node_live(node)).unwrap_or(false) {
            return Err(Code::SfuUnavailable);
        }
        let key = self.keys.q_node(node, what);
        let mut replies = self.session.get(&key, payload, timeout).map_err(|_| Code::SfuError)?;
        match replies.recv().await {
            Some(r) => r.result.map_err(|_| Code::SfuError),
            None => Err(Code::SfuError),
        }
    }

    pub async fn reply_query(query: &Query, key: &str, payload: Vec<u8>) {
        query.reply(key, payload);
    }

    pub fn room_route(&self, room: Piece<'_>) -> Option<view::Loc> {
        self.view.lock().ok().and_then(|v| v.room_node(room.as_str()).cloned())
    }

    pub fn node_of_epoch(&self, epoch: &str) -> Option<String> {
        if let Some(l) = self.local()
            && l.epoch == epoch
        {
            return Some(self.node.clone());
        }
        self.view.lock().ok().and_then(|v| v.node_of_inst(epoch))
    }

    pub fn place(&self, room: &str) -> Option<(String, bool)> {
        let v = self.view.lock().ok()?;
        let c = v.candidates(common::clock::steady_ms());
        let n = placement::pick(c.iter().map(|s| s.as_str()), room)?;
        let live = v.node_live(&n);
        Some((n, live))
    }

    pub fn live_nodes(&self) -> Vec<(String, String)> {
        self.view.lock().map(|v| v.live_nodes()).unwrap_or_default()
    }

    pub fn candidates(&self) -> Vec<String> {
        self.view.lock().map(|v| v.candidates(common::clock::steady_ms())).unwrap_or_default()
    }

    pub fn known_nodes(&self) -> Vec<(String, bool)> {
        self.view.lock().map(|v| v.known_nodes()).unwrap_or_default()
    }

    async fn linked(&self) -> bool {
        match self.session.info().await {
            Ok(info) => info.sessions.iter().any(|s| s.router && s.idle_ms < self.lease_ms / 2),
            Err(_) => false,
        }
    }

    async fn read_sessions(&self) -> Result<oxmesh::Info, Code> {
        self.session.info().await.map_err(|e| {
            tracing::warn!(kind = "diag", spec = "SV-RULE-MESH-SESSION", "bus sessions unreadable: {e}");
            Code::InternalError
        })
    }

    pub async fn peers(&self) -> Result<Vec<(String, String, Vec<String>)>, Code> {
        let info = self.read_sessions().await?;
        Ok(info
            .sessions
            .into_iter()
            .map(|s| (s.peer, if s.router { "router" } else { "client" }.to_string(), vec![format!("{} · dialer {} · sno {}", s.addr, s.dialer, s.sno)]))
            .collect())
    }

    pub async fn links(&self) -> Result<Vec<Link>, Code> {
        let info = self.read_sessions().await?;
        Ok(info
            .sessions
            .into_iter()
            .map(|s| Link {
                peer: s.peer,
                router: s.router,
                dialer: s.dialer,
                boot: s.boot,
                sno: s.sno,
                age_ms: s.age_ms,
                idle_ms: s.idle_ms,
                queued: s.depths,
                dropped: s.dropped,
                refused: s.full,
            })
            .collect())
    }

    pub async fn close(&self) {
        if let Ok(mut k) = self.keep.lock() {
            k.clear();
        }
        if let Ok(mut g) = self.node_token.lock() {
            g.take();
        }
        if let Ok(mut g) = self.sess_tokens.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.ext_tokens.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.facts_tokens.lock() {
            g.clear();
        }
        self.session.close().await;
    }
}
