// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-DRIVER · 정:IMPL-CHAT-FILE-GUARD · 연:RULE-CHAT-FILE-PUT · model: claude-opus-5-5
//! local 드라이버 — `<base>/{id 앞 2자}/{id}/` 아래 원본 · 썸네일 · 미리보기 · 포스터 · 바이트는 `<base>/.part/{id}.{번호}` 에 받는 대로 쓰고 fsync 뒤 제 이름으로 붙인다 · 있는 원본을 덮지 않는다 · 파일 호출은 디스크 문(`disk`)만 부른다 · 저장소는 표식(`.oxlens-store`)의 신원이 채팅 저장소의 것과 같을 때만 열려 있다 — 없거나 · 다르거나 · 못 쓰거나 · 멎으면 닫고 5초마다 다시 연다 · 빈 곳이 하한 밑이면 받지 않는다.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use bytes::Bytes;

use super::Variant;
use super::disk::{self, Anchor, Beat, Engine, Fault, Held, MARK};
use super::flow::{Part, Stop, receive};
use crate::chat::store::{Store, new_file_id};

pub const WATCH_EVERY: Duration = Duration::from_secs(5);
pub const PROBE_WAIT: Duration = Duration::from_secs(10);
pub const FREE_FLOOR: u64 = 512 * 1024 * 1024;

pub struct Local {
    pub base: PathBuf,
    pub disk: Arc<Engine>,
    store: Arc<Store>,
    open: Mutex<Result<String, String>>,
    probe: Mutex<Weak<()>>,
    receiving: Arc<AtomicU64>,
    low: AtomicBool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PutFault {
    Exists,
    Length,
    Stalled,
    Store(Fault),
}

pub struct Receiving {
    all: Arc<AtomicU64>,
    size: u64,
}

impl Drop for Receiving {
    fn drop(&mut self) {
        self.all.fetch_sub(self.size, Ordering::AcqRel);
    }
}

fn put_fault(f: Fault) -> PutFault {
    match f {
        Fault::Io(std::io::ErrorKind::AlreadyExists) => PutFault::Exists,
        f => PutFault::Store(f),
    }
}

fn whole(k: std::io::ErrorKind) -> bool {
    use std::io::ErrorKind as K;
    !matches!(k, K::AlreadyExists | K::StorageFull | K::QuotaExceeded | K::InvalidInput)
}

impl Local {
    pub fn new(base: &str, disk: Arc<Engine>, store: Arc<Store>) -> Local {
        Local {
            base: PathBuf::from(base),
            disk,
            store,
            open: Mutex::new(Err("not opened yet".into())),
            probe: Mutex::new(Weak::new()),
            receiving: Arc::new(AtomicU64::new(0)),
            low: AtomicBool::new(false),
        }
    }

    pub fn anchor(&self) -> Result<Anchor, Fault> {
        let id = self.open.lock().ok().and_then(|g| g.as_ref().ok().cloned()).ok_or(Fault::Away)?;
        Ok(Anchor { base: self.base.clone(), id })
    }

    pub fn why(&self) -> Option<String> {
        self.open.lock().ok().and_then(|g| g.as_ref().err().cloned())
    }

    fn turn(&self, to: Result<String, String>) {
        let Ok(mut g) = self.open.lock() else { return };
        if *g == to {
            return;
        }
        match &to {
            Ok(_) => tracing::info!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-DRIVER", base = %self.base.display(), "file store open"),
            Err(why) => tracing::warn!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-DRIVER", base = %self.base.display(), "file store not available — file requests get 503 until it is back: {why}"),
        }
        *g = to;
    }

    fn note<T>(&self, r: Result<T, Fault>) -> Result<T, Fault> {
        match &r {
            Err(Fault::Away) => self.turn(Err(format!("{MARK} is missing or is another store's — is it mounted?"))),
            Err(Fault::Io(k)) if whole(*k) => self.turn(Err(format!("a write failed: {k:?}"))),
            _ => {}
        }
        r
    }

    async fn known(&self, offer: Option<String>) -> Result<Option<String>, String> {
        let st = self.store.clone();
        tokio::task::spawn_blocking(move || st.file_store(offer.as_deref())).await.ok().and_then(Result::ok).ok_or_else(|| "the chat store did not answer".into())
    }

    async fn enter(&self, beat: &Beat) -> Result<String, String> {
        let b = self.base.display().to_string();
        let say = |f: Fault| match f {
            Fault::Busy => format!("{b} does not answer"),
            Fault::Away => format!("{b}/{MARK} is missing or is another store's"),
            Fault::Io(std::io::ErrorKind::NotFound) => format!("{b} does not exist — mount it or make it (the hub does not make it)"),
            Fault::Io(k) => format!("{b} is not writable: {k:?}"),
        };
        let mark = disk::read_mark(&self.disk, self.base.clone(), beat.clone()).await.map_err(say)?;
        let id = match (self.known(None).await?, mark) {
            (Some(k), Some(m)) if k == m => k,
            (Some(k), Some(m)) => return Err(format!("{b}/{MARK} says {m} but this deployment's store is {k} — mount the right store")),
            (Some(k), None) => return Err(format!("{b}/{MARK} is missing — is it mounted? to start over with an empty store write {k} into it")),
            (None, m) => {
                let m = match m {
                    Some(m) => m,
                    None => disk::write_mark(&self.disk, self.base.clone(), new_file_id(), beat.clone()).await.map_err(say)?,
                };
                match self.known(Some(m.clone())).await? {
                    Some(k) if k == m => k,
                    other => return Err(format!("{b}/{MARK} says {m} but this deployment's store is {other:?}")),
                }
            }
        };
        disk::prepare(&self.disk, Anchor { base: self.base.clone(), id: id.clone() }, beat.clone()).await.map_err(say)?;
        Ok(id)
    }

    pub async fn watch_once(&self) {
        let beat: Beat = Arc::new(());
        let stuck = {
            let Ok(mut g) = self.probe.lock() else { return };
            let stuck = g.upgrade().is_some();
            if !stuck {
                *g = Arc::downgrade(&beat);
            }
            stuck
        };
        let silent = || Err(format!("{} does not answer", self.base.display()));
        if stuck {
            return self.turn(silent());
        }
        let look = async {
            match self.anchor() {
                Ok(a) => match a.clone().check(&self.disk, beat.clone()).await {
                    Ok(()) => Ok(a.id),
                    Err(_) => self.enter(&beat).await,
                },
                Err(_) => self.enter(&beat).await,
            }
        };
        let next = tokio::time::timeout(PROBE_WAIT, look).await.unwrap_or_else(|_| silent());
        self.turn(next);
    }

    pub fn dir(&self, id: &str) -> PathBuf {
        self.base.join(id.get(..2).unwrap_or("00")).join(id)
    }

    pub fn path(&self, id: &str, v: Variant) -> PathBuf {
        self.dir(id).join(v.leaf())
    }

    pub fn parts(&self) -> PathBuf {
        self.base.join(".part")
    }

    pub async fn room(&self, size: u64) -> Result<(), Fault> {
        let free = self.note(disk::free(&self.disk, self.anchor()?).await)?;
        let left = free.saturating_sub(self.receiving.load(Ordering::Acquire)).saturating_sub(size);
        let low = left < FREE_FLOOR;
        if self.low.swap(low, Ordering::AcqRel) != low {
            tracing::warn!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-DRIVER", base = %self.base.display(), free, floor = FREE_FLOOR, "file store space {}", if low { "is under the floor — new files get 503" } else { "is above the floor again" });
        }
        if low { Err(Fault::Busy) } else { Ok(()) }
    }

    pub fn take(&self, size: u64) -> Receiving {
        self.receiving.fetch_add(size, Ordering::AcqRel);
        Receiving { all: self.receiving.clone(), size }
    }

    pub async fn size(&self, id: &str, v: Variant) -> Result<Option<u64>, Fault> {
        self.note(disk::size(&self.disk, self.anchor()?, self.path(id, v)).await)
    }

    pub async fn head(&self, id: &str, v: Variant, n: usize) -> Result<Vec<u8>, Fault> {
        disk::head(&self.disk, Some(self.anchor()?), self.path(id, v), n).await
    }

    pub async fn put<S, E>(&self, id: &str, size: u64, body: S, stall: Duration) -> Result<(), PutFault>
    where
        S: futures_util::Stream<Item = Result<Bytes, E>> + Unpin,
    {
        let a = self.anchor().map_err(PutFault::Store)?;
        let to = self.path(id, Variant::Original);
        if self.size(id, Variant::Original).await.map_err(put_fault)?.is_some() {
            return Err(PutFault::Exists);
        }
        let part = Part::new(&self.disk, self.parts().join(format!("{id}.{}", disk::unique())));
        let f = self.note(Held::create(&self.disk, Some(a.clone()), &part.path).await).map_err(put_fault)?;
        receive(&f, size, body, stall).await.map_err(|s| match s {
            Stop::Length => PutFault::Length,
            Stop::Stalled | Stop::Body => PutFault::Stalled,
            Stop::Disk(e) => put_fault(e),
        })?;
        self.note(f.sync().await).map_err(put_fault)?;
        self.note(disk::publish(&self.disk, a, part.path.clone(), to).await).map_err(put_fault)?;
        part.keep();
        Ok(())
    }

    pub async fn write(&self, id: &str, v: Variant, bytes: Vec<u8>) -> Result<(), Fault> {
        self.note(disk::write_small(&self.disk, self.anchor()?, self.path(id, v), bytes).await)
    }

    pub async fn remove(&self, id: &str) -> Result<(), Fault> {
        disk::remove_tree(&self.disk, self.anchor()?, self.dir(id)).await
    }

    pub async fn sweep_parts(&self, older: Duration) -> Result<usize, Fault> {
        disk::sweep_parts(&self.disk, self.anchor()?, older).await
    }
}
