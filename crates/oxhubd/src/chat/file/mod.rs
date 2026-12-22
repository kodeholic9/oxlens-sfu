// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-STORE · 정:IMPL-CHAT-FILE-DRIVER · 정:IMPL-CHAT-FILE-GUARD · 정:IMPL-CHAT-FILE-SWEEP · 연:RULE-CHAT-FILE-SWITCH · 연:RULE-CHAT-FILE-LIFE · 연:RULE-CHAT-FILE-THUMB · model: claude-opus-5-5
//! 파일 기능 — `[file]` 표가 있는 게이트웨이에만 선다 · 메타는 채팅 저장소 · 바이트는 드라이버(local 디렉터리 · s3 서명 주소) · 스레드 · 상한은 파일 쪽 한 벌(`plane`) · 막히는 파일 호출은 디스크 문(`disk`)만 · 한 시간마다 정리(만료 · 묶이지 않음 · 녹취 보관 → 지움 표시 → 바이트 지우고 행 지움).

pub mod disk;
pub mod flow;
pub mod http;
pub mod local;
pub mod plane;
pub mod s3;
pub mod sigv4;
pub mod thumb;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use common::system::{FileDriver, FileSection};
use oxsig::Code;
use oxsig::msg::FileUpload;

use self::plane::Plane;
use crate::chat::store::{Store, Sweep, UNBOUND_MS};

pub const EXPIRES_MS: u64 = 86_400_000;
pub const SWEEP_EVERY: Duration = Duration::from_secs(3_600);
pub const SWEEP_BATCH: usize = 256;
pub const POSTER_MAX: usize = 2 * 1024 * 1024;
pub const NAME_MAX: usize = 255;
pub const GET_URL_SECS: u64 = 300;
const DAY_MS: u64 = 86_400_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    Original,
    Thumbnail,
    Preview,
    Poster,
}

impl Variant {
    pub fn leaf(self) -> &'static str {
        match self {
            Variant::Original => "original",
            Variant::Thumbnail => "thumbnail.jpg",
            Variant::Preview => "preview.jpg",
            Variant::Poster => "poster",
        }
    }

    pub const ALL: [Variant; 4] = [Variant::Original, Variant::Thumbnail, Variant::Preview, Variant::Poster];
}

pub enum Driver {
    Local(local::Local),
    S3(s3::S3),
}

pub struct Files {
    pub cfg: FileSection,
    pub driver: Driver,
    pub plane: Arc<Plane>,
    pub store: Arc<Store>,
}

pub enum Served {
    Path(PathBuf),
    Redirect(String),
}

impl Files {
    pub async fn open(cfg: &FileSection, store: Arc<Store>, plane: Arc<Plane>) -> Result<Files, String> {
        let driver = match cfg.driver {
            FileDriver::Local => Driver::Local(local::Local::open(&cfg.base, plane.disk.clone()).await?),
            FileDriver::S3 => Driver::S3(s3::S3::open(cfg, plane.disk.clone())?),
        };
        Ok(Files { cfg: cfg.clone(), driver, plane, store })
    }

    pub fn local(&self) -> Option<&local::Local> {
        match &self.driver {
            Driver::Local(l) => Some(l),
            Driver::S3(_) => None,
        }
    }

    pub async fn upload(&self, id: &str, expires_at: u64) -> Result<FileUpload, Code> {
        match &self.driver {
            Driver::Local(_) => Ok(FileUpload { url: format!("{}{id}", crate::chat::store::FILE_PATH), headers: None }),
            Driver::S3(s) => {
                let secs = expires_at.saturating_sub(common::now_ms()).div_ceil(1_000).max(1);
                Ok(FileUpload { url: s.url("PUT", id, Variant::Original, secs, &[]).await?, headers: None })
            }
        }
    }

    pub async fn size(&self, id: &str) -> Result<Option<u64>, Code> {
        match &self.driver {
            Driver::Local(l) => l.size(id, Variant::Original).await,
            Driver::S3(s) => s.head(id, Variant::Original).await,
        }
    }

    pub async fn put_small(&self, id: &str, v: Variant, bytes: Vec<u8>, mime: &str) -> Result<(), Code> {
        match &self.driver {
            Driver::Local(l) => l.write(id, v, bytes).await,
            Driver::S3(s) => s.put(id, v, bytes, mime).await,
        }
    }

    pub async fn source(&self, id: &str, v: Variant) -> Result<Option<PathBuf>, Code> {
        match &self.driver {
            Driver::Local(l) => Ok(l.size(id, v).await?.map(|_| l.path(id, v))),
            Driver::S3(s) => s.fetch(id, v).await,
        }
    }

    pub fn release(&self, p: &std::path::Path) {
        if let Driver::S3(_) = &self.driver {
            disk::drop_file(&self.plane.disk, p.to_path_buf());
        }
    }

    pub async fn served(&self, id: &str, v: Variant, name: &str, mime: &str) -> Result<Served, Code> {
        match &self.driver {
            Driver::Local(l) => Ok(Served::Path(l.path(id, v))),
            Driver::S3(s) => {
                let extra = [("response-content-disposition", http::disposition(name)), ("response-content-type", mime.to_string())];
                Ok(Served::Redirect(s.url("GET", id, v, GET_URL_SECS, &extra).await?))
            }
        }
    }

    pub async fn remove(&self, id: &str) -> Result<(), Code> {
        match &self.driver {
            Driver::Local(l) => l.remove(id).await,
            Driver::S3(s) => {
                for v in Variant::ALL {
                    s.delete(id, v).await?;
                }
                Ok(())
            }
        }
    }

    pub async fn sweep_once(&self, now: u64) -> Result<(usize, usize), Code> {
        let sw = Sweep { now, unbound_ms: UNBOUND_MS, rec_keep_ms: u64::from(self.cfg.rec_keep_days()).saturating_mul(DAY_MS) };
        let st = self.store.clone();
        let marked = tokio::task::spawn_blocking(move || st.file_mark(sw)).await.unwrap_or(Err(Code::InternalError))?;
        if let Driver::Local(l) = &self.driver
            && let Err(c) = l.sweep_parts(Duration::from_millis(EXPIRES_MS)).await
        {
            tracing::warn!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-SWEEP", code = c.num(), "half-received bytes not swept");
        }
        let mut removed = 0;
        loop {
            let st = self.store.clone();
            let ids = tokio::task::spawn_blocking(move || st.file_gone(SWEEP_BATCH)).await.unwrap_or(Err(Code::InternalError))?;
            if ids.is_empty() {
                break;
            }
            let n = ids.len();
            let mut left = 0;
            for id in ids {
                if let Err(c) = self.remove(&id).await {
                    tracing::warn!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-SWEEP", file = %id, code = c.num(), "file bytes not removed — the row stays for the next sweep");
                    left += 1;
                    continue;
                }
                let (st, i) = (self.store.clone(), id.clone());
                if tokio::task::spawn_blocking(move || st.file_forget(&i)).await.unwrap_or(Err(Code::InternalError))? {
                    removed += 1;
                }
            }
            if left == n || n < SWEEP_BATCH {
                break;
            }
        }
        Ok((marked, removed))
    }

    pub async fn sweep_loop(self: Arc<Files>) {
        let mut tick = tokio::time::interval(SWEEP_EVERY);
        loop {
            tick.tick().await;
            match self.sweep_once(common::now_ms()).await {
                Ok((m, r)) if m > 0 || r > 0 => tracing::info!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-SWEEP", marked = m, removed = r, "file sweep"),
                Ok(_) => {}
                Err(c) => tracing::warn!(kind = "diag", spec = "SV-IMPL-CHAT-FILE-SWEEP", code = c.num(), "file sweep failed"),
            }
        }
    }
}
