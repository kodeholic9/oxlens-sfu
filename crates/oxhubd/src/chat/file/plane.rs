// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-GUARD · 연:RULE-CHAT-FILE-UPLOAD · 연:RULE-CHAT-FILE-DOWNLOAD · model: claude-opus-5-5
//! 파일 쪽 스레드 한 벌 — 시그널링과 나눈 비동기 런타임(제 워커 · 제 막는 일 풀 — 메타 DB 만 쓴다) · 디스크 엔진 · 썸네일 엔진(낮은 우선순위 · 리눅스) · 버퍼 풀 · 흐름 관문(올리기 · 받기 따로 · 한 사용자 상한 · 줄 상한 · 줄에서 한 사용자의 몫 · 기다림 시한 — 올리기 · 받기 · 썸네일이 같은 규칙 하나). 메모리 상한 = 받기 흐름 × 창 × 덩이 + 올리기 흐름 × 묶음 둘 × 덩이 + 썸네일 수 × (그림 파일 상한 + 풀기 상한).

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::system::{FILE_MAX_DOWNLOADS_DEFAULT, FILE_MAX_UPLOADS_DEFAULT};
use oxsig::Code;
use tokio::runtime::{Handle, Runtime};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::disk::{Bufs, Engine};

pub const CHUNK: usize = 256 * 1024;
pub const WINDOW: usize = 3;
pub const WORKERS: usize = 2;
pub const DB_THREADS: usize = 4;
pub const DISK_THREADS: usize = 16;
pub const DISK_LINE: usize = 256;
pub const THUMB_THREADS: usize = 2;
pub const THUMB_LINE: usize = 32;
pub const DONE_MAX: Duration = Duration::from_secs(90);
pub const THUMB_NICE: i32 = 10;
pub const BUFS_KEEP: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Knobs {
    pub uploads: usize,
    pub downloads: usize,
    pub user_uploads: usize,
    pub user_downloads: usize,
    pub user_thumbs: usize,
    pub line: usize,
    pub user_line: usize,
    pub wait: Duration,
    pub stall: Duration,
    pub disk_threads: usize,
    pub disk_line: usize,
    pub disk_wait: Duration,
    pub thumb_wait: Duration,
}

impl Default for Knobs {
    fn default() -> Knobs {
        Knobs {
            uploads: FILE_MAX_UPLOADS_DEFAULT,
            downloads: FILE_MAX_DOWNLOADS_DEFAULT,
            user_uploads: 4,
            user_downloads: 8,
            user_thumbs: THUMB_THREADS,
            line: 256,
            user_line: 100,
            wait: Duration::from_secs(75),
            stall: Duration::from_secs(60),
            disk_threads: DISK_THREADS,
            disk_line: DISK_LINE,
            disk_wait: Duration::from_secs(30),
            thumb_wait: Duration::from_secs(60),
        }
    }
}

impl Knobs {
    fn limits(&self, all: usize, user: usize, wait: Duration) -> Limits {
        Limits { all, user, line: self.line, user_line: self.user_line, wait }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub all: usize,
    pub user: usize,
    pub line: usize,
    pub user_line: usize,
    pub wait: Duration,
}

struct Seat {
    sem: Arc<Semaphore>,
    waiting: AtomicUsize,
}

pub struct Lane {
    all: Arc<Semaphore>,
    users: Mutex<HashMap<String, Arc<Seat>>>,
    waiting: AtomicUsize,
    limits: Limits,
}

pub struct Ticket {
    _own: OwnedSemaphorePermit,
    _all: OwnedSemaphorePermit,
    _visit: Visit,
}

struct Visit {
    lane: Arc<Lane>,
    user: String,
    seat: Option<Arc<Seat>>,
}

impl Drop for Visit {
    fn drop(&mut self) {
        drop(self.seat.take());
        self.lane.forget(&self.user);
    }
}

struct Stand(Arc<Seat>, Arc<Lane>);

impl Stand {
    fn take(seat: &Arc<Seat>, lane: &Arc<Lane>) -> Option<Stand> {
        let s = Stand(seat.clone(), lane.clone());
        let mine = s.0.waiting.fetch_add(1, Ordering::AcqRel);
        let all = s.1.waiting.fetch_add(1, Ordering::AcqRel);
        (mine < lane.limits.user_line && all < lane.limits.line).then_some(s)
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        self.0.waiting.fetch_sub(1, Ordering::AcqRel);
        self.1.waiting.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Lane {
    pub fn new(limits: Limits) -> Arc<Lane> {
        Arc::new(Lane { all: Arc::new(Semaphore::new(limits.all)), users: Mutex::new(HashMap::new()), waiting: AtomicUsize::new(0), limits })
    }

    fn of(&self, user: &str) -> Arc<Seat> {
        let seat = || Arc::new(Seat { sem: Arc::new(Semaphore::new(self.limits.user)), waiting: AtomicUsize::new(0) });
        let Ok(mut g) = self.users.lock() else { return seat() };
        g.entry(user.to_string()).or_insert_with(seat).clone()
    }

    fn forget(&self, user: &str) {
        if let Ok(mut g) = self.users.lock()
            && g.get(user).is_some_and(|s| Arc::strong_count(s) == 1)
        {
            g.remove(user);
        }
    }

    pub fn free(&self) -> usize {
        self.all.available_permits()
    }

    pub fn users(&self) -> usize {
        self.users.lock().map_or(0, |g| g.len())
    }

    pub async fn enter(self: &Arc<Lane>, user: &str) -> Result<Ticket, Code> {
        let visit = Visit { lane: self.clone(), user: user.into(), seat: Some(self.of(user)) };
        let got = match &visit.seat {
            Some(seat) => self.turn(seat).await,
            None => None,
        };
        got.map(|(own, all)| Ticket { _own: own, _all: all, _visit: visit }).ok_or(Code::InternalError)
    }

    async fn turn(self: &Arc<Lane>, seat: &Arc<Seat>) -> Option<(OwnedSemaphorePermit, OwnedSemaphorePermit)> {
        if let Ok(own) = seat.sem.clone().try_acquire_owned()
            && let Ok(all) = self.all.clone().try_acquire_owned()
        {
            return Some((own, all));
        }
        let _stand = Stand::take(seat, self)?;
        let go = async {
            let own = seat.sem.clone().acquire_owned().await.ok()?;
            let all = self.all.clone().acquire_owned().await.ok()?;
            Some((own, all))
        };
        tokio::time::timeout(self.limits.wait, go).await.ok().flatten()
    }
}

#[derive(Default)]
pub struct Doing(Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>);

pub struct Alone<'a> {
    doing: &'a Doing,
    id: String,
    held: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl Doing {
    pub async fn enter(&self, id: &str) -> Alone<'_> {
        let m = self.0.lock().map(|mut g| g.entry(id.to_string()).or_default().clone()).unwrap_or_default();
        let mut a = Alone { doing: self, id: id.into(), held: None };
        a.held = Some(m.lock_owned().await);
        a
    }

    pub fn len(&self) -> usize {
        self.0.lock().map_or(0, |g| g.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Drop for Alone<'_> {
    fn drop(&mut self) {
        drop(self.held.take());
        if let Ok(mut g) = self.doing.0.lock()
            && g.get(&self.id).is_some_and(|m| Arc::strong_count(m) == 1)
        {
            g.remove(&self.id);
        }
    }
}

pub struct Plane {
    pub rt: Handle,
    own: Mutex<Option<Runtime>>,
    pub disk: Arc<Engine>,
    pub thumb: Arc<Engine>,
    pub bufs: Arc<Bufs>,
    pub up: Arc<Lane>,
    pub down: Arc<Lane>,
    pub thumbs: Arc<Lane>,
    pub knobs: Knobs,
}

impl Drop for Plane {
    fn drop(&mut self) {
        if let Some(rt) = self.own.lock().ok().and_then(|mut g| g.take()) {
            rt.shutdown_background();
        }
    }
}

struct Cut(tokio::task::AbortHandle);

impl Drop for Cut {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Plane {
    pub fn start(k: Knobs) -> Result<Arc<Plane>, String> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(WORKERS)
            .max_blocking_threads(DB_THREADS)
            .thread_name("oxfile-rt")
            .enable_all()
            .build()
            .map_err(|e| format!("file runtime: {e}"))?;
        Ok(Arc::new(Plane {
            rt: rt.handle().clone(),
            own: Mutex::new(Some(rt)),
            disk: Engine::start("oxfile-disk", k.disk_threads, k.disk_line, k.disk_wait, 0)?,
            thumb: Engine::start("oxfile-thumb", THUMB_THREADS, THUMB_LINE, k.thumb_wait, THUMB_NICE)?,
            bufs: Bufs::new(CHUNK, BUFS_KEEP),
            up: Lane::new(k.limits(k.uploads, k.user_uploads, k.wait)),
            down: Lane::new(k.limits(k.downloads, k.user_downloads, k.wait)),
            thumbs: Lane::new(k.limits(THUMB_THREADS, k.user_thumbs, k.thumb_wait)),
            knobs: k,
        }))
    }

    pub async fn on<T: Send + 'static>(&self, f: impl Future<Output = T> + Send + 'static) -> Option<T> {
        let h = self.rt.spawn(f);
        let _cut = Cut(h.abort_handle());
        h.await.ok()
    }
}
