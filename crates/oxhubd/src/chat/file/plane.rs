// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-GUARD · 연:RULE-CHAT-FILE-UPLOAD · 연:RULE-CHAT-FILE-DOWNLOAD · model: claude-opus-5-5
//! 파일 쪽 스레드 한 벌 — 시그널링과 나눈 비동기 런타임(제 워커 · 제 막는 일 풀 — 메타 DB 만 쓴다) · 디스크 엔진 · 썸네일 엔진(낮은 우선순위 · 리눅스) · 버퍼 풀 · 흐름 관문(올리기 · 받기 따로 · 한 사용자 상한 · 줄 상한 · 기다림 시한). 메모리 상한 = 받기 흐름 × 창 × 덩이 + 올리기 흐름 × 묶음 둘 × 덩이 + 썸네일 수 × (그림 파일 상한 + 풀기 상한).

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
            wait: Duration::from_secs(75),
            stall: Duration::from_secs(60),
            disk_threads: DISK_THREADS,
            disk_line: DISK_LINE,
            disk_wait: Duration::from_secs(30),
            thumb_wait: Duration::from_secs(60),
        }
    }
}

pub struct Lane {
    all: Arc<Semaphore>,
    users: Mutex<HashMap<String, Arc<Semaphore>>>,
    user_max: usize,
    waiting: AtomicUsize,
    line: usize,
    wait: Duration,
}

pub struct Ticket {
    lane: Arc<Lane>,
    user: String,
    own: Option<OwnedSemaphorePermit>,
    _all: OwnedSemaphorePermit,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        drop(self.own.take());
        self.lane.forget(&self.user);
    }
}

struct Waiting<'a>(&'a Lane);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.waiting.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Lane {
    pub fn new(all: usize, user_max: usize, line: usize, wait: Duration) -> Arc<Lane> {
        Arc::new(Lane { all: Arc::new(Semaphore::new(all)), users: Mutex::new(HashMap::new()), user_max, waiting: AtomicUsize::new(0), line, wait })
    }

    fn of(&self, user: &str) -> Arc<Semaphore> {
        let Ok(mut g) = self.users.lock() else { return Arc::new(Semaphore::new(self.user_max)) };
        g.entry(user.to_string()).or_insert_with(|| Arc::new(Semaphore::new(self.user_max))).clone()
    }

    fn forget(&self, user: &str) {
        if let Ok(mut g) = self.users.lock()
            && g.get(user).is_some_and(|s| Arc::strong_count(s) == 1 && s.available_permits() == self.user_max)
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
        let sem = self.of(user);
        if let Ok(own) = sem.clone().try_acquire_owned()
            && let Ok(all) = self.all.clone().try_acquire_owned()
        {
            return Ok(Ticket { lane: self.clone(), user: user.into(), own: Some(own), _all: all });
        }
        if self.waiting.fetch_add(1, Ordering::AcqRel) >= self.line {
            self.waiting.fetch_sub(1, Ordering::AcqRel);
            drop(sem);
            self.forget(user);
            return Err(Code::InternalError);
        }
        let _w = Waiting(self);
        let go = async {
            let own = sem.acquire_owned().await.ok()?;
            let all = self.all.clone().acquire_owned().await.ok()?;
            Some((own, all))
        };
        match tokio::time::timeout(self.wait, go).await {
            Ok(Some((own, all))) => Ok(Ticket { lane: self.clone(), user: user.into(), own: Some(own), _all: all }),
            _ => {
                self.forget(user);
                Err(Code::InternalError)
            }
        }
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
            up: Lane::new(k.uploads, k.user_uploads, k.line, k.wait),
            down: Lane::new(k.downloads, k.user_downloads, k.line, k.wait),
            thumbs: Lane::new(THUMB_THREADS, k.user_thumbs, k.line, k.thumb_wait),
            knobs: k,
        }))
    }

    pub async fn on<T: Send + 'static>(&self, f: impl Future<Output = T> + Send + 'static) -> Option<T> {
        let h = self.rt.spawn(f);
        let _cut = Cut(h.abort_handle());
        h.await.ok()
    }
}
