// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-DRIVER · 정:IMPL-CHAT-FILE-GUARD · 연:RULE-CHAT-FILE-PUT · model: claude-opus-5-5
//! local 드라이버 — `<base>/{id 앞 2자}/{id}/` 아래 원본 · 썸네일 · 미리보기 · 포스터 · 바이트는 `<base>/.part/{id}.{번호}` 에 받는 대로 쓰고 fsync 뒤 제 이름으로 붙인다 · 있는 원본을 덮지 않는다 · 파일 호출은 디스크 문(`disk`)만 부른다.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use oxsig::Code;

use super::Variant;
use super::disk::{self, Engine, Fault, Held};
use super::flow::{Part, Stop, receive};

pub struct Local {
    pub base: PathBuf,
    pub disk: Arc<Engine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PutFault {
    Exists,
    Length,
    Stalled,
    Busy,
    Io,
}

fn put_fault(f: Fault) -> PutFault {
    match f {
        Fault::Busy => PutFault::Busy,
        Fault::Io(std::io::ErrorKind::AlreadyExists) => PutFault::Exists,
        Fault::Io(_) => PutFault::Io,
    }
}

impl Local {
    pub async fn open(base: &str, disk: Arc<Engine>) -> Result<Local, String> {
        let b = PathBuf::from(base);
        disk::prepare(&disk, &b).await.map_err(|e| format!("file.base {base}: {e:?}"))?;
        Ok(Local { base: b, disk })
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

    pub async fn size(&self, id: &str, v: Variant) -> Result<Option<u64>, Code> {
        disk::size(&self.disk, self.path(id, v)).await.map_err(|_| Code::InternalError)
    }

    pub async fn put<S, E>(&self, id: &str, size: u64, body: S, stall: Duration) -> Result<(), PutFault>
    where
        S: futures_util::Stream<Item = Result<Bytes, E>> + Unpin,
    {
        let to = self.path(id, Variant::Original);
        if disk::size(&self.disk, to.clone()).await.map_err(put_fault)?.is_some() {
            return Err(PutFault::Exists);
        }
        let part = Part::new(&self.disk, self.parts().join(format!("{id}.{}", disk::unique())));
        let f = Held::create(&self.disk, &part.path).await.map_err(put_fault)?;
        receive(&f, size, body, stall).await.map_err(|s| match s {
            Stop::Length => PutFault::Length,
            Stop::Stalled | Stop::Body => PutFault::Stalled,
            Stop::Disk(e) => put_fault(e),
        })?;
        f.sync().await.map_err(put_fault)?;
        disk::publish(&self.disk, part.path.clone(), to).await.map_err(put_fault)?;
        part.keep();
        Ok(())
    }

    pub async fn write(&self, id: &str, v: Variant, bytes: Vec<u8>) -> Result<(), Code> {
        disk::write_small(&self.disk, self.path(id, v), bytes).await.map_err(|_| Code::InternalError)
    }

    pub async fn remove(&self, id: &str) -> Result<(), Code> {
        disk::remove_tree(&self.disk, self.dir(id)).await.map_err(|_| Code::InternalError)
    }

    pub async fn sweep_parts(&self, older: Duration) -> Result<usize, Code> {
        disk::sweep_parts(&self.disk, self.parts(), older).await.map_err(|_| Code::InternalError)
    }
}
