// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-GUARD · 정:IMPL-CHAT-FILE-DRIVER · 정:IMPL-CHAT-FILE-SWEEP · model: claude-opus-5-5
//! 디스크 문 — 파일 기능의 막히는 파일 호출은 이 파일만 부른다(1층 가드 `l1_file_door`). 정해진 수의 OS 스레드 + 상한 있는 줄 · 부르는 쪽은 비동기로 기다리고 시한이 지나면 떠난다(도는 일은 끝까지 돌고 결과를 버린다 · 줄에 있던 일은 건너뛴다) · 위치 지정 읽기 · 쓰기라 흐름이 스레드를 쥐지 않는다 · 닫기도 여기서 한다 · 이름 붙이기는 fsync 뒤 · 디렉터리도 fsync · 저장소 표식(`.oxlens-store`)이 맞을 때만 쓰고 지운다(마운트가 빠진 빈 폴더를 가린다).

use std::collections::VecDeque;
use std::fs::File;
use std::io::{IoSlice, Read, Seek, SeekFrom};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};

type Job = Box<dyn FnOnce() + Send>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Busy,
    Away,
    Io(std::io::ErrorKind),
}

impl From<std::io::Error> for Fault {
    fn from(e: std::io::Error) -> Fault {
        Fault::Io(e.kind())
    }
}

impl From<rustix::io::Errno> for Fault {
    fn from(e: rustix::io::Errno) -> Fault {
        Fault::Io(std::io::Error::from(e).kind())
    }
}

struct Line {
    jobs: VecDeque<Job>,
    open: bool,
}

struct Shared {
    line: Mutex<Line>,
    bell: Condvar,
}

pub struct Engine {
    shared: Arc<Shared>,
    slots: Arc<Semaphore>,
    wait: Duration,
}

fn work(sh: &Shared) {
    loop {
        let job = {
            let Ok(mut l) = sh.line.lock() else { return };
            loop {
                if let Some(j) = l.jobs.pop_front() {
                    break j;
                }
                if !l.open {
                    return;
                }
                let Ok(g) = sh.bell.wait(l) else { return };
                l = g;
            }
        };
        if std::panic::catch_unwind(AssertUnwindSafe(job)).is_err() {
            tracing::warn!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-GUARD", "file job panicked — the thread goes on");
        }
    }
}

#[cfg(target_os = "linux")]
fn lower(nice: i32) {
    let _ = rustix::process::nice(nice);
}

#[cfg(not(target_os = "linux"))]
fn lower(_nice: i32) {}

impl Engine {
    pub fn start(name: &str, threads: usize, line: usize, wait: Duration, nice: i32) -> Result<Arc<Engine>, String> {
        let shared = Arc::new(Shared { line: Mutex::new(Line { jobs: VecDeque::new(), open: true }), bell: Condvar::new() });
        for i in 0..threads.max(1) {
            let sh = shared.clone();
            std::thread::Builder::new()
                .name(format!("{name}-{i}"))
                .spawn(move || {
                    if nice > 0 {
                        lower(nice);
                    }
                    work(&sh);
                })
                .map_err(|e| format!("{name}: {e}"))?;
        }
        Ok(Arc::new(Engine { shared, slots: Arc::new(Semaphore::new(line.max(1))), wait }))
    }

    fn push(&self, job: Job) {
        if let Ok(mut l) = self.shared.line.lock() {
            l.jobs.push_back(job);
        }
        self.shared.bell.notify_one();
    }

    pub async fn run<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> Result<T, Fault> {
        let go = async {
            let slot = self.slots.clone().acquire_owned().await.map_err(|_| Fault::Busy)?;
            let (tx, rx) = oneshot::channel();
            self.push(Box::new(move || {
                let _slot = slot;
                if !tx.is_closed() {
                    let _ = tx.send(f());
                }
            }));
            rx.await.map_err(|_| Fault::Io(std::io::ErrorKind::Other))
        };
        tokio::time::timeout(self.wait, go).await.unwrap_or(Err(Fault::Busy))
    }

    pub async fn io<T: Send + 'static>(&self, f: impl FnOnce() -> Result<T, Fault> + Send + 'static) -> Result<T, Fault> {
        self.run(f).await?
    }

    pub fn post(&self, f: impl FnOnce() + Send + 'static) {
        self.push(Box::new(f));
    }

    fn block_on_job<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> Result<T, Fault> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.push(Box::new(move || {
            let _ = tx.send(f());
        }));
        rx.recv_timeout(self.wait).map_err(|_| Fault::Busy)
    }

    pub fn waiting(&self) -> usize {
        self.shared.line.lock().map_or(0, |l| l.jobs.len())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Ok(mut l) = self.shared.line.lock() {
            l.open = false;
        }
        self.shared.bell.notify_all();
    }
}

pub struct Bufs {
    free: Mutex<Vec<Vec<u8>>>,
    made: AtomicUsize,
    keep: usize,
    chunk: usize,
}

impl Bufs {
    pub fn new(chunk: usize, keep: usize) -> Arc<Bufs> {
        Arc::new(Bufs { free: Mutex::new(Vec::new()), made: AtomicUsize::new(0), keep, chunk })
    }

    pub fn take(&self) -> Vec<u8> {
        self.free.lock().ok().and_then(|mut f| f.pop()).unwrap_or_else(|| {
            self.made.fetch_add(1, Ordering::Relaxed);
            Vec::with_capacity(self.chunk)
        })
    }

    pub fn made(&self) -> usize {
        self.made.load(Ordering::Relaxed)
    }

    pub fn give(&self, mut v: Vec<u8>) {
        v.clear();
        if let Ok(mut f) = self.free.lock()
            && f.len() < self.keep
            && v.capacity() >= self.chunk
        {
            f.push(v);
        }
    }

    pub fn idle(&self) -> usize {
        self.free.lock().map_or(0, |f| f.len())
    }
}

pub struct Lease {
    pub bytes: Vec<u8>,
    pub pool: Arc<Bufs>,
    pub window: Option<OwnedSemaphorePermit>,
}

impl AsRef<[u8]> for Lease {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.pool.give(std::mem::take(&mut self.bytes));
    }
}

pub struct Held {
    file: Option<Arc<File>>,
    disk: Arc<Engine>,
    pub len: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    pub base: PathBuf,
    pub id: String,
}

pub type Beat = Arc<()>;

pub const MARK: &str = ".oxlens-store";

fn mark_of(base: &Path) -> Result<Option<String>, Fault> {
    match std::fs::read_to_string(base.join(MARK)) {
        Ok(s) => Ok(Some(s.trim().to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

impl Anchor {
    fn here(&self) -> Result<(), Fault> {
        if mark_of(&self.base)?.as_deref() == Some(self.id.as_str()) { Ok(()) } else { Err(Fault::Away) }
    }

    fn missing(a: &Option<Anchor>, f: Fault) -> Fault {
        match (a, f) {
            (Some(a), Fault::Io(std::io::ErrorKind::NotFound)) => a.here().err().unwrap_or(f),
            _ => f,
        }
    }

    pub async fn check(self, disk: &Engine, beat: Beat) -> Result<(), Fault> {
        disk.io(move || {
            let _beat = beat;
            self.here()
        })
        .await
    }
}

pub async fn read_mark(disk: &Engine, base: PathBuf, beat: Beat) -> Result<Option<String>, Fault> {
    disk.io(move || {
        let _beat = beat;
        if !std::fs::metadata(&base)?.is_dir() {
            return Err(Fault::Io(std::io::ErrorKind::NotADirectory));
        }
        mark_of(&base)
    })
    .await
}

pub async fn write_mark(disk: &Engine, base: PathBuf, id: String, beat: Beat) -> Result<String, Fault> {
    disk.io(move || {
        let _beat = beat;
        let tmp = base.join(format!("{MARK}.{}", unique()));
        std::fs::write(&tmp, format!("{id}\n"))?;
        let r = File::open(&tmp).and_then(|f| f.sync_all()).and_then(|()| std::fs::hard_link(&tmp, base.join(MARK)));
        let _ = std::fs::remove_file(&tmp);
        match r {
            Ok(()) => sync_dir(&base)?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        mark_of(&base)?.ok_or(Fault::Away)
    })
    .await
}

pub async fn free(disk: &Engine, a: Anchor) -> Result<u64, Fault> {
    disk.io(move || {
        a.here()?;
        let v = rustix::fs::statvfs(&a.base)?;
        Ok(v.f_bavail.saturating_mul(v.f_frsize))
    })
    .await
}

pub async fn head(disk: &Engine, anchor: Option<Anchor>, path: PathBuf, n: usize) -> Result<Vec<u8>, Fault> {
    disk.io(move || {
        let mut v = Vec::with_capacity(n);
        let r = File::open(&path).and_then(|f| f.take(n as u64).read_to_end(&mut v));
        r.map_err(|e| Anchor::missing(&anchor, e.into()))?;
        Ok(v)
    })
    .await
}

impl Held {
    fn file(&self) -> Result<Arc<File>, Fault> {
        self.file.clone().ok_or(Fault::Io(std::io::ErrorKind::NotFound))
    }

    pub async fn open(disk: &Arc<Engine>, anchor: Option<Anchor>, path: &Path) -> Result<Held, Fault> {
        let p = path.to_path_buf();
        let (f, len) = disk
            .io(move || {
                let f = File::open(p).map_err(|e| Anchor::missing(&anchor, e.into()))?;
                let m = f.metadata()?;
                if !m.is_file() {
                    return Err(Fault::Io(std::io::ErrorKind::NotFound));
                }
                Ok((Arc::new(f), m.len()))
            })
            .await?;
        Ok(Held { file: Some(f), disk: disk.clone(), len })
    }

    pub async fn create(disk: &Arc<Engine>, anchor: Option<Anchor>, path: &Path) -> Result<Held, Fault> {
        let p = path.to_path_buf();
        let f = disk
            .io(move || {
                if let Some(a) = &anchor {
                    a.here()?;
                }
                Ok(Arc::new(File::options().write(true).create_new(true).open(p)?))
            })
            .await?;
        Ok(Held { file: Some(f), disk: disk.clone(), len: 0 })
    }

    pub async fn read(&self, at: u64, want: usize, mut buf: Vec<u8>) -> Result<Vec<u8>, Fault> {
        let f = self.file()?;
        self.disk
            .io(move || {
                while buf.len() < want {
                    let off = at + buf.len() as u64;
                    match rustix::io::pread(&*f, rustix::buffer::spare_capacity(&mut buf), off) {
                        Ok(0) => break,
                        Ok(_) => {}
                        Err(rustix::io::Errno::INTR) => {}
                        Err(e) => return Err(e.into()),
                    }
                }
                buf.truncate(want);
                Ok(buf)
            })
            .await
    }

    pub async fn write(&self, at: u64, parts: Vec<Bytes>) -> Result<(), Fault> {
        let f = self.file()?;
        self.disk.io(move || write_all_at(&f, at, &parts)).await
    }

    pub async fn sync(&self) -> Result<(), Fault> {
        let f = self.file()?;
        self.disk.io(move || Ok(f.sync_all()?)).await
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(f) = self.file.take() {
            self.disk.post(move || drop(f));
        }
    }
}

const IOV_MAX: usize = 512;

fn write_all_at(f: &File, mut at: u64, parts: &[Bytes]) -> Result<(), Fault> {
    let (mut i, mut skip) = (0usize, 0usize);
    while i < parts.len() {
        if skip >= parts[i].len() {
            i += 1;
            skip = 0;
            continue;
        }
        let iov: Vec<IoSlice> = parts[i..].iter().take(IOV_MAX).enumerate().map(|(k, b)| IoSlice::new(if k == 0 { &b[skip..] } else { b })).collect();
        let mut n = match rustix::io::pwritev(f, &iov, at) {
            Ok(0) => return Err(Fault::Io(std::io::ErrorKind::WriteZero)),
            Ok(n) => n,
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
        };
        at += n as u64;
        while n > 0 {
            let left = parts[i].len() - skip;
            if n >= left {
                n -= left;
                i += 1;
                skip = 0;
            } else {
                skip += n;
                n = 0;
            }
        }
    }
    Ok(())
}

pub fn unique() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub fn sync_dir(d: &Path) -> Result<(), Fault> {
    let f = File::open(d)?;
    match rustix::fs::fsync(&f) {
        Ok(()) | Err(rustix::io::Errno::INVAL) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn make_dir(d: &Path) -> Result<(), Fault> {
    if d.is_dir() {
        return Ok(());
    }
    if let Some(up) = d.parent() {
        make_dir(up)?;
    }
    match std::fs::create_dir(d) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
        Err(e) => return Err(e.into()),
    }
    d.parent().map_or(Ok(()), sync_dir)
}

pub async fn prepare(disk: &Engine, a: Anchor, beat: Beat) -> Result<(), Fault> {
    disk.io(move || {
        let _beat = beat;
        a.here()?;
        let part = a.base.join(".part");
        make_dir(&part)?;
        let probe = part.join(format!(".probe.{}", unique()));
        std::fs::write(&probe, b"")?;
        std::fs::remove_file(&probe)?;
        Ok(())
    })
    .await
}

pub async fn size(disk: &Engine, a: Anchor, path: PathBuf) -> Result<Option<u64>, Fault> {
    disk.io(move || match std::fs::metadata(path) {
        Ok(m) => Ok(m.is_file().then_some(m.len())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => a.here().map(|()| None),
        Err(e) => Err(e.into()),
    })
    .await
}

pub async fn publish(disk: &Engine, a: Anchor, part: PathBuf, to: PathBuf) -> Result<(), Fault> {
    disk.io(move || {
        a.here()?;
        let dir = to.parent().ok_or(Fault::Io(std::io::ErrorKind::InvalidInput))?;
        make_dir(dir)?;
        std::fs::hard_link(&part, &to)?;
        sync_dir(dir)?;
        let _ = std::fs::remove_file(&part);
        Ok(())
    })
    .await
}

pub async fn write_small(disk: &Engine, a: Anchor, to: PathBuf, bytes: Vec<u8>) -> Result<(), Fault> {
    disk.io(move || {
        a.here()?;
        let dir = to.parent().ok_or(Fault::Io(std::io::ErrorKind::InvalidInput))?;
        make_dir(dir)?;
        let leaf = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let tmp = dir.join(format!(".{leaf}.{}.tmp", unique()));
        let put = || -> Result<(), Fault> {
            let f = File::options().write(true).create_new(true).open(&tmp)?;
            write_all_at(&f, 0, &[Bytes::from(bytes)])?;
            f.sync_all()?;
            std::fs::rename(&tmp, &to)?;
            sync_dir(dir)
        };
        let r = put();
        if r.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        r
    })
    .await
}

pub struct Temp {
    pub path: PathBuf,
    disk: Arc<Engine>,
}

impl Temp {
    pub fn new(disk: &Arc<Engine>, tag: &str) -> Temp {
        Temp { path: std::env::temp_dir().join(format!("oxfile-{tag}-{}", unique())), disk: disk.clone() }
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        drop_file(&self.disk, self.path.clone());
    }
}

pub fn drop_file(disk: &Engine, path: PathBuf) {
    disk.post(move || {
        let _ = std::fs::remove_file(path);
    });
}

pub async fn remove_tree(disk: &Engine, a: Anchor, dir: PathBuf) -> Result<(), Fault> {
    disk.io(move || {
        a.here()?;
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        match dir.parent() {
            Some(p) if p.is_dir() => sync_dir(p),
            _ => Ok(()),
        }
    })
    .await
}

pub async fn sweep_parts(disk: &Engine, a: Anchor, older: Duration) -> Result<usize, Fault> {
    disk.io(move || {
        a.here()?;
        let mut n = 0;
        for e in std::fs::read_dir(a.base.join(".part"))?.flatten() {
            let old = e.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()).and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|d| d >= older);
            if old && std::fs::remove_file(e.path()).is_ok() {
                n += 1;
            }
        }
        Ok(n)
    })
    .await
}

pub struct Reader {
    file: Option<Arc<File>>,
    disk: Arc<Engine>,
    at: u64,
    len: u64,
    cap: u64,
    failed: Arc<AtomicBool>,
}

impl Reader {
    pub fn open(disk: &Arc<Engine>, path: &Path) -> Result<Reader, Fault> {
        let p = path.to_path_buf();
        let (file, len) = disk.block_on_job(move || -> Result<(Arc<File>, u64), Fault> {
            let f = File::open(p)?;
            let n = f.metadata()?.len();
            Ok((Arc::new(f), n))
        })??;
        Ok(Reader { file: Some(file), disk: disk.clone(), at: 0, len, cap: len, failed: Arc::new(AtomicBool::new(false)) })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn only(&mut self, first: u64) {
        self.cap = self.len.min(first);
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn failed(&self) -> Arc<AtomicBool> {
        self.failed.clone()
    }
}

impl Read for Reader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let f = self.file.clone().ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
        let (at, want) = (self.at, out.len().min(usize::try_from(self.cap.saturating_sub(self.at)).unwrap_or(usize::MAX)));
        if want == 0 {
            return Ok(0);
        }
        let got = self
            .disk
            .block_on_job(move || {
                let mut v: Vec<u8> = Vec::with_capacity(want);
                rustix::io::pread(&*f, rustix::buffer::spare_capacity(&mut v), at).map(|_| v)
            })
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))
            .and_then(|r| r.map_err(std::io::Error::from))
            .inspect_err(|_| self.failed.store(true, Ordering::Relaxed))?;
        let n = got.len().min(out.len());
        out[..n].copy_from_slice(&got[..n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.cap.checked_add_signed(d),
            SeekFrom::Current(d) => self.at.checked_add_signed(d),
        };
        self.at = at.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        Ok(self.at)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(f) = self.file.take() {
            self.disk.post(move || drop(f));
        }
    }
}
