// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:RULE-BUS-PRESENCE · 정:RULE-BUS-EVENTS · 정:RULE-BUS-PLACEMENT · 정:IMPL-BUS-FAULTS · 정:RULE-CONC-SIX · 정:IMPL-CHAT-FANOUT · model: claude-opus-5-5
//! hub 가 버스에서 본 것 — node 토큰 · 방 토큰 · 방 → node 맵 · `sess` 표(사용자 → {(세션, node)} 짝 집합) · 뿌리기 범위 · 고립 판정 · 가라앉힌 뒤 몰아 판정(시계는 인자).

use std::collections::{BTreeMap, BTreeSet};

use oxsig::Code;

pub const SETTLE_MS: u64 = 1_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenEv {
    NodePut { node: String, inst: String },
    NodeDel { node: String, inst: String },
    RoomPut { room: String, node: String, inst: String },
    RoomDel { room: String, node: String, inst: String },
    SessPut { user: String, node: String, sid: String },
    SessDel { user: String, node: String, sid: String },
    ExtPut { key: String, node: String, cid: String },
    ExtDel { key: String, node: String, cid: String },
    FactsPut { key: String, node: String, cid: String },
    FactsDel { key: String, node: String, cid: String },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessTable {
    pub following: bool,
    by_user: BTreeMap<String, BTreeSet<(String, String)>>,
}

impl SessTable {
    pub fn put(&mut self, user: String, node: String, sid: String) {
        self.by_user.entry(user).or_default().insert((sid, node));
    }

    pub fn del(&mut self, user: &str, node: String, sid: String) {
        if let Some(m) = self.by_user.get_mut(user) {
            m.remove(&(sid, node));
            if m.is_empty() {
                self.by_user.remove(user);
            }
        }
    }

    pub fn nodes_of(&self, users: &[String]) -> Vec<String> {
        let v: BTreeSet<String> = users.iter().filter_map(|u| self.by_user.get(u)).flat_map(|m| m.iter().map(|(_, node)| node.clone())).collect();
        v.into_iter().collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtTable {
    pub following: bool,
    by_key: BTreeMap<String, BTreeSet<(String, String)>>,
}

impl ExtTable {
    pub fn put(&mut self, key: String, node: String, cid: String) {
        self.by_key.entry(key).or_default().insert((node, cid));
    }

    pub fn del(&mut self, key: &str, node: String, cid: String) {
        if let Some(m) = self.by_key.get_mut(key) {
            m.remove(&(node, cid));
            if m.is_empty() {
                self.by_key.remove(key);
            }
        }
    }

    pub fn list(&self, key: &str) -> Vec<(String, String)> {
        self.by_key.get(key).map(|m| m.iter().cloned().collect()).unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeSeen {
    pub inst: String,
    pub live: bool,
    pub gone_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loc {
    pub node: String,
    pub inst: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastEvent {
    pub at_ms: u64,
    pub kind: &'static str,
    pub key: String,
}

#[derive(Debug, Clone)]
pub struct View {
    pub self_node: String,
    pub self_inst: String,
    pub self_declared: bool,
    pub grace_ms: u64,
    pub nodes: BTreeMap<String, NodeSeen>,
    pub routing: BTreeMap<String, Loc>,
    pub seen_other: bool,
    pub isolated: Option<u64>,
    pub held: BTreeSet<String>,
    pending: Vec<(u64, TokenEv)>,
    rearmed: BTreeSet<String>,
    pub last_event: Option<LastEvent>,
    pub duplicates: u64,
    displaced: BTreeMap<String, Loc>,
    pub sess: Option<SessTable>,
    pub ext: Option<ExtTable>,
    pub facts: Option<ExtTable>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Settled {
    pub dropped_rooms: Vec<String>,
    pub released: Vec<String>,
}

impl View {
    pub fn new(self_node: &str, self_inst: &str, grace_ms: u64) -> View {
        View {
            self_node: self_node.to_string(),
            self_inst: self_inst.to_string(),
            self_declared: false,
            grace_ms,
            nodes: BTreeMap::new(),
            routing: BTreeMap::new(),
            seen_other: false,
            isolated: None,
            held: BTreeSet::new(),
            pending: Vec::new(),
            rearmed: BTreeSet::new(),
            last_event: None,
            duplicates: 0,
            displaced: BTreeMap::new(),
            sess: None,
            ext: None,
            facts: None,
        }
    }

    pub fn follow_facts(&mut self) {
        self.facts.get_or_insert_with(ExtTable::default);
    }

    pub fn facts_followed(&mut self) {
        if let Some(t) = self.facts.as_mut() {
            t.following = true;
        }
    }

    pub fn follow_sessions(&mut self) {
        self.sess.get_or_insert_with(SessTable::default);
    }

    pub fn sessions_followed(&mut self) {
        if let Some(t) = self.sess.as_mut() {
            t.following = true;
        }
    }

    pub fn follow_ext(&mut self) {
        self.ext.get_or_insert_with(ExtTable::default);
    }

    pub fn ext_followed(&mut self) {
        if let Some(t) = self.ext.as_mut() {
            t.following = true;
        }
    }

    pub fn fanout_scope(&self, roster: Option<Result<Vec<String>, Code>>) -> Option<Vec<String>> {
        let t = self.sess.as_ref().filter(|t| t.following)?;
        match roster {
            Some(Ok(users)) => Some(t.nodes_of(&users)),
            _ => None,
        }
    }

    pub fn on_token(&mut self, ev: TokenEv, now: u64) {
        let ev = match ev {
            TokenEv::SessPut { user, node, sid } => {
                if let Some(t) = self.sess.as_mut() {
                    t.put(user, node, sid);
                }
                return;
            }
            TokenEv::SessDel { user, node, sid } => {
                if let Some(t) = self.sess.as_mut() {
                    t.del(&user, node, sid);
                }
                return;
            }
            TokenEv::ExtPut { key, node, cid } => {
                if let Some(t) = self.ext.as_mut() {
                    t.put(key, node, cid);
                }
                return;
            }
            TokenEv::ExtDel { key, node, cid } => {
                if let Some(t) = self.ext.as_mut() {
                    t.del(&key, node, cid);
                }
                return;
            }
            TokenEv::FactsPut { key, node, cid } => {
                if let Some(t) = self.facts.as_mut() {
                    t.put(key, node, cid);
                }
                return;
            }
            TokenEv::FactsDel { key, node, cid } => {
                if let Some(t) = self.facts.as_mut() {
                    t.del(&key, node, cid);
                }
                return;
            }
            ev => ev,
        };
        let (kind, key) = match &ev {
            TokenEv::NodePut { node, inst } => ("put", format!("node/{node}/{inst}")),
            TokenEv::NodeDel { node, inst } => ("delete", format!("node/{node}/{inst}")),
            TokenEv::RoomPut { room, node, inst } => ("put", format!("room/{room}/{node}/{inst}")),
            TokenEv::RoomDel { room, node, inst } => ("delete", format!("room/{room}/{node}/{inst}")),
            TokenEv::SessPut { .. }
            | TokenEv::SessDel { .. }
            | TokenEv::ExtPut { .. }
            | TokenEv::ExtDel { .. }
            | TokenEv::FactsPut { .. }
            | TokenEv::FactsDel { .. } => return,
        };
        self.last_event = Some(LastEvent { at_ms: now, kind, key });
        match ev {
            TokenEv::NodePut { node, inst } => {
                self.pending.retain(|(_, p)| !matches!(p, TokenEv::NodeDel { node: n, inst: i } if *n == node && *i == inst));
                if node != self.self_node {
                    self.seen_other = true;
                }
                self.nodes.insert(node, NodeSeen { inst, live: true, gone_at: None });
            }
            TokenEv::RoomPut { room, node, inst } => {
                self.pending.retain(
                    |(_, p)| !matches!(p, TokenEv::RoomDel { room: r, node: n, inst: i } if *r == room && *n == node && *i == inst),
                );
                self.rearmed.remove(&room);
                if let Some(old) = self.routing.get(&room)
                    && old.node != node
                {
                    self.duplicates += 1;
                    tracing::warn!(kind = "diag", spec = "SV-RULE-BUS-PLACEMENT", room = %room, "in.held" = %old.node, "in.new" = %node, "in.duplicates" = self.duplicates, "room held by two nodes");
                    self.displaced.insert(room.clone(), old.clone());
                }
                self.held.remove(&room);
                self.routing.insert(room, Loc { node, inst });
            }
            del => self.pending.push((now, del)),
        }
    }

    pub fn on_link(&mut self, linked: bool, now: u64) -> Option<bool> {
        let isolated = self.seen_other && !linked;
        if isolated == self.isolated.is_some() {
            return None;
        }
        if isolated {
            self.isolated = Some(now);
            return Some(true);
        }
        self.isolated = None;
        for room in std::mem::take(&mut self.held) {
            if let Some(l) = self.routing.get(&room) {
                self.pending.push((now, TokenEv::RoomDel { room: room.clone(), node: l.node.clone(), inst: l.inst.clone() }));
                self.rearmed.insert(room);
            }
        }
        Some(false)
    }

    pub fn settle_due(&self, now: u64) -> bool {
        self.pending.iter().any(|(at, _)| now >= at + SETTLE_MS)
    }

    pub fn settle(&mut self, now: u64) -> Settled {
        let mut out = Settled::default();
        let (due, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending).into_iter().partition(|(at, _)| now >= at + SETTLE_MS);
        self.pending = keep;
        for (_, ev) in &due {
            if let TokenEv::NodeDel { node, inst } = ev
                && let Some(n) = self.nodes.get_mut(node)
                && &n.inst == inst
            {
                n.live = false;
                n.gone_at = Some(now);
            }
        }
        for (_, ev) in due {
            if let TokenEv::RoomDel { room, node, inst } = ev {
                let rearmed = self.rearmed.remove(&room);
                let matches = self.routing.get(&room).map(|l| l.node == node && l.inst == inst).unwrap_or(false);
                if !matches {
                    if self.displaced.get(&room).is_some_and(|l| l.node == node && l.inst == inst) {
                        self.displaced.remove(&room);
                    }
                    continue;
                }
                if self.isolated.is_some() && node != self.self_node {
                    self.held.insert(room);
                    continue;
                }
                if let Some(l) = self.displaced.remove(&room) {
                    self.routing.insert(room, l);
                    continue;
                }
                self.routing.remove(&room);
                if rearmed {
                    out.released.push(room.clone());
                }
                out.dropped_rooms.push(room);
            }
        }
        out
    }

    pub fn candidates(&self, now: u64) -> Vec<String> {
        let mut c: BTreeSet<String> = BTreeSet::new();
        c.insert(self.self_node.clone());
        for (k, n) in &self.nodes {
            let in_grace = n.gone_at.map(|g| now < g + self.grace_ms).unwrap_or(false);
            if n.live || in_grace {
                c.insert(k.clone());
            }
        }
        c.into_iter().collect()
    }

    pub fn node_live(&self, node: &str) -> bool {
        if node == self.self_node {
            return self.self_declared;
        }
        self.nodes.get(node).map(|n| n.live).unwrap_or(false)
    }

    pub fn room_node(&self, room: &str) -> Option<&Loc> {
        self.routing.get(room)
    }

    pub fn node_of_inst(&self, inst: &str) -> Option<String> {
        self.routing.values().find(|l| l.inst == inst).map(|l| l.node.clone())
    }

    pub fn live_nodes(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> =
            self.nodes.iter().filter(|(_, n)| n.live).map(|(k, n)| (k.clone(), n.inst.clone())).collect();
        if self.self_declared && !v.iter().any(|(k, _)| k == &self.self_node) {
            v.push((self.self_node.clone(), self.self_inst.clone()));
        }
        v.sort();
        v
    }

    pub fn known_nodes(&self) -> Vec<(String, bool)> {
        let mut v: Vec<(String, bool)> = self.nodes.iter().map(|(k, n)| (k.clone(), n.live || k == &self.self_node)).collect();
        if !v.iter().any(|(k, _)| k == &self.self_node) {
            v.push((self.self_node.clone(), true));
        }
        v.sort();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rp(room: &str, node: &str) -> TokenEv {
        TokenEv::RoomPut { room: room.into(), node: node.into(), inst: format!("{node}-i") }
    }
    fn rd(room: &str, node: &str) -> TokenEv {
        TokenEv::RoomDel { room: room.into(), node: node.into(), inst: format!("{node}-i") }
    }
    fn np(node: &str) -> TokenEv {
        TokenEv::NodePut { node: node.into(), inst: format!("{node}-h") }
    }
    fn nd(node: &str) -> TokenEv {
        TokenEv::NodeDel { node: node.into(), inst: format!("{node}-h") }
    }

    #[test]
    fn self_in_candidates_before_echo() {
        let v = View::new("a", "ai", 30_000);
        assert_eq!(v.candidates(0), vec!["a".to_string()]);
    }

    #[test]
    fn delete_waits_settle_and_put_cancels() {
        let mut v = View::new("a", "ai", 30_000);
        v.on_token(np("b"), 0);
        v.on_token(rp("r1", "b"), 0);
        v.on_token(rd("r1", "b"), 100);
        assert!(v.settle(500).dropped_rooms.is_empty());
        assert!(v.room_node("r1").is_some());
        v.on_token(rp("r1", "b"), 600);
        assert!(v.settle(5_000).dropped_rooms.is_empty());
        assert!(v.room_node("r1").is_some());
        v.on_token(rd("r1", "b"), 6_000);
        assert_eq!(v.settle(7_000).dropped_rooms, vec!["r1".to_string()]);
    }

    #[test]
    fn silent_router_sessions_are_isolation_and_hold_rooms() {
        let mut v = View::new("a", "ai", 30_000);
        v.on_token(np("b"), 0);
        v.on_token(np("c"), 0);
        v.on_token(rp("rb", "b"), 0);
        v.on_token(rp("ra", "a"), 0);
        v.on_token(rd("rb", "b"), 10);
        v.on_token(nd("b"), 20);
        v.on_token(nd("c"), 25);
        v.on_token(rd("ra", "a"), 30);
        assert_eq!(v.on_link(false, 40), Some(true));
        let s = v.settle(2_000);
        assert_eq!(s.dropped_rooms, vec!["ra".to_string()]);
        assert!(v.held.contains("rb"));
        assert!(v.candidates(2_000).contains(&"b".to_string()));
        assert!(!v.candidates(40_000).contains(&"b".to_string()));
    }

    #[test]
    fn held_rooms_wait_for_settle_after_recovery() {
        let mut v = View::new("c", "ci", 30_000);
        v.on_token(np("a"), 0);
        v.on_token(np("b"), 0);
        v.on_token(rp("rb", "b"), 0);
        v.on_token(rd("rb", "b"), 10);
        v.on_token(nd("a"), 20);
        v.on_token(nd("b"), 25);
        assert_eq!(v.on_link(false, 30), Some(true));
        assert!(v.settle(2_000).dropped_rooms.is_empty());
        assert!(v.held.contains("rb"));
        v.on_token(np("a"), 5_000);
        assert_eq!(v.on_link(true, 5_000), Some(false));
        assert!(v.settle(5_200).dropped_rooms.is_empty());
        assert!(v.room_node("rb").is_some());
        v.on_token(np("b"), 5_400);
        v.on_token(rp("rb", "b"), 5_400);
        assert!(v.settle(7_000).dropped_rooms.is_empty());
        assert!(v.held.is_empty());
        assert!(v.room_node("rb").is_some());
    }

    #[test]
    fn held_room_of_absent_owner_drops_after_settle() {
        let mut v = View::new("c", "ci", 30_000);
        v.on_token(np("a"), 0);
        v.on_token(np("b"), 0);
        v.on_token(rp("rb", "b"), 0);
        v.on_token(rd("rb", "b"), 10);
        v.on_token(nd("a"), 20);
        v.on_token(nd("b"), 25);
        assert_eq!(v.on_link(false, 30), Some(true));
        assert!(v.settle(2_000).dropped_rooms.is_empty());
        v.on_token(np("a"), 5_000);
        assert_eq!(v.on_link(true, 5_000), Some(false));
        assert!(v.settle(5_500).dropped_rooms.is_empty());
        let s = v.settle(6_000);
        assert_eq!(s.dropped_rooms, vec!["rb".to_string()]);
        assert_eq!(s.released, vec!["rb".to_string()]);
        assert!(v.room_node("rb").is_none());
    }

    #[test]
    fn held_room_of_returned_owner_drops_unless_redeclared() {
        let mut v = View::new("c", "ci", 30_000);
        v.on_token(np("a"), 0);
        v.on_token(np("b"), 0);
        v.on_token(rp("rb", "b"), 0);
        v.on_token(rp("rb2", "b"), 0);
        v.on_token(rd("rb", "b"), 10);
        v.on_token(rd("rb2", "b"), 10);
        v.on_token(nd("a"), 20);
        v.on_token(nd("b"), 25);
        assert_eq!(v.on_link(false, 30), Some(true));
        assert!(v.settle(2_000).dropped_rooms.is_empty());
        v.on_token(np("a"), 5_000);
        v.on_token(np("b"), 5_000);
        assert_eq!(v.on_link(true, 5_000), Some(false));
        v.on_token(rp("rb2", "b"), 5_000);
        assert_eq!(v.settle(6_100).dropped_rooms, vec!["rb".to_string()]);
        assert!(v.room_node("rb").is_none());
        assert!(v.room_node("rb2").is_some());
    }

    #[test]
    fn solo_node_is_not_isolated() {
        let mut v = View::new("a", "ai", 30_000);
        v.on_token(rp("ra", "a"), 0);
        v.on_token(rd("ra", "a"), 10);
        assert_eq!(v.on_link(false, 15), None, "S-sym-RULE-BUS-PRESENCE-5③ a node that never saw another is not isolated");
        let s = v.settle(2_000);
        assert_eq!(s.dropped_rooms, vec!["ra".to_string()]);
    }
}
