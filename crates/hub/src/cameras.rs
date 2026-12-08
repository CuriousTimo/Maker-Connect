//! Network cameras (ONVIF/RTSP), straight to the hub: the module `cameras` (docs/archive/plans/cameras.md,
//! "Network cameras"). Here: the cameras' sessions and video; [`store`]: the table and who may
//! watch; [`page`]: the pages, the player and the video route.
//!
//! The RTSP side is ported from retina's own example, function by function:
//! `reference/retina/examples/client/src/webcodecs.rs` (`run`, `receive_frames`) at
//! scottlamb/retina `2b6b7fe0a6f6a5bf69d5e9c8d4fd785ccd090873`, Copyright (C) The Retina
//! Authors, SPDX-License-Identifier: MIT OR Apache-2.0; the RTSP client is the `retina` crate
//! 0.4.22. The browser side is go2rtc's (owner, 2026-11-16: "MSE"): [`serve_mse`], [`mp4`],
//! [`iso`] and the player `cameras/video-rtc.js`, from go2rtc v1.10.0 (`e220416`, MIT);
//! audit `docs/audits/go2rtc-mse.md`.
//!
//! What differs from retina's example, and only on the hub's side (towards the camera it
//! sends what the example sends: the same describe, user agent, stream choice, setup, play):
//! - one session per camera address while someone watches it, instead of one per program, as
//!   go2rtc v1.10.0's streams (`internal/streams`): a [`Running`] per camera id and [`Stream`]
//!   (its task, its viewers and, while it plays, its `frames_tx`). The first viewer starts it
//!   (`add_consumer.go` `AddConsumer` → `Producer.Dial`, `start`) and waits for its open; the
//!   last one leaving ends it at once, its reconnecting too (`stream.go:64-77` `RemoveConsumer` →
//!   `stopProducers` → `producer.go:252-277` `stop`: `p.workerID++`). Saving or removing a camera
//!   ends its sessions (owner, 2026-11-16); its viewers open it again (#138);
//! - a camera may have a second address, its sub stream (#136), a session of its own (go2rtc:
//!   another stream); which view reads it is ours (the machine page's small Now preview);
//! - its viewers are go2rtc's MSE websocket (`/cameras/{id}/ws`, [`serve_mse`]) instead of the
//!   example's WebCodecs websocket: `FrameItem` carries the frame, its RTP timestamp and its
//!   parameters (`avcC`, size) instead of the example's two WebCodecs messages; the example's
//!   `serve_websocket`, its `index.html` and `webcodecs.js` are not used;
//! - a camera's user and password come from its form, an empty field being "not given" as a
//!   flag left out of the example's command line; the example's `creds()` is inline, and its
//!   `(None, Some)` arm (`unreachable!()`, clap forbids it) is an error before connecting;
//! - `log::` lines are `eprintln!`, as everywhere in the hub; no `--tls` (MSE needs none);
//! - the example ends the program when the RTSP session ends; here the camera is opened again
//!   as go2rtc v1.10.0 does it (`internal/streams/producer.go`, `worker` and `reconnect`: at
//!   once, then after 1 s, 5 s, 10 s or a minute; owner, 2026-11-20: "pak de reconnect op
//!   zoals go2rtc"), and its viewers stay connected;
//! - the example serves only after the camera is open; here the viewer waits for the open, as
//!   go2rtc's `handlerWSMSE` waits for `AddConsumer`. When the open failed the viewer gets its
//!   error (`mse: streams: …`) and no session is left, so the next viewer opens it again, as
//!   go2rtc's `Producer.Dial` (`internal/streams/producer.go:63-78`: `if p.state == stateNone {`
//!   … `if err != nil { return err }`, the state stays `stateNone`);
//! - ours (#138, UI only): `/cameras/{id}/status`, the session's status by SSE for its player.
//! - `run` is split into `open` and `run`; no ctrl-C `select!` (the hub has its own);
//! - error types (`anyhow` → `Box<dyn Error>`/`retina::Error`) and log texts are the hub's;
//!   the two `debug!` lines and `next_frame_num` (only for them) are left out; the URL is
//!   logged without user and password (the example logs no URL).

pub mod agent;
pub mod iso;
pub mod mp4;
pub mod onvif;
pub mod page;
pub mod store;

use std::collections::HashMap;
use std::sync::Mutex;

use axum::extract::ws::Message;
use bytes::Bytes;
use futures_util::StreamExt as _;
use retina::{client::SetupOptions, codec::VideoParameters};

/// A camera to open, as the example's `Source`.
pub struct Source {
    /// `rtsp://` URL to connect to.
    pub url: url::Url,
    /// Username to send if the server requires authentication.
    pub username: Option<String>,
    /// Password; requires username.
    pub password: Option<String>,
}

/// Which of a camera's addresses a viewer watches: its own, or (ours, for small views, #136) its
/// sub stream when it has one. Each is a stream of its own, as go2rtc's streams are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Stream {
    Main,
    Sub,
}

/// A session: one camera address while someone watches it (go2rtc's `Stream` with its one
/// `Producer`).
type Key = (i64, Stream);

/// A session: its task, its viewers, and its frames for every viewer (the example's
/// `frames_tx`), there while it plays. `generation` tells a session from a later one of the same
/// key (go2rtc's `workerID`).
struct Running {
    generation: u64,
    task: tokio::task::AbortHandle,
    viewers: usize,
    opened: tokio::sync::watch::Receiver<Opened>,
    frames: Option<tokio::sync::broadcast::Sender<FrameItem>>,
    /// The frames since the last key frame, for a new viewer to start at once (ours, owner
    /// 2026-11-16: "doe a maar nu"; go2rtc's viewer waits for the next key frame).
    gop: Gop,
}

/// How a session's first open went, for the viewers waiting on it (go2rtc's `Dial`).
#[derive(Clone, Debug)]
enum Opened {
    Dialing,
    Playing,
    Failed(String),
}

/// The frames from the last key frame on, kept as they are sent; filled and read under its
/// lock, so a new viewer gets these and then exactly the frames after them.
type Gop = std::sync::Arc<Mutex<Vec<FrameItem>>>;

/// The sessions.
static RUNNING: Mutex<Option<HashMap<Key, Running>>> = Mutex::new(None);

fn running<T>(f: impl FnOnce(&mut HashMap<Key, Running>) -> T) -> T {
    f(RUNNING.lock().unwrap().get_or_insert_with(HashMap::new))
}

/// Why a camera does not play, by camera id: what its session's last start or end said (the
/// hub's log line, without user and password), for its pages; gone when it starts again.
static PROBLEMS: Mutex<Option<HashMap<i64, String>>> = Mutex::new(None);

fn problems<T>(f: impl FnOnce(&mut HashMap<i64, String>) -> T) -> T {
    let out = f(PROBLEMS.lock().unwrap().get_or_insert_with(HashMap::new));
    changed();
    out
}

/// Told whenever a camera's [`Status`] may have changed (ours: the pages' status by SSE, #138).
static CHANGED: std::sync::LazyLock<tokio::sync::watch::Sender<()>> =
    std::sync::LazyLock::new(|| tokio::sync::watch::channel(()).0);

fn changed() {
    CHANGED.send_modify(|_| {});
}

/// Wakes when a camera's [`Status`] may have changed.
pub(crate) fn status_changes() -> tokio::sync::watch::Receiver<()> {
    CHANGED.subscribe()
}

/// How a camera's session is doing, for its pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Status {
    /// Its frames go to the viewers.
    Playing,
    /// Its session is opening the camera.
    Connecting,
    /// It does not play: what went wrong.
    Failed(String),
    /// No session: nobody watches it.
    Off,
}

/// A camera's [`Status`] now.
pub(crate) fn status(id: i64) -> Status {
    if let Some(problem) = problems(|p| p.get(&id).cloned()) {
        return Status::Failed(problem);
    }
    running(|r| {
        let sessions: Vec<_> = r
            .iter()
            .filter(|(k, _)| k.0 == id)
            .map(|(_, r)| r)
            .collect();
        if sessions.iter().any(|r| r.frames.is_some()) {
            Status::Playing
        } else if sessions.is_empty() {
            Status::Off
        } else {
            Status::Connecting
        }
    })
}

/// An error's text as a camera's page shows it: without its password, should the error
/// quote it.
fn shown_error(error: &dyn std::fmt::Display, source: &Source) -> String {
    let text = error.to_string();
    match source.password.as_deref().filter(|p| !p.is_empty()) {
        Some(password) => text.replace(password, "…"),
        None => text,
    }
}

/// A frame ready to be broadcast to all websockets (the example's `FrameItem`, carrying what
/// go2rtc's muxer needs instead of the example's WebCodecs messages): the frame in AVC form,
/// its 32-bit RTP timestamp, and its parameters (`avcC`, width and height).
#[derive(Clone)]
pub(crate) struct FrameItem {
    pub(crate) data: Bytes,
    pub(crate) rtp_timestamp: u32,
    pub(crate) avcc: Bytes,
    pub(crate) size: (u16, u16),
}

/// retina's `avcC` record and the picture's width and height (for the muxer).
fn mse_parameters(parameters: &VideoParameters) -> (Bytes, (u16, u16)) {
    let (width, height) = parameters.pixel_dimensions();
    (
        Bytes::copy_from_slice(parameters.extra_data()),
        (
            u16::try_from(width).unwrap_or(u16::MAX),
            u16::try_from(height).unwrap_or(u16::MAX),
        ),
    )
}

/// Receives frames from the RTSP server and sends them to `frames_tx` (the example's
/// `receive_frames`: parameters kept until a frame has new ones, nothing before the first).
async fn receive_frames(
    mut session: retina::client::Demuxed,
    frames_tx: tokio::sync::broadcast::Sender<FrameItem>,
    gop: Gop,
) -> Result<(), retina::Error> {
    let mut cur_parameters: Option<(Bytes, (u16, u16))> = None;
    while let Some(item) = session.next().await {
        if let retina::codec::CodecItem::VideoFrame(frame) = item? {
            let stream_params = session.streams()[frame.stream_id()].parameters();
            let parameters = if let Some(cur_parameters) = cur_parameters.as_ref()
                && !frame.has_new_parameters()
            {
                cur_parameters
            } else if let Some(retina::codec::ParametersRef::Video(p)) = stream_params {
                cur_parameters.insert(mse_parameters(p))
            } else if cur_parameters.is_some() {
                unreachable!()
            } else {
                continue; // wait for initial parameters.
            };
            let item = FrameItem {
                data: Bytes::copy_from_slice(frame.data()),
                rtp_timestamp: frame.timestamp().timestamp() as u32,
                avcc: parameters.0.clone(),
                size: parameters.1,
            };
            // Ours: keep the frames since the last key frame (retina's random access point).
            let mut kept = gop.lock().unwrap();
            if frame.is_random_access_point() {
                kept.clear();
            }
            if frame.is_random_access_point() || !kept.is_empty() {
                kept.push(item.clone());
            }
            let _ = frames_tx.send(item);
            drop(kept);
        }
    }
    Ok(())
}

/// An `onvif://user:pass@host:port[?subtype=N]` address (go2rtc's scheme, [`onvif`]) is turned into
/// the camera's RTSP address by `GetCapabilities`, `GetProfiles` and `GetStreamUri`; any other
/// address is used as it is. The user and password of the camera's form go into the address when it
/// has none (go2rtc takes them from the address only); in the answer they are split off again for
/// the RTSP client, which takes them as credentials (retina refuses them in the URL).
async fn resolved(source: &Source) -> Result<Source, String> {
    if source.url.scheme() != "onvif" {
        return Ok(Source {
            url: source.url.clone(),
            username: source.username.clone(),
            password: source.password.clone(),
        });
    }
    let mut address = source.url.clone();
    if address.username().is_empty()
        && address.password().is_none()
        && let Some(username) = source.username.as_deref().filter(|u| !u.is_empty())
    {
        let _ = address.set_username(username);
        let _ = address.set_password(source.password.as_deref().filter(|p| !p.is_empty()));
    }
    let rtsp = tokio::task::spawn_blocking(move || onvif::resolve(address.as_str()))
        .await
        .map_err(|e| e.to_string())??;
    let mut url: url::Url = rtsp.parse().map_err(|e: url::ParseError| e.to_string())?;
    let decode = |s: &str| {
        percent_encoding::percent_decode_str(s)
            .decode_utf8_lossy()
            .into_owned()
    };
    let username = (!url.username().is_empty()).then(|| decode(url.username()));
    let password = url.password().map(decode);
    let _ = url.set_username("");
    let _ = url.set_password(None);
    Ok(Source {
        url,
        username: username.or_else(|| source.username.clone()),
        password: password.or_else(|| source.password.clone()),
    })
}

/// The example's `run`, up to serving: describe, pick the video stream, set up, play.
async fn open(source: &Source) -> Result<retina::client::Demuxed, Box<dyn std::error::Error>> {
    let source = &resolved(source).await?;
    let creds = match (source.username.clone(), source.password.clone()) {
        (Some(username), password) => Some(retina::client::Credentials {
            username,
            password: password.unwrap_or_default(),
        }),
        (None, None) => None,
        (None, Some(_)) => return Err("a camera password requires a username".into()),
    };
    let mut session = retina::client::Session::describe(
        source.url.clone(),
        retina::client::SessionOptions::default()
            .creds(creds)
            .user_agent("Retina webcodecs example".to_owned()),
    )
    .await?;

    let video_stream_i = session.streams().iter().position(|s| {
        if s.media() == "video" {
            let encoding_name = s.encoding_name();
            if matches!(encoding_name, "h264" | "h265" | "jpeg") {
                eprintln!("camera: using {encoding_name} video stream");
                return true;
            }
            eprintln!(
                "camera: ignoring {} video stream because it's unsupported",
                s.encoding_name(),
            );
        }
        false
    });
    let Some(video_stream_i) = video_stream_i else {
        return Err("no suitable video stream found".into());
    };
    session
        .setup(
            video_stream_i,
            SetupOptions::default().frame_format(retina::codec::FrameFormat::MP4),
        )
        .await?;
    Ok(session
        .play(retina::client::PlayOptions::default())
        .await?
        .demuxed()?)
}

/// Opens the camera and keeps its frames going to the viewers. The first open's outcome goes to
/// `opened` (go2rtc's `Dial`, which the first viewer waits for); when it fails the task ends and the
/// session is gone (go2rtc: the state stays `stateNone`, so the next viewer dials again). When the
/// session ends, with an error or without, it opens the camera again (go2rtc's `Producer.worker`,
/// which calls `reconnect(workerID, 0)` whenever `conn.Start()` returns); the viewers stay connected
/// and get the frames of the new session (go2rtc's `receiver.Replace`). It runs until the last
/// viewer leaves or [`stop`] aborts it (go2rtc: `stop` changes the `workerID`).
async fn run(
    key: Key,
    generation: u64,
    source: Source,
    opened: tokio::sync::watch::Sender<Opened>,
) {
    let id = key.0;
    let (frames_tx, _) = tokio::sync::broadcast::channel(64);
    let shown = {
        let mut url = source.url.clone();
        let _ = url.set_password(None);
        let _ = url.set_username("");
        url
    };
    let mut session = match open(&source).await {
        Ok(session) => session,
        Err(error) => {
            let error = shown_error(&error, &source);
            eprintln!("camera {id} {shown}: {error}");
            running(|r| {
                if r.get(&key).is_some_and(|r| r.generation == generation) {
                    r.remove(&key);
                }
            });
            problems(|p| p.insert(id, error.clone()));
            let _ = opened.send(Opened::Failed(error));
            return;
        }
    };
    let gop = running(|r| {
        r.get_mut(&key)
            .filter(|r| r.generation == generation)
            .map(|r| {
                r.frames = Some(frames_tx.clone());
                r.gop.clone()
            })
    });
    let Some(gop) = gop else {
        return;
    };
    let _ = opened.send(Opened::Playing);
    loop {
        eprintln!("camera {id} {shown}: playing");
        problems(|p| p.remove(&id));
        let res = receive_frames(session, frames_tx.clone(), gop.clone()).await;
        // The kept frames belong to the session that ended.
        gop.lock().unwrap().clear();
        eprintln!("camera {id} {shown}: RTSP session ending: {res:?}");
        let ended = match res {
            Ok(()) => "The camera ended its stream.".to_owned(),
            Err(error) => format!("The stream broke off: {}", shown_error(&error, &source)),
        };
        problems(|p| p.insert(id, format!("{ended} Reconnecting…")));
        session = reconnect(id, &source, &shown, &ended).await;
    }
}

/// How long go2rtc's `Producer.reconnect` waits after its `retry`-th failed attempt: a second
/// for the first five, 5 seconds up to ten, 10 seconds up to twenty, then a minute.
fn retry_wait(retry: u32) -> std::time::Duration {
    std::time::Duration::from_secs(match retry {
        0..5 => 1,
        5..10 => 5,
        10..20 => 10,
        _ => 60,
    })
}

/// go2rtc's `Producer.reconnect`: opens the camera again at once, and after each failure again
/// after [`retry_wait`], until it opens.
async fn reconnect(
    id: i64,
    source: &Source,
    shown: &url::Url,
    ended: &str,
) -> retina::client::Demuxed {
    let mut retry = 0;
    loop {
        eprintln!("camera {id} {shown}: retry={retry}");
        // The error's text only: `open`'s error is not `Send` and must not live across the wait.
        let error = match open(source).await {
            Ok(session) => return session,
            Err(error) => shown_error(&error, source),
        };
        eprintln!("camera {id} {shown}: {error}");
        problems(|p| p.insert(id, format!("{ended} Reconnecting: {error}")));
        tokio::time::sleep(retry_wait(retry)).await;
        retry += 1;
    }
}

/// The address a camera's `stream` is read from: its own, or its sub stream (the main one when it
/// has none). `None`: a camera without one (an agent's), or an address that does not parse (said on
/// its pages).
fn source_of(camera: &store::Camera, stream: Stream) -> Option<Source> {
    if camera.source == "agent" {
        return None;
    }
    let url = match stream {
        Stream::Sub => camera.sub_url.as_deref().unwrap_or(&camera.url),
        Stream::Main => &camera.url,
    };
    match url.parse::<url::Url>() {
        Ok(url) => Some(Source {
            url,
            username: camera.username.clone(),
            password: camera.password.clone(),
        }),
        Err(error) => {
            eprintln!("camera {}: not an address: {error}", camera.id);
            problems(|p| p.insert(camera.id, format!("Not an address: {error}")));
            None
        }
    }
}

/// The next session's generation (go2rtc's `workerID`).
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// One more viewer of a camera's stream (go2rtc's `AddConsumer`): the first viewer starts its
/// session (`Producer.Dial` and `start`), every viewer waits for the first open; then the frames
/// since the last key frame, and the frames after them. `Err`: why it does not play (go2rtc's
/// `formatError`: "streams: " and the dial's error). The viewer leaves when its [`Viewing`] drops.
pub(crate) async fn watch(
    camera: &store::Camera,
    stream: Stream,
) -> Result<
    (
        Viewing,
        Vec<FrameItem>,
        tokio::sync::broadcast::Receiver<FrameItem>,
    ),
    String,
> {
    let Some(source) = source_of(camera, stream) else {
        return Err("streams: this camera has no stream".to_owned());
    };
    let key = (camera.id, stream);
    let (mut opened, generation) = running(|r| {
        let session = r.entry(key).or_insert_with(|| {
            let generation = GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let (tx, rx) = tokio::sync::watch::channel(Opened::Dialing);
            let task = tokio::spawn(run(key, generation, source, tx)).abort_handle();
            Running {
                generation,
                task,
                viewers: 0,
                opened: rx,
                frames: None,
                gop: Gop::default(),
            }
        });
        session.viewers += 1;
        (session.opened.clone(), session.generation)
    });
    let viewing = Viewing { key, generation };
    changed();
    let outcome = opened
        .wait_for(|o| !matches!(o, Opened::Dialing))
        .await
        .map(|o| o.clone());
    let failed = match outcome {
        Ok(Opened::Playing) => None,
        Ok(Opened::Failed(error)) => Some(error),
        // The session went (stopped, or saved again) before it opened.
        _ => Some("the camera was changed or removed".to_owned()),
    };
    if let Some(error) = failed {
        return Err(format!("streams: {error}"));
    }
    let (backlog, frames_rx) = running(|r| {
        let r = r
            .get(&key)
            .filter(|r| r.generation == generation)
            .ok_or("streams: the camera was changed or removed")?;
        let tx = r.frames.as_ref().ok_or("streams: not playing")?;
        let kept = r.gop.lock().unwrap();
        Ok((kept.clone(), tx.subscribe()))
    })
    .map_err(|e: &str| e.to_owned())?;
    Ok((viewing, backlog, frames_rx))
}

/// One viewer of a session, from [`watch`]; dropped, it leaves (go2rtc's `RemoveConsumer` on the
/// websocket's close).
pub(crate) struct Viewing {
    key: Key,
    generation: u64,
}

impl Drop for Viewing {
    fn drop(&mut self) {
        leave(self.key, self.generation);
    }
}

/// A viewer leaves (go2rtc's `RemoveConsumer`); the last one ends the session at once
/// (`stopProducers` → `Producer.stop`, which also ends its reconnecting). A viewer of a session
/// that is already gone (stopped, or its open failed) leaves nothing.
fn leave(key: Key, generation: u64) {
    let id = key.0;
    let ended = running(|r| {
        let Some(session) = r.get_mut(&key).filter(|s| s.generation == generation) else {
            return false;
        };
        session.viewers = session.viewers.saturating_sub(1);
        if session.viewers > 0 {
            return false;
        }
        session.task.abort();
        r.remove(&key);
        !r.keys().any(|k| k.0 == id)
    });
    // The last viewer ended a session: what it said (reconnecting) is no longer how it is. A
    // failed open's reason stays for the camera's pages until the next viewer tries again.
    if ended {
        problems(|p| p.remove(&id));
    } else {
        changed();
    }
}

/// Ends a camera's sessions (saved or removed, owner 2026-11-16); their viewers are closed and
/// open it again themselves (the player's reconnect).
pub fn stop(id: i64) {
    running(|r| {
        r.retain(|k, session| {
            if k.0 == id {
                session.task.abort();
            }
            k.0 != id
        })
    });
    problems(|p| p.remove(&id));
}

/// go2rtc's `Message` as `WriteJSON` writes it: `{"type":…,"value":…}` and a newline
/// (`internal/api/ws/ws.go:38-41`, gorilla's `WriteJSON` encodes with `json.Encoder`).
fn ws_json(kind: &str, value: &str) -> Message {
    let mut text = serde_json::json!({ "type": kind, "value": value }).to_string();
    text.push('\n');
    Message::Text(text.into())
}

/// One message with go2rtc's 5 s write deadline (`ws.go:111-118`); `false` when it failed.
async fn ws_send(socket: &mut axum::extract::ws::WebSocket, msg: Message) -> bool {
    matches!(
        tokio::time::timeout(std::time::Duration::from_secs(5), socket.send(msg)).await,
        Ok(Ok(()))
    )
}

/// A viewer over MSE, as go2rtc's `handlerWSMSE` (`internal/mp4/ws.go:13-43`) with its
/// `mp4.Consumer` (`pkg/mp4/consumer.go`) and `Muxer`: the viewer asks with
/// `{"type":"mse","value":"<its codecs>"}`; the answer is `{"type":"mse","value":<content
/// type>}`, then binary: the init segment, then one fragment per frame from the first key frame.
/// Differences, on the hub's side: go2rtc knows the SPS from the SDP and answers at once; here
/// the answer and the init wait for the first frame's parameters (retina's). A viewer that falls
/// behind loses frames and is not resynced, as go2rtc's full sender drops (`c.start` is set
/// once). No pings (go2rtc's websocket has none). Ours (owner, 2026-11-16): a new viewer first
/// gets the frames since the last key frame (`backlog`), so the picture comes at once instead
/// of at the next key frame; go2rtc's player catches up to live itself (`video-rtc.js:865-909`, `updatePlayback`). When the viewer's codecs have no H.264 the
/// answer is go2rtc's error form; its text ("codecs not matched") without go2rtc's lists.
/// After the viewer's first message the camera's session is joined ([`watch`], go2rtc's
/// `stream.AddConsumer`), which starts it for the first viewer and waits for its open; a failed
/// open is answered `{"type":"error","value":"mse: streams: <error>"}` (`internal/api/ws/ws.go:136-137`,
/// `add_consumer.go` `formatError`). Difference: after an error go2rtc keeps the socket open and
/// reads on; here it closes, so the player tries again after its `RECONNECT_TIMEOUT` (15 s).
pub(crate) async fn serve_mse(
    mut socket: axum::extract::ws::WebSocket,
    camera: store::Camera,
    stream: Stream,
) {
    // The viewer's first message: what it can play.
    let codecs = loop {
        match socket.recv().await {
            Some(Ok(Message::Text(text))) => {
                let msg: serde_json::Value = match serde_json::from_str(&text) {
                    Ok(msg) => msg,
                    Err(_) => return, // go2rtc: ReadJSON fails, the socket closes
                };
                if msg["type"] == "mse" {
                    break msg["value"].as_str().unwrap_or_default().to_owned();
                }
            }
            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
            Some(Ok(_)) => {}
        }
    };
    let (_viewing, backlog, mut frames_rx) = match watch(&camera, stream).await {
        Ok(watching) => watching,
        Err(error) => {
            let _ = ws_send(&mut socket, ws_json("error", &format!("mse: {error}"))).await;
            return;
        }
    };
    if !codecs.is_empty() && !codecs.split(',').any(|c| c.starts_with("avc1.")) {
        let _ = ws_send(
            &mut socket,
            ws_json("error", "mse: streams: codecs not matched"),
        )
        .await;
        return;
    }
    let mut viewer = Viewer {
        muxer: mp4::Muxer::new(),
        ps: None,
        start: false,
    };
    // Ours: the frames since the last key frame first, so the picture comes at once.
    for item in backlog {
        if !viewer.send(&mut socket, &item).await {
            return;
        }
    }
    loop {
        tokio::select! {
            res = frames_rx.recv() => {
                let item = match res {
                    Ok(item) => item,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                };
                if !viewer.send(&mut socket, &item).await {
                    return;
                }
            }
            msg = socket.recv() => {
                match msg {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                    Some(Ok(_)) => {}
                }
            }
        }
    }
}

/// One viewer's muxer, as go2rtc's consumer per viewer.
struct Viewer {
    muxer: mp4::Muxer,
    ps: Option<Vec<u8>>,
    start: bool,
}

impl Viewer {
    /// One frame to the viewer: the answer and the init first, once the parameters are known;
    /// then a fragment per frame from the first key frame. `false` when the socket failed.
    async fn send(&mut self, socket: &mut axum::extract::ws::WebSocket, item: &FrameItem) -> bool {
        let (_, sps, pps) = mp4::decode_config(&item.avcc);
        if self.ps.is_none() {
            if !ws_send(socket, ws_json("mse", &mp4::content_type(sps))).await {
                return false;
            }
            let init = mp4::Muxer::get_init(sps, pps, Some(item.size));
            if !ws_send(socket, Message::Binary(init.into())).await {
                return false;
            }
            self.ps = Some(mp4::join_nalu(&[
                sps.unwrap_or_default(),
                pps.unwrap_or_default(),
            ]));
        }
        let Some(payload) =
            mp4::start_of_access_unit(&item.data, self.ps.as_deref().unwrap_or_default())
        else {
            return true;
        };
        if !self.start {
            if !mp4::is_keyframe(&payload) {
                return true;
            }
            self.start = true;
        }
        let fragment = self.muxer.get_payload(item.rtp_timestamp, &payload);
        ws_send(socket, Message::Binary(fragment.into())).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// go2rtc's `Producer.reconnect` timeouts, retry by retry.
    #[test]
    fn retry_waits_as_go2rtc() {
        let secs: Vec<u64> = (0..22).map(|r| retry_wait(r).as_secs()).collect();
        let mut want = vec![1; 5];
        want.extend([5; 5]);
        want.extend([10; 10]);
        want.extend([60; 2]);
        assert_eq!(secs, want);
    }

    fn camera(id: i64, url: &str) -> store::Camera {
        store::Camera {
            id,
            space_id: 1,
            name: "Bench".to_owned(),
            source: "rtsp".to_owned(),
            url: url.to_owned(),
            username: Some("admin".to_owned()),
            password: Some("s3cret".to_owned()),
            machine_id: None,
            view_role: crate::access::Role::Member,
            created_at: 0,
            fingerprint: None,
            snapshot_at: None,
            sub_url: None,
        }
    }

    /// A camera that cannot be read says why on its pages, until it goes.
    #[tokio::test]
    async fn a_camera_that_cannot_start_says_why() {
        let id = -41;
        assert_eq!(status(id), Status::Off);
        let error = watch(&camera(id, "not an address"), Stream::Main)
            .await
            .err()
            .unwrap();
        assert_eq!(error, "streams: this camera has no stream");
        let Status::Failed(problem) = status(id) else {
            panic!("{:?}", status(id));
        };
        assert!(problem.starts_with("Not an address: "), "{problem}");
        stop(id);
        assert_eq!(status(id), Status::Off);
    }

    /// go2rtc's `AddConsumer`: a failed open is the viewer's error and leaves no session
    /// (`stateNone`), so the next viewer opens the camera again.
    #[tokio::test]
    async fn a_failed_open_is_the_viewers_error_and_the_next_viewer_opens_again() {
        let id = -43;
        let cam = camera(id, "rtsp://127.0.0.1:1/x");
        for _ in 0..2 {
            let error = watch(&cam, Stream::Main).await.err().unwrap();
            assert!(error.starts_with("streams: "), "{error}");
            assert!(running(|r| !r.contains_key(&(id, Stream::Main))));
            assert!(matches!(status(id), Status::Failed(_)));
        }
        stop(id);
    }

    /// Sessions only while someone watches (#138, go2rtc's `AddConsumer`/`RemoveConsumer`): none
    /// before the first viewer, one for all viewers of a stream, the sub stream its own, gone when
    /// the last viewer leaves; a viewer of a session that was stopped leaves the next one alone.
    #[tokio::test]
    async fn a_session_runs_only_while_someone_watches() {
        let id = -45;
        // A camera that takes the connection and never answers: the open stays pending.
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cam = camera(id, &format!("rtsp://{}/main", silent.local_addr().unwrap()));
        cam.sub_url = Some(format!("rtsp://{}/sub", silent.local_addr().unwrap()));
        let viewers = |s| running(|r| r.get(&(id, s)).map(|r| r.viewers));
        assert_eq!(viewers(Stream::Main), None);

        let a = tokio::spawn({
            let cam = cam.clone();
            async move { watch(&cam, Stream::Main).await.map(|_| ()) }
        });
        let b = tokio::spawn({
            let cam = cam.clone();
            async move { watch(&cam, Stream::Main).await.map(|_| ()) }
        });
        let c = tokio::spawn({
            let cam = cam.clone();
            async move { watch(&cam, Stream::Sub).await.map(|_| ()) }
        });
        for _ in 0..100 {
            if viewers(Stream::Main) == Some(2) && viewers(Stream::Sub) == Some(1) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(
            (viewers(Stream::Main), viewers(Stream::Sub)),
            (Some(2), Some(1))
        );
        assert_eq!(status(id), Status::Connecting);

        // The viewers go (their websockets close): the sessions with them.
        a.abort();
        let _ = a.await;
        assert_eq!(viewers(Stream::Main), Some(1));
        b.abort();
        let _ = b.await;
        assert_eq!(viewers(Stream::Main), None);
        assert_eq!(viewers(Stream::Sub), Some(1));

        // Saved: the session ends; its viewer, gone later, does not touch a new session.
        stop(id);
        assert_eq!(viewers(Stream::Sub), None);
        let d = tokio::spawn({
            let cam = cam.clone();
            async move { watch(&cam, Stream::Sub).await.map(|_| ()) }
        });
        for _ in 0..100 {
            if viewers(Stream::Sub) == Some(1) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        c.abort();
        let _ = c.await;
        assert_eq!(viewers(Stream::Sub), Some(1));
        d.abort();
        let _ = d.await;
        assert_eq!(viewers(Stream::Sub), None);
        assert_eq!(status(id), Status::Off);
    }

    /// On a real camera (#139): `MC_CAMERA=rtsp://… MC_CAMERA_SUB=rtsp://… MC_CAMERA_USER=…
    /// MC_CAMERA_PASSWORD=… cargo test -p maker-connect-hub --features cameras --lib
    /// on_a_real_camera -- --ignored --nocapture`. Two viewers of the main stream share one session,
    /// the sub stream one of its own; each gets frames; the last viewer gone ends them.
    #[tokio::test]
    #[ignore = "needs a camera: MC_CAMERA"]
    async fn on_a_real_camera() {
        let env = |k| std::env::var(k).ok();
        let mut cam = camera(-47, &env("MC_CAMERA").expect("MC_CAMERA"));
        cam.sub_url = env("MC_CAMERA_SUB");
        cam.username = env("MC_CAMERA_USER");
        cam.password = env("MC_CAMERA_PASSWORD");
        let viewers = |s| running(|r| r.get(&(cam.id, s)).map(|r| r.viewers));
        let frames = async |rx: &mut tokio::sync::broadcast::Receiver<FrameItem>| {
            let mut n = 0;
            let mut size = (0, 0);
            let until = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
            while let Ok(Ok(item)) = tokio::time::timeout_at(until, rx.recv()).await {
                n += 1;
                size = item.size;
            }
            (n, size)
        };
        let t = std::time::Instant::now();
        let (a, backlog, mut rx_a) = watch(&cam, Stream::Main).await.unwrap();
        println!("main open in {:?}, backlog {}", t.elapsed(), backlog.len());
        let (b, _, _) = watch(&cam, Stream::Main).await.unwrap();
        assert_eq!(viewers(Stream::Main), Some(2));
        let (c, _, mut rx_c) = watch(&cam, Stream::Sub).await.unwrap();
        let (main, sub) = (frames(&mut rx_a).await, frames(&mut rx_c).await);
        println!("main {main:?} frames, sub {sub:?} frames in 3 s");
        assert!(main.0 > 0 && sub.0 > 0);
        drop((a, b));
        assert_eq!(viewers(Stream::Main), None);
        drop(c);
        assert_eq!(status(cam.id), Status::Off);
    }

    /// The password never shows in an error a page shows.
    #[test]
    fn a_shown_error_has_no_password() {
        let source = Source {
            url: "rtsp://192.0.2.1/stream".parse().unwrap(),
            username: Some("admin".to_owned()),
            password: Some("s3cret".to_owned()),
        };
        assert_eq!(
            shown_error(&"401 for admin:s3cret", &source),
            "401 for admin:…"
        );
    }

    /// `resolved`: another address unchanged; an onvif address resolved through a stand-in camera
    /// (the ONVIF fixtures' answers), the credentials taken from the address or else the form, and
    /// split off the RTSP address again.
    #[tokio::test]
    async fn resolved_addresses() {
        let source = |url: &str, user: Option<&str>, pass: Option<&str>| Source {
            url: url.parse().unwrap(),
            username: user.map(str::to_owned),
            password: pass.map(str::to_owned),
        };
        let rtsp = "rtsp://192.168.1.123:554/cam?channel=1&subtype=1";

        let r = resolved(&source("rtsp://a:b@10.0.0.9/x", Some("u"), Some("p")))
            .await
            .unwrap();
        assert_eq!(
            (r.url.as_str(), r.username.as_deref(), r.password.as_deref()),
            ("rtsp://a:b@10.0.0.9/x", Some("u"), Some("p"))
        );

        // User in the address: sent to the camera, and the RTSP credentials (go2rtc copies the
        // address's user into an answer without one, `client.go:85-87`).
        let (host, rx) = onvif::tests::camera();
        let r = resolved(&source(
            &format!("onvif://admin:s3cret@{host}"),
            Some("form"),
            Some("f"),
        ))
        .await
        .unwrap();
        assert_eq!(
            (r.url.as_str(), r.username.as_deref(), r.password.as_deref()),
            (rtsp, Some("admin"), Some("s3cret"))
        );
        assert!(
            rx.recv()
                .unwrap()
                .contains("<wsse:Username>admin</wsse:Username>")
        );

        // No user in the address: the form's, a character that needs encoding included.
        let (host, rx) = onvif::tests::camera();
        let r = resolved(&source(
            &format!("onvif://{host}"),
            Some("form"),
            Some("p@ss:w/rd"),
        ))
        .await
        .unwrap();
        assert_eq!(
            (r.url.as_str(), r.username.as_deref(), r.password.as_deref()),
            (rtsp, Some("form"), Some("p@ss:w/rd"))
        );
        assert!(
            rx.recv()
                .unwrap()
                .contains("<wsse:Username>form</wsse:Username>")
        );

        // No user anywhere: no UsernameToken, no credentials.
        let (host, rx) = onvif::tests::camera();
        let r = resolved(&source(&format!("onvif://{host}"), None, None))
            .await
            .unwrap();
        assert_eq!((r.url.as_str(), r.username, r.password), (rtsp, None, None));
        assert!(!rx.recv().unwrap().contains("UsernameToken"));

        // No camera: an error, not a panic.
        let dead = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        assert!(
            resolved(&source(&format!("onvif://{dead}"), None, None))
                .await
                .is_err()
        );
    }
}
