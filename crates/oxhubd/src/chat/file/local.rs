// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-DRIVER · 정:IMPL-CHAT-FILE-GUARD · 연:RULE-CHAT-FILE-PUT · model: claude-opus-5-5
//! local 드라이버 — `<base>/{id 앞 2자}/{id}/` 아래 원본 · 썸네일 · 미리보기 · 포스터 · 바이트는 `<base>/.part/{id}` 에 받는 대로 쓰고 다 받은 뒤 제 이름으로 옮긴다 · 있는 원본을 덮지 않는다.

use std::path::PathBuf;

use futures_util::StreamExt;
use oxsig::Code;
use tokio::io::AsyncWriteExt;

use super::Variant;

pub struct Local {
    pub base: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PutFault {
    Exists,
    Length,
    Io,
}

impl Local {
    pub fn open(base: &str) -> Result<Local, String> {
        let b = PathBuf::from(base);
        std::fs::create_dir_all(b.join(".part")).map_err(|e| format!("file.base {base}: {e}"))?;
        let probe = b.join(".part").join(".probe");
        std::fs::write(&probe, b"").map_err(|e| format!("file.base {base} not writable: {e}"))?;
        let _ = std::fs::remove_file(&probe);
        Ok(Local { base: b })
    }

    pub fn dir(&self, id: &str) -> PathBuf {
        self.base.join(id.get(..2).unwrap_or("00")).join(id)
    }

    pub fn path(&self, id: &str, v: Variant) -> PathBuf {
        self.dir(id).join(v.leaf())
    }

    pub fn part(&self, id: &str) -> PathBuf {
        self.base.join(".part").join(id)
    }

    pub fn size(&self, id: &str, v: Variant) -> Option<u64> {
        std::fs::metadata(self.path(id, v)).ok().filter(|m| m.is_file()).map(|m| m.len())
    }

    pub async fn put<S, E>(&self, id: &str, size: u64, mut body: S) -> Result<u64, PutFault>
    where
        S: futures_util::Stream<Item = Result<bytes::Bytes, E>> + Unpin,
    {
        if self.size(id, Variant::Original).is_some() {
            return Err(PutFault::Exists);
        }
        let part = self.part(id);
        let mut f = tokio::fs::File::create(&part).await.map_err(|_| PutFault::Io)?;
        let mut got: u64 = 0;
        while let Some(chunk) = body.next().await {
            let Ok(c) = chunk else {
                drop(f);
                let _ = tokio::fs::remove_file(&part).await;
                return Err(PutFault::Io);
            };
            got = got.saturating_add(c.len() as u64);
            if got > size {
                drop(f);
                let _ = tokio::fs::remove_file(&part).await;
                return Err(PutFault::Length);
            }
            if f.write_all(&c).await.is_err() {
                drop(f);
                let _ = tokio::fs::remove_file(&part).await;
                return Err(PutFault::Io);
            }
        }
        if got != size || f.flush().await.is_err() || f.sync_all().await.is_err() {
            drop(f);
            let _ = tokio::fs::remove_file(&part).await;
            return Err(if got != size { PutFault::Length } else { PutFault::Io });
        }
        drop(f);
        let dir = self.dir(id);
        if tokio::fs::create_dir_all(&dir).await.is_err() {
            return Err(PutFault::Io);
        }
        let to = self.path(id, Variant::Original);
        if std::fs::hard_link(&part, &to).is_err() {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(if to.exists() { PutFault::Exists } else { PutFault::Io });
        }
        let _ = tokio::fs::remove_file(&part).await;
        Ok(got)
    }

    pub async fn write(&self, id: &str, v: Variant, bytes: &[u8]) -> Result<(), Code> {
        let dir = self.dir(id);
        tokio::fs::create_dir_all(&dir).await.map_err(|_| Code::InternalError)?;
        let tmp = dir.join(format!(".{}.tmp", v.leaf()));
        tokio::fs::write(&tmp, bytes).await.map_err(|_| Code::InternalError)?;
        tokio::fs::rename(&tmp, self.path(id, v)).await.map_err(|_| Code::InternalError)
    }

    pub async fn remove(&self, id: &str) -> Result<(), Code> {
        let _ = tokio::fs::remove_file(self.part(id)).await;
        match tokio::fs::remove_dir_all(self.dir(id)).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(Code::InternalError),
        }
    }
}
