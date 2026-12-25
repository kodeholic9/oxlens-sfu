// author: kodeholic (powered by Claude)
// spec: v1.14 · SDK:IMPL-API-EVENT-MAP · SDK:RULE-PLAT-SERVER · model: claude-opus-5-5
//! 앱 표면 — 핸들(`Client`) · 사건 통(`Events`) · 미디어 통 둘(`Media` 패킷 · `Frames` 프레임 — 트랙마다 고른 단위대로). 콜백을 받지 않는다 — 앱이 통에서 꺼내 간다.
//! 사건 이름은 SDK 정의서 효과 표의 것이다(SDK:IMPL-API-EVENT-MAP — 플랫폼 공유 계약) · 서버사이드에 해당하지 않는 것(장치 · 재생 · 발행)은 없다(SDK:RULE-PLAT-SERVER).

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

use crate::core::{self, Cmd};
use crate::error::Error;
pub use crate::generated::ws_wire::{Duplex, Kind, MemberInfo, Permission, TokenReq, TrackEntry, TrackEntryType};
pub use crate::link::recv::{MediaFrame, Unit};
pub use crate::link::send::{OutFrame, RtpTime};
pub use crate::link::transport::{MediaPacket, Source};

type BoxError = Box<dyn std::error::Error + Send + Sync>;
type TokenFuture = Pin<Box<dyn Future<Output = Result<Option<String>, BoxError>> + Send>>;

#[derive(Clone)]
pub struct TokenProvider(Arc<dyn Fn() -> TokenFuture + Send + Sync>);

impl TokenProvider {
    pub fn new<F, Fut, E>(f: F) -> TokenProvider
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Option<String>, E>> + Send + 'static,
        E: Into<BoxError>,
    {
        TokenProvider(Arc::new(move || {
            let answer = f();
            Box::pin(async move { answer.await.map_err(Into::into) })
        }))
    }

    pub(crate) fn call(&self) -> TokenFuture {
        (self.0)()
    }
}

impl std::fmt::Debug for TokenProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TokenProvider")
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub base: String,
    pub tls_root_pem: Option<Vec<u8>>,
    pub tls_pin_pem: Option<Vec<u8>>,
    pub token: TokenProvider,
    pub media_capacity: usize,
    pub frames_capacity: usize,
    pub unit: Unit,
    #[cfg(feature = "record")]
    pub record: Option<std::sync::Arc<crate::record::Recorder>>,
    pub log: crate::log::LogConfig,
}

impl Config {
    pub fn new<F, Fut, E>(base: impl Into<String>, token: F) -> Config
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Option<String>, E>> + Send + 'static,
        E: Into<BoxError>,
    {
        Config {
            base: base.into(),
            tls_root_pem: None,
            tls_pin_pem: None,
            token: TokenProvider::new(token),
            media_capacity: 4_096,
            frames_capacity: 1_024,
            unit: Unit::Packet,
            #[cfg(feature = "record")]
            record: None,
            log: crate::log::LogConfig::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layer {
    pub spatial: Option<u8>,
    pub temporal: Option<u8>,
    pub paused: Option<bool>,
    pub priority: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Disconnected,
    Connecting,
    Active,
    Resuming,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Ok,
    Degraded,
    Recovering,
    Offline,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionInfo {
    pub state: SessionState,
    pub recovering: bool,
    pub reason: Option<(u16, String)>,
    pub user_id: Option<String>,
    pub pc_mode: Option<String>,
    pub health: Health,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    Connecting,
    Up,
    Wobbly,
    Restarting,
    Rebuilding,
    Lost,
    Closed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LinkInfo {
    pub server: String,
    pub state: LinkState,
    pub rung: u32,
    pub attempt: u32,
    pub cause: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Event {
    Session(SessionInfo),
    Closed { code: u16, name: String, retryable: bool },
    Rebuilt,
    Link(LinkInfo),
    Joined { room: String },
    JoinFailed { room: String, error: Error },
    Left { room: String },
    Forced { room: String, cause: String },
    Participants { room: String, participants: Vec<MemberInfo> },
    Tracks { room: String, tracks: Vec<TrackEntry> },
    Muted { room: String, track_id: String, muted: bool },
    Receiving { room: String, track_id: String },
    Speaker { room: String, user_id: Option<String> },
    FloorTrusted { room: String, trusted: bool },
    Resync { room: String },
    Error { room: Option<String>, error: Error },
    Published { room: String, track_id: String },
    PublishFailed { room: String, error: Error },
    TrackEnded { room: String, track_id: String, reason: String },
    KeyframeRequested { room: String, track_id: String, layer: Option<u8> },
    TargetBitrate { server: String, bps: u64 },
    Ptt { room: String, event: String, ptt: PttInfo },
    SpeakingRoom { room: Option<String> },
    Chat {
        space: String,
        msg_id: String,
        user_id: String,
        t: u64,
        content: String,
        kind: Option<String>,
        target: Option<String>,
        reply_to: Option<String>,
        keys: Option<Vec<String>>,
        ext: Option<serde_json::Value>,
        source: ChatSource,
    },
    Permission { room: String, permission: Option<Permission> },
    RecordStopped { reason: String },
    RecordConsumerStopped { reason: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatSource {
    Live,
    Catchup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackSpec {
    pub kind: Kind,
    pub duplex: Duplex,
    pub simulcast: bool,
    pub codec: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub session: Option<SessionInfo>,
    pub speaking_room: Option<String>,
    pub rooms: Vec<RoomView>,
    pub gated: u64,
    pub sent: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoomView {
    pub room: String,
    pub joined: bool,
    pub server: Option<String>,
    pub speaker: Option<String>,
    pub ptt: PttInfo,
    pub permission: Option<Permission>,
    pub published: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PttInfo {
    pub state: String,
    pub trusted: bool,
    pub remaining_sec: Option<u32>,
    pub priority: Option<u8>,
    pub queue_position: Option<u8>,
    pub last_deny: Option<FloorCause>,
    pub last_revoke: Option<FloorCause>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloorCause {
    pub cause: u16,
    pub text: Option<String>,
}

pub mod floor {
    pub use crate::generated::floor_consts::{deny, revoke};
    pub const T1_MS: u64 = crate::generated::floor_consts::timers::T1_MS;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub media_dropped: u64,
    pub media_unrouted: u64,
    pub decrypt_fail: u64,
    pub frames_dropped: u64,
    pub nack_sent: u64,
    pub rtx_recovered: u64,
    pub lost: u64,
    pub pli_sent: u64,
    pub rr_sent: u64,
    pub frames_broken: u64,
    pub frames_skipped: u64,
    pub qa_dropped: u64,
    pub rtx_sent: u64,
    pub remb_bps: u64,
    pub target_bps: u64,
    pub send_loss_permille: u64,
    pub frames_sent: u64,
    pub frames_gated: u64,
    pub qa_send_dropped: u64,
}

pub struct LocalTrack {
    id: u64,
    pub room: String,
    pub track_id: String,
    pub codec: String,
    frames: Vec<mpsc::Sender<OutFrame>>,
    cmd: mpsc::UnboundedSender<Cmd>,
}

impl LocalTrack {
    pub async fn write(&self, f: OutFrame) -> Result<(), Error> {
        if self.frames.len() != 1 {
            return Err(Error::sdk("LAYER_REQUIRED", crate::error::Category::State));
        }
        self.frames[0].send(f).await.map_err(|_| Error::closed("CLOSED"))
    }

    pub async fn write_layer(&self, layer: u8, f: OutFrame) -> Result<(), Error> {
        let tx = self.frames.get(usize::from(layer)).ok_or_else(|| Error::sdk("NO_SUCH_LAYER", crate::error::Category::State))?;
        tx.send(f).await.map_err(|_| Error::closed("CLOSED"))
    }

    pub fn layers(&self) -> usize {
        self.frames.len()
    }

    pub async fn drain(&self) {
        while self.frames.iter().any(|f| f.capacity() < f.max_capacity()) {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
    }

    pub async fn set_duplex(&self, duplex: Duplex) -> Result<(), Error> {
        let (tx, rx) = oneshot::channel();
        self.cmd.send(Cmd::SetDuplex(self.id, duplex == Duplex::Half, tx)).map_err(|_| Error::closed("CLOSED"))?;
        rx.await.map_err(|_| Error::closed("CLOSED"))?
    }

    pub async fn set_muted(&self, muted: bool) -> Result<(), Error> {
        let (tx, rx) = oneshot::channel();
        self.cmd.send(Cmd::SetMuted(self.id, muted, tx)).map_err(|_| Error::closed("CLOSED"))?;
        rx.await.map_err(|_| Error::closed("CLOSED"))?
    }

    pub fn unpublish(self) {
        let _ = self.cmd.send(Cmd::Unpublish(self.id));
    }
}

#[derive(Clone)]
pub struct Client {
    cmd: mpsc::UnboundedSender<Cmd>,
}

pub struct Events {
    rx: mpsc::UnboundedReceiver<Event>,
}

impl Events {
    pub async fn next(&mut self) -> Option<Event> {
        self.rx.recv().await
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    pub at_ms: u64,
    pub area: String,
    pub key: String,
    pub from: String,
    pub to: Option<String>,
    pub label: Option<String>,
    pub cause: String,
    pub impossible: bool,
}

pub struct Transitions {
    rx: mpsc::UnboundedReceiver<Transition>,
}

impl Transitions {
    pub async fn next(&mut self) -> Option<Transition> {
        self.rx.recv().await
    }
}

pub struct Media {
    rx: mpsc::Receiver<MediaPacket>,
}

impl Media {
    pub async fn next(&mut self) -> Option<MediaPacket> {
        self.rx.recv().await
    }
}

pub struct Frames {
    rx: mpsc::Receiver<MediaFrame>,
}

impl Frames {
    pub async fn next(&mut self) -> Option<MediaFrame> {
        self.rx.recv().await
    }
}

impl Client {
    pub fn create(cfg: Config) -> Result<(Client, Events, Media, Frames), Error> {
        let (ev_tx, ev_rx) = mpsc::unbounded_channel();
        let (media_tx, media_rx) = mpsc::channel(cfg.media_capacity.max(16));
        let (frames_tx, frames_rx) = mpsc::channel(cfg.frames_capacity.max(16));
        let cmd = core::spawn(cfg, ev_tx, media_tx, frames_tx)?;
        Ok((Client { cmd }, Events { rx: ev_rx }, Media { rx: media_rx }, Frames { rx: frames_rx }))
    }

    pub async fn connect(&self) -> Result<(), Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::Connect(tx))?;
        rx.await.map_err(|_| Error::closed("CLOSED"))?
    }

    pub async fn open(cfg: Config) -> Result<(Client, Events, Media, Frames), Error> {
        let (c, e, m, f) = Client::create(cfg)?;
        c.connect().await?;
        Ok((c, e, m, f))
    }

    fn send(&self, c: Cmd) -> Result<(), Error> {
        self.cmd.send(c).map_err(|_| Error::closed("CLOSED"))
    }

    pub async fn join(&self, room: &str) -> Result<(), Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::Join(room.to_string(), tx))?;
        rx.await.map_err(|_| Error::closed("CLOSED"))?
    }

    pub async fn leave(&self, room: &str) -> Result<(), Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::Leave(room.to_string(), tx))?;
        rx.await.map_err(|_| Error::closed("CLOSED"))?
    }

    pub async fn close(&self) {
        let (tx, rx) = oneshot::channel();
        if self.send(Cmd::Close(tx)).is_ok() {
            let _ = tokio::time::timeout(Duration::from_secs(2), rx).await;
        }
    }

    pub async fn join_speaking(&self, room: &str) -> Result<(), Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::JoinSpeaking(room.to_string(), tx))?;
        rx.await.map_err(|_| Error::closed("CLOSED"))?
    }

    pub async fn set_speaking_room(&self, room: &str) -> Result<(), Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::SetSpeakingRoom(room.to_string(), tx))?;
        rx.await.map_err(|_| Error::closed("CLOSED"))?
    }

    pub async fn publish(&self, room: &str, spec: TrackSpec) -> Result<LocalTrack, Error> {
        let n = if spec.simulcast { 2 } else { 1 };
        let (ftx, frx): (Vec<_>, Vec<_>) = (0..n).map(|_| mpsc::channel(crate::core::FRAME_QUEUE)).unzip();
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::Publish(room.to_string(), spec, frx, tx))?;
        let (id, track_id, codec) = rx.await.map_err(|_| Error::closed("CLOSED"))??;
        Ok(LocalTrack { id, room: room.to_string(), track_id, codec, frames: ftx, cmd: self.cmd.clone() })
    }

    pub async fn ptt_press(&self, room: &str, priority: u8) -> Result<(), Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::PttPress(room.to_string(), priority, tx))?;
        rx.await.map_err(|_| Error::closed("CLOSED"))?
    }

    pub async fn ptt_release(&self, room: &str) -> Result<(), Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::PttRelease(room.to_string(), tx))?;
        rx.await.map_err(|_| Error::closed("CLOSED"))?
    }

    pub async fn send_chat(&self, space: &str, content: &str, msg_id: Option<&str>) -> Result<u64, Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::Chat(space.to_string(), content.to_string(), msg_id.map(str::to_string), tx))?;
        rx.await.map_err(|_| Error::closed("CLOSED"))?
    }

    pub async fn chat_catchup(&self, space: Option<&str>, t: Option<u64>) -> Result<(), Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::ChatCatchup(space.map(str::to_string), t, tx))?;
        rx.await.map_err(|_| Error::closed("CLOSED"))?.map(|_| ())
    }

    pub async fn snapshot(&self) -> Result<Snapshot, Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::Snapshot(tx))?;
        rx.await.map_err(|_| Error::closed("CLOSED"))
    }

    pub fn set_unit(&self, track_id: impl Into<String>, unit: Unit) -> Result<(), Error> {
        self.send(Cmd::SetUnit(track_id.into(), unit))
    }

    pub async fn set_layer(&self, track_id: &str, layer: Layer) -> Result<(), Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::SetLayer(track_id.to_string(), layer, tx))?;
        rx.await.map_err(|_| Error::closed("CLOSED"))?
    }

    pub fn request_keyframe(&self, track_id: impl Into<String>) -> Result<(), Error> {
        self.send(Cmd::RequestKey(track_id.into()))
    }

    pub fn transitions(&self) -> Transitions {
        let (tx, rx) = mpsc::unbounded_channel();
        let _ = self.send(Cmd::Diag(tx));
        Transitions { rx }
    }

    #[cfg(feature = "record")]
    pub fn records(&self, capacity: usize) -> crate::record::Records {
        let (tx, rx) = mpsc::channel(capacity.max(16));
        let shared = std::sync::Arc::new(crate::record::Shared::default());
        let _ = self.send(Cmd::Records(tx, shared.clone()));
        crate::record::Records::new(rx, shared)
    }

    pub fn log(&self, line: crate::log::AppLine) {
        let _ = self.send(Cmd::Log(line));
    }

    pub async fn stats(&self) -> Stats {
        let (tx, rx) = oneshot::channel();
        if self.send(Cmd::Stats(tx)).is_err() {
            return Stats::default();
        }
        rx.await.unwrap_or_default()
    }
}

pub fn new_msg_id(user_id: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(user_id.as_bytes());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let ms = (now.as_millis() as u64) & 0xffff_ffff_ffff;
    let mut r = [0u8; 8];
    if getrandom::fill(&mut r).is_err() {
        r.copy_from_slice(&(now.as_nanos() as u64).to_be_bytes());
    }
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    format!("{}{ms:012x}{}", hex(&h[..4]), hex(&r))
}
