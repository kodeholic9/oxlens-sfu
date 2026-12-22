// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-GUARD · 연:RULE-CHAT-FILE-PUT · 연:RULE-CHAT-FILE-DOWNLOAD · model: claude-opus-5-5
//! 바이트 흐름 — 받기: 창(덩이 셋) 안에서 앞서 읽고 버퍼를 복사 없이 소켓에 넘긴다(소켓이 다 보내면 버퍼와 창 칸이 돌아온다). 올리기: 쓰는 동안 다음 묶음을 모은다(묶음이 차면 소켓을 읽지 않는다). 시한마다 덩이 하나(256 KiB)를 못 옮기면(받기 · 올리기 같은 규칙 · 디스크를 기다리는 시간은 세지 않는다) 연결을 끊고 허가 · 버퍼를 거둔다 · 요청이 버려지면 쓰던 파일을 지운다.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use bytes::Bytes;
use futures_util::StreamExt;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio_util::sync::CancellationToken;

use super::disk::{self, Engine, Fault, Held, Lease};
use super::plane::{CHUNK, Plane, Ticket, WINDOW};

#[derive(Clone, Default)]
pub struct Cut(pub CancellationToken);

async fn room(win: &Arc<Semaphore>, n: u32, cut: &Cut, stall: Duration) -> Option<OwnedSemaphorePermit> {
    match tokio::time::timeout(stall, win.clone().acquire_many_owned(n)).await {
        Ok(p) => p.ok(),
        Err(_) => {
            tracing::info!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-GUARD", "file stream cut — the client took no bytes");
            cut.0.cancel();
            None
        }
    }
}

pub fn send(plane: &Arc<Plane>, ticket: Ticket, file: Held, start: u64, len: u64, cut: Cut) -> Body {
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(WINDOW);
    let p = plane.clone();
    plane.rt.spawn(async move {
        let _ticket = ticket;
        let win = Arc::new(Semaphore::new(WINDOW));
        let stall = p.knobs.stall;
        let (mut at, mut left) = (start, len);
        while left > 0 {
            let Some(slot) = room(&win, 1, &cut, stall).await else { return };
            let want = usize::try_from(left.min(CHUNK as u64)).unwrap_or(CHUNK);
            match file.read(at, want, p.bufs.take()).await {
                Ok(v) if v.len() == want => {
                    let b = Bytes::from_owner(Lease { bytes: v, pool: p.bufs.clone(), window: Some(slot) });
                    if tx.send(Ok(b)).await.is_err() {
                        return;
                    }
                }
                _ => {
                    tracing::warn!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-GUARD", "file stream ended early — the disk did not give the bytes");
                    let _ = tx.send(Err(std::io::ErrorKind::UnexpectedEof.into())).await;
                    cut.0.cancel();
                    return;
                }
            }
            at += want as u64;
            left -= want as u64;
        }
        drop(tx);
        drop(file);
        let _ = room(&win, WINDOW as u32, &cut, stall).await;
    });
    Body::from_stream(futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|x| (x, rx)) }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Length,
    Stalled,
    Body,
    Disk(Fault),
}

pub struct Part {
    pub path: PathBuf,
    disk: Arc<Engine>,
    kept: bool,
}

impl Part {
    pub fn new(disk: &Arc<Engine>, path: PathBuf) -> Part {
        Part { path, disk: disk.clone(), kept: false }
    }

    pub fn keep(mut self) {
        self.kept = true;
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        if !self.kept {
            disk::drop_file(&self.disk, self.path.clone());
        }
    }
}

type Write<'a> = std::pin::Pin<Box<dyn Future<Output = Result<(), Fault>> + Send + 'a>>;

pub async fn receive<S, E>(file: &Held, size: u64, mut body: S, stall: Duration) -> Result<(), Stop>
where
    S: futures_util::Stream<Item = Result<Bytes, E>> + Unpin,
{
    let (mut got, mut at) = (0u64, 0u64);
    let (mut parts, mut n): (Vec<Bytes>, usize) = (Vec::new(), 0);
    let mut end = false;
    let mut writing: Option<Write<'_>> = None;
    let mut until = tokio::time::Instant::now() + stall;
    loop {
        if writing.is_none() && (n >= CHUNK || (end && n > 0)) {
            let b = std::mem::take(&mut parts);
            writing = Some(Box::pin(file.write(at, b)));
            at += n as u64;
            n = 0;
            until = tokio::time::Instant::now() + stall;
        }
        if end && n == 0 && writing.is_none() {
            return if got == size { Ok(()) } else { Err(Stop::Length) };
        }
        tokio::select! {
            r = async { match writing.as_mut() { Some(w) => w.await, None => std::future::pending().await } } => {
                r.map_err(Stop::Disk)?;
                writing = None;
            }
            c = tokio::time::timeout_at(until, body.next()), if !end && n < CHUNK => match c {
                Err(_) => return Err(Stop::Stalled),
                Ok(None) => end = true,
                Ok(Some(Err(_))) => return Err(Stop::Body),
                Ok(Some(Ok(b))) => {
                    got += b.len() as u64;
                    if got > size {
                        return Err(Stop::Length);
                    }
                    if !b.is_empty() {
                        n += b.len();
                        parts.push(b);
                    }
                }
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Small {
    Over,
    Stalled,
    Body,
}

pub async fn small<S, E>(mut body: S, cap: usize, stall: Duration) -> Result<Vec<u8>, Small>
where
    S: futures_util::Stream<Item = Result<Bytes, E>> + Unpin,
{
    let mut out = Vec::new();
    let (mut until, mut mark) = (tokio::time::Instant::now() + stall, 0usize);
    loop {
        match tokio::time::timeout_at(until, body.next()).await {
            Err(_) => return Err(Small::Stalled),
            Ok(None) => return Ok(out),
            Ok(Some(Err(_))) => return Err(Small::Body),
            Ok(Some(Ok(b))) => {
                if out.len() + b.len() > cap {
                    return Err(Small::Over);
                }
                out.extend_from_slice(&b);
                if out.len() - mark >= CHUNK {
                    mark = out.len();
                    until = tokio::time::Instant::now() + stall;
                }
            }
        }
    }
}
