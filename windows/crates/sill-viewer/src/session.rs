use crate::{
    hosts::{Endpoint, HostStore, SavedHost},
    input::Step,
    video::{Decoder, Parameters, Recovery},
};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use sill_core::{
    identity::Identity,
    link::{Link, TlsLink},
    payloads::{CursorShape, Hello, StreamSource, Viewport},
    wire::{self, Message, kind},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{mpsc, oneshot},
};

#[derive(Debug)]
pub struct PairingNeeded;
impl std::fmt::Display for PairingNeeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("This device needs its pairing code the first time.")
    }
}
impl std::error::Error for PairingNeeded {}
/// The host ended the session with a goodbye (kind 22) other than a revoked pairing.
#[derive(Debug)]
pub struct HostGoodbye {
    pub reason: String,
    pub message: String,
    pub reconnect: bool,
}
impl std::fmt::Display for HostGoodbye {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "host goodbye: {} {}", self.reason, self.message)
    }
}
impl std::error::Error for HostGoodbye {}
/// The host answered, but the source this session asked for is gone (a
/// streamed window closed while the connection was down). Dialing again
/// cannot fix it.
#[derive(Debug)]
pub struct SourceUnavailable(pub String);
impl std::fmt::Display for SourceUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for SourceUnavailable {}
pub fn goodbye(reason: &str, message: &str) -> anyhow::Error {
    goodbye_from(reason, message, false)
}
fn goodbye_from(reason: &str, message: &str, reconnect: bool) -> anyhow::Error {
    if matches!(reason, "removed" | "pairing" | "unpaired") {
        PairingNeeded.into()
    } else {
        HostGoodbye {
            reason: reason.into(),
            message: message.into(),
            reconnect,
        }
        .into()
    }
}
/// How a session's result reads to the reconnect policy.
pub fn ending(result: &Result<()>) -> crate::reconnect::Ending {
    use crate::reconnect::Ending;
    match result {
        Ok(()) => Ending::Deliberate,
        Err(e) if e.is::<PairingNeeded>() => Ending::Goodbye {
            reason: "removed".into(),
            message: None,
            reconnect: false,
        },
        Err(e) if e.is::<SourceUnavailable>() => Ending::SourceGone,
        Err(e) => match e.downcast_ref::<HostGoodbye>() {
            Some(g) => Ending::Goodbye {
                reason: g.reason.clone(),
                message: (!g.message.is_empty()).then(|| g.message.clone()),
                reconnect: g.reconnect,
            },
            None => Ending::Dropped,
        },
    }
}
pub struct Options {
    pub frames: u64,
    pub fps: u32,
    pub width: f64,
    pub height: f64,
    pub scale: Option<f64>,
    pub source: String,
    pub png: Option<PathBuf>,
    pub script: Vec<Step>,
    /// Already received during the address-sheet handshake; replay before socket reads.
    pub initial_messages: Vec<Message>,
    /// Headless: these files go to the host once it takes them, and the run waits for the transfer's end.
    pub send_files: Vec<PathBuf>,
    /// Headless: Get Files once the host gives them (its Open dialog answers), waiting for the end.
    pub get_files: bool,
    /// Headless: record the stream (`--record-at`), waiting for its end.
    pub record: Option<crate::recording::Headless>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            frames: 120,
            fps: 60,
            width: 1280.,
            height: 720.,
            scale: Some(1.),
            source: "desktop".into(),
            png: None,
            script: vec![],
            initial_messages: vec![],
            send_files: vec![],
            get_files: false,
            record: None,
        }
    }
}
#[derive(Debug, Default, Serialize)]
pub struct Timings {
    pub connect_tls_ms: f64,
    pub hello_first_frame_ms: Option<f64>,
    pub first_keyframe_ms: Option<f64>,
    pub decode_ms_p50: f64,
    pub decode_ms_p95: f64,
    pub decode_ms_max: f64,
    pub frames_received: u64,
    pub frames_decoded: u64,
    pub frames_dropped: u64,
    pub achieved_fps: f64,
    pub decoder: String,
    pub adapter: String,
}
fn percentile(v: &mut [f64], q: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    if v.is_empty() {
        0.
    } else {
        v[((v.len() - 1) as f64 * q).ceil() as usize]
    }
}
fn sample(v: &mut Vec<i32>) -> (i32, i32) {
    v.sort_unstable();
    let pair = if v.is_empty() {
        (-1, -1)
    } else {
        (v[v.len() / 2], *v.last().unwrap())
    };
    v.clear();
    pair
}
fn source(catalog: &serde_json::Value, wanted: &str) -> Result<StreamSource> {
    if wanted == "desktop" {
        return Ok(StreamSource::Desktop {});
    }
    let title = wanted
        .strip_prefix("window:")
        .filter(|s| !s.is_empty())
        .context("source must be desktop or window:<title substring>")?
        .to_lowercase();
    let windows = catalog["windows"]
        .as_array()
        .context("catalog has no windows")?;
    let w = windows
        .iter()
        .find(|w| {
            w["title"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .contains(&title)
        })
        .context("no window matches requested title")?;
    Ok(StreamSource::Window {
        id: u32::try_from(w["id"].as_u64().context("invalid window id")?)?,
    })
}
/// Reset the silence deadline after EVERY successful read, including partial payloads.
async fn read_live(
    r: &mut (impl AsyncRead + Unpin),
    buf: &mut [u8],
    rtt: &AtomicU64,
) -> Result<()> {
    let mut off = 0;
    while off < buf.len() {
        let end = (off + 256 * 1024).min(buf.len());
        let n = tokio::time::timeout(
            Duration::from_millis(6000.max(4 * rtt.load(Ordering::Relaxed))),
            r.read(&mut buf[off..end]),
        )
        .await
        .context("connection silent")??;
        ensure!(n != 0, "host closed connection");
        off += n;
    }
    Ok(())
}
async fn read_message(r: &mut (impl AsyncRead + Unpin), rtt: &AtomicU64) -> Result<Message> {
    let mut h = [0; wire::HEADER_LEN];
    read_live(r, &mut h, rtt).await?;
    let n = u32::from_be_bytes(h[10..14].try_into()?) as usize;
    let cap = match h[0] {
        kind::FRAME => 32 << 20,
        kind::CLIPBOARD => crate::clipboard::MAX_HOST_PAYLOAD,
        _ => 4 << 20,
    };
    ensure!(n <= cap, "host payload exceeds cap");
    let mut payload = vec![0; n];
    read_live(r, &mut payload, rtt).await?;
    Ok(Message {
        video: None,
        kind: h[0],
        timestamp: f64::from_be_bytes(h[1..9].try_into()?),
        keyframe: h[9] == 1,
        payload,
    })
}
struct Tasks(Vec<tokio::task::JoinHandle<Result<()>>>);
impl Drop for Tasks {
    fn drop(&mut self) {
        for t in &self.0 {
            t.abort();
        }
    }
}
struct Outgoing {
    message: Message,
    written: Option<oneshot::Sender<std::result::Result<(), String>>>,
}
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// The time one message may take on the socket: 5 s, and a clipboard image's bytes at 2 Mbit/s on top (the host's rule).
fn write_timeout(len: usize) -> Duration {
    WRITE_TIMEOUT + Duration::from_secs_f64(len as f64 / 250_000.)
}
async fn enqueue(tx: &mpsc::Sender<Outgoing>, outgoing: Outgoing) -> Result<()> {
    // A kind 32 with an image is up to 12 MiB, as the host reads it from a device that subscribed for images.
    let cap = if outgoing.message.kind == kind::CLIPBOARD { crate::clipboard::MAX_HOST_PAYLOAD } else { wire::CLIENT_CAP };
    ensure!(outgoing.message.payload.len() <= cap, "client payload exceeds cap");
    tokio::time::timeout(WRITE_TIMEOUT, tx.send(outgoing))
        .await
        .context("session writer queue stalled for 5 s")?
        .context("session writer stopped")
}
async fn send(tx: &mpsc::Sender<Outgoing>, message: Message) -> Result<()> {
    enqueue(
        tx,
        Outgoing {
            message,
            written: None,
        },
    )
    .await
}
async fn select_source(tx: &mpsc::Sender<Outgoing>, selected: StreamSource) -> Result<()> {
    let (written, done) = oneshot::channel();
    enqueue(
        tx,
        Outgoing {
            message: Message::json(kind::SELECT_SOURCE, &selected)?,
            written: Some(written),
        },
    )
    .await
    .context("could not queue source selection")?;
    tokio::time::timeout(WRITE_TIMEOUT, done)
        .await
        .context("source selection was not written within 5 s")?
        .context("session writer stopped before writing source selection")?
        .map_err(|reason| anyhow::anyhow!("source selection write failed: {reason}"))?;
    tracing::info!(?selected, "source selection written");
    Ok(())
}

/// Wait for the host's first video after a confirmed selection write. Re-sending
/// the selection can restart virtual-display creation and window movement on macOS.
struct StartupSelection {
    selected: StreamSource,
    began: Instant,
    video_received: bool,
}
impl StartupSelection {
    fn new(selected: StreamSource) -> Self {
        Self {
            selected,
            began: Instant::now(),
            video_received: matches!(selected, StreamSource::None {}),
        }
    }
    fn check_deadline(&self, elapsed: Duration) -> Result<()> {
        ensure!(
            self.video_received || elapsed < Duration::from_secs(15),
            "source selection {:?} produced no video within 15 s",
            self.selected
        );
        Ok(())
    }
}

/// Try saved routes 1s apart, immediately advancing on failure, with a 20s overall cap.
pub async fn connect(
    id: &Identity,
    endpoints: &[Endpoint],
    pin: [u8; 32],
) -> Result<(TlsLink<tokio::net::TcpStream>, Endpoint)> {
    ensure!(!endpoints.is_empty(), "no saved endpoints");
    let mut pending = tokio::task::JoinSet::new();
    let config = Arc::new(sill_core::tls::client_config(id, pin, "sill/1")?);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut next = 0;
    let mut start = tokio::time::Instant::now();
    let mut last = None;
    loop {
        if next < endpoints.len() && tokio::time::Instant::now() >= start {
            let e = endpoints[next].clone();
            next += 1;
            let config = config.clone();
            pending.spawn(async move {
                crate::pair::dial_config(config, &e, "sill/1")
                    .await
                    .map(|l| (l, e))
            });
            start = tokio::time::Instant::now() + Duration::from_secs(1);
        }
        tokio::select! {
            result=pending.join_next(),if !pending.is_empty()=>{match result.unwrap()? {Ok(v)=>return Ok(v),Err(e)=>{last=Some(e);if next==endpoints.len() && pending.is_empty(){return Err(last.unwrap());}start=tokio::time::Instant::now();}}},
            _=tokio::time::sleep_until(start),if next<endpoints.len()=>{},
            _=tokio::time::sleep_until(deadline)=>return Err(last.unwrap_or_else(||anyhow::anyhow!("all endpoints timed out")))
        }
    }
}
/// UI commands use the existing ordered writer; hook callbacks only enqueue work.
pub enum Command {
    Input(sill_core::payloads::InputEvent),
    /// Kind 45: one phase of a Windows Ink pen's stroke (`crate::pen`).
    Pen(sill_core::payloads::PenInput),
    Viewport(Viewport),
    Source(StreamSource),
    KeyMode(crate::keymap::KeyMode),
    /// Kind 47: the Desktop moves to the host's next display.
    NextDisplay,
    /// Kind 32 as given; with a receipt, a 16-byte ping follows it, whose pong says the host
    /// has read the copy.
    Clipboard(Vec<u8>, Option<[u8; crate::clipboard::RECEIPT_LEN]>),
    /// This host's Mute, kept in the saved host.
    Mute(bool),
    /// Asks the host to turn its Send Audio on (kind 17).
    SendAudio,
    /// Kind 7: open an installed app by its bundle ID; the host shows its window.
    Launch(String),
    /// Kind 17: one stream setting, as `stream_settings::Ledger::pick` made it.
    ChangeSettings(serde_json::Value),
    /// Kind 27 (fetch a host menu) or 25 (press a host menu item), as `host_menus` made it.
    Menu(u8, serde_json::Value),
    /// Kind 66: a password for the Mac. Sent only once this connection has heard a kind 65;
    /// its text is zeroed once it has gone.
    SecretText(sill_core::payloads::SecretText),
    PromptAction(sill_core::payloads::PromptAction),
    /// Send Files: the picker's or a drop's paths.
    SendFiles(Vec<PathBuf>),
    /// Get Files: the host shows its Open dialog.
    GetFiles,
    /// The files chip's Cancel, Save or Decline.
    Files(crate::transfer::Button),
    /// Start Recording, Stop, Cancel, or an ending the window saw (this PC going to sleep).
    Record(crate::recording::Control),
    Redraw,
    RecreateDevice,
    Disconnect,
}
#[derive(Debug, Serialize)]
pub struct LiveStats {
    pub rtt_ms: i32,
    pub decode_ms_p50: f64,
    pub decode_ms_p95: f64,
    pub decoder: String,
    pub host_os: crate::keymap::HostOs,
    pub key_map: crate::keymap::KeyMode,
    /// Actual Hello payload, recorded to verify the host receives literal usages.
    pub hello: serde_json::Value,
    pub last_key_event: Option<serde_json::Value>,
    pub decoder_resets: u64,
    pub keyframe_requests: u64,
}
pub enum Event {
    Catalog(serde_json::Value),
    Host(SavedHost),
    Cursor(CursorShape),
    Stats(LiveStats),
    /// Kind 16's word on the host's sound.
    Sound(crate::sound::HostSound),
    /// A host's kind 32.
    Clipboard(Vec<u8>),
    /// The pong of a clipboard receipt.
    Receipt([u8; crate::clipboard::RECEIPT_LEN]),
    /// Kind 3: a window's thumbnail, JPEG.
    Thumbnail(u32, Vec<u8>),
    /// Kind 4: an app's icon, PNG.
    AppIcon(String, Vec<u8>),
    /// Kind 5: the apps the host can open.
    Apps(Vec<crate::source_picker::App>),
    /// Kind 16, whole, for the stream settings panel.
    Settings(serde_json::Value),
    /// What the Files menu items and the chip show, at each change.
    Files(crate::transfer::State),
    /// Kind 24: the host's menus, a top level or an answer.
    Menu(serde_json::Value),
    /// Kind 64: what has the keyboard on the host.
    TextFocus(sill_core::payloads::TextFocus),
    /// Kind 65: a password sheet on the Mac, or the answer to a kind 66.
    SystemPrompt(sill_core::payloads::SystemPrompt),
    /// The recording's count or light, at each change and once a second.
    Recording(crate::recording::Shown),
    /// A recording ended (or couldn't start): its note and its movies.
    Recorded(crate::recording::Outcome),
}
pub trait Observer {
    fn event(&mut self, event: Event) -> Result<()>;
}
pub struct Interactive<'a> {
    pub commands: mpsc::UnboundedReceiver<Command>,
    pub observer: &'a mut dyn Observer,
    /// The sound's own thread: kind 43 goes there from the reader, never behind a frame's decode.
    pub sound: Option<std::sync::mpsc::SyncSender<Vec<u8>>>,
}
pub async fn run<T>(
    link: TlsLink<T>,
    host: &mut SavedHost,
    store: Option<&HostStore>,
    options: Options,
    decoder: &mut impl Decoder,
    connect_tls_ms: f64,
) -> Result<Timings>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    run_inner(link, host, store, options, decoder, connect_tls_ms, None).await
}
/// Runs until disconnect, preserving the headless startup, liveness and recovery behavior.
pub async fn run_interactive<T>(
    link: TlsLink<T>,
    host: &mut SavedHost,
    store: Option<&HostStore>,
    options: Options,
    decoder: &mut impl Decoder,
    interactive: Interactive<'_>,
) -> Result<Timings>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    run_inner(link, host, store, options, decoder, 0., Some(interactive)).await
}
#[allow(clippy::too_many_arguments)]
async fn run_inner<T>(
    link: TlsLink<T>,
    host: &mut SavedHost,
    store: Option<&HostStore>,
    options: Options,
    decoder: &mut impl Decoder,
    connect_tls_ms: f64,
    mut interactive: Option<Interactive<'_>>,
) -> Result<Timings>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    ensure!(
        link.alpn() == "sill/1" && link.peer_key() == host.pin()?,
        "session authentication mismatch"
    );
    ensure!(
        options.frames > 0 && matches!(options.fps, 60 | 120),
        "frames must be positive; fps must be 60 or 120"
    );
    let mut viewport = Viewport {
        width: options.width,
        height: options.height,
        scale: options.scale,
        fps: Some(options.fps),
        local_cursor: Some(true),
    };
    ensure!(viewport.valid(), "invalid viewport");
    let (mut reader, mut writer) = link.into_split();
    let (tx, mut out) = mpsc::channel::<Outgoing>(128);
    let (incoming, mut rx) = mpsc::channel::<Result<Message>>(32);
    let gap = Arc::new(AtomicBool::new(false));
    let received = Arc::new(AtomicU64::new(0));
    let rtt = Arc::new(AtomicU64::new(0));
    let mut tasks = Tasks(vec![]);
    let errors = incoming.clone();
    tasks.0.push(tokio::spawn(async move {
        while let Some(m) = out.recv().await {
            let allowed = write_timeout(m.message.payload.len());
            let result = tokio::time::timeout(allowed, m.message.write(&mut writer))
                .await
                .context("socket write stalled")
                .and_then(|r| r);
            if let Err(e) = result {
                if let Some(written) = m.written {
                    let _ = written.send(Err(format!("{e:#}")));
                }
                let _ = errors.send(Err(anyhow::anyhow!("write failed: {e}"))).await;
                return Err(e);
            }
            if let Some(written) = m.written {
                let _ = written.send(Ok(()));
            }
        }
        writer.shutdown().await?;
        Ok(())
    }));
    let preflight = !options.initial_messages.is_empty();
    let initial_messages = options.initial_messages;
    let (g, n, r) = (gap.clone(), received.clone(), rtt.clone());
    let sound = interactive.as_ref().and_then(|ui| ui.sound.clone());
    // While a recording takes the sound, kind 43 also goes to the loop, whatever Mute says.
    let record_sound = Arc::new(AtomicBool::new(false));
    let rs = record_sound.clone();
    // Its own queue, so the sound never takes the frames' places in `incoming`.
    let (sound_in, mut recorded_sound) = mpsc::channel::<Message>(256);
    tasks.0.push(tokio::spawn(async move {
        for message in initial_messages {
            if incoming.send(Ok(message)).await.is_err() {
                return Ok(());
            }
        }
        loop {
            match read_message(&mut reader, &r).await {
                Ok(m) => {
                    if m.kind == kind::AUDIO {
                        // A full queue drops sound rather than holding the picture back.
                        if rs.load(Ordering::Relaxed) {
                            let _ = sound_in.try_send(m.clone());
                        }
                        if let Some(s) = &sound {
                            let _ = s.try_send(m.payload);
                        }
                    } else if m.kind == kind::FRAME {
                        n.fetch_add(1, Ordering::Relaxed);
                        match incoming.try_send(Ok(m)) {
                            Ok(()) => {}
                            Err(mpsc::error::TrySendError::Full(_)) => {
                                g.store(true, Ordering::Relaxed);
                            }
                            Err(_) => break,
                        }
                    } else if incoming.send(Ok(m)).await.is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = incoming.send(Err(e)).await;
                    break;
                }
            }
        }
        Ok(())
    }));
    // Preflight's Hello (prepare) already went, offering sound for the stream window it hands to.
    let plays = preflight
        || interactive.as_ref().is_some_and(|ui| ui.sound.is_some())
        || options.record.is_some_and(|r| r.sound);
    let hello_message = Message::json(kind::HELLO, &hello(plays))?;
    let hello_payload: serde_json::Value = serde_json::from_slice(&hello_message.payload)?;
    if !preflight {
        send(&tx, hello_message).await?;
    }
    let began = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let mut second = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(1),
        Duration::from_secs(1),
    );
    let mut ready = false;
    let mut selection: Option<StartupSelection> = None;
    let mut streaming = false;
    let mut params: Option<Parameters> = None;
    let mut need_key = true;
    let mut recovery = Recovery::default();
    let mut times = Timings {
        connect_tls_ms,
        ..Default::default()
    };
    let mut decode_ms = vec![];
    let mut ages = vec![];
    let mut rtts = vec![];
    let mut second_frames = 0;
    let mut script = options.script.into_iter();
    let mut script_started = false;
    let mut script_at = Instant::now();
    let mut xy = [0.5, 0.5];
    let mut first_decoded = None;
    let mut last_decoded_at = Instant::now();
    let mut last_key_event = None;
    let mut decoder_resets = 0;
    let mut keyframe_requests = 0;
    let mut settings_token: u64 = 1 << 20;
    // A host takes kind 66 only once it has sent a kind 65 on this connection.
    let mut heard_prompt = false;
    let mut transfers = crate::transfer::Transfers::new(crate::transfer::downloads());
    transfers.host_name(&host.name);
    let mut files_shown: Option<crate::transfer::State> = None;
    let mut headless_send = options.send_files;
    let mut headless_get = options.get_files;
    let mut ready_at: Option<f64> = None;
    let mut recorder: Option<crate::recording::Recorder> = None;
    let mut recording_shown = crate::recording::Shown::IDLE;
    let mut headless_record = options.record;
    // The loop's every way out, an error's included, comes back here so the recording is closed.
    let looped: Result<()> = async { loop {
        let elapsed = began.elapsed().as_secs_f64();
        if !ready && elapsed > 10. {
            bail!("no window list in 10 s");
        }
        if interactive.is_none() && times.frames_decoded >= options.frames && !script_started {
            if let Some(path) = &options.png {
                decoder.rgba()?.save(path)?;
            }
            script_started = true;
        }
        if script_started && Instant::now() >= script_at {
            if let Some(step) = script.next() {
                match &step {
                    Step::Wait { wait_ms } => {
                        script_at = Instant::now() + Duration::from_millis(*wait_ms);
                    }
                    Step::Png { png } => decoder.rgba()?.save(std::path::Path::new(png))?,
                    Step::Message { message, payload } => {
                        send(&tx, Message::json(*message, payload)?).await?;
                    }
                    _ => {
                        for e in step.events(&mut xy, host.os, host.key_mode)? {
                            send(&tx, crate::input::message(&e)?).await?;
                        }
                    }
                }
                // Yield to the receiver between script steps, even without an explicit wait.
                tokio::task::yield_now().await;
            } else if !(transfers.busy() || !headless_send.is_empty() || headless_get || headless_record.is_some() || recorder.is_some()) {
                break;
            }
        }
        tokio::select! {
            command=async { interactive.as_mut().expect("guarded interactive").commands.recv().await }, if interactive.is_some()=>{
                match command {
                    None | Some(Command::Disconnect)=>break,
                    Some(Command::RecreateDevice)=>if let Err(e)=decoder.recreate_device() {
                        if e.is::<crate::video::FatalPresentation>() {return Err(e);}
                        need_key=true;decoder.reset();decoder_resets+=1;recovery.interrupted(elapsed);
                    },
                    Some(Command::Redraw)=>if let Err(e)=decoder.redraw() {
                        if e.is::<crate::video::FatalPresentation>() {return Err(e);}
                        need_key=true;decoder.reset();decoder_resets+=1;recovery.interrupted(elapsed);
                    },
                    Some(Command::Input(e))=>{
                        if ready {
                            let msg=crate::input::message(&e)?;
                            if matches!(e,sill_core::payloads::InputEvent::Key{..}) {last_key_event=Some(serde_json::from_slice(&msg.payload)?);}
                            send(&tx,msg).await?;
                        }
                    },
                    Some(Command::Pen(p))=>if ready {send(&tx,Message::json(kind::PEN,&p)?).await?;},
                    Some(Command::Viewport(v))=>{ensure!(v.valid(),"invalid viewport");viewport=v;if ready {send(&tx,Message::json(kind::VIEWPORT,&viewport)?).await?;}},
                    Some(Command::Source(s))=>{
                        if ready {select_source(&tx,s).await?;}
                        // An established static stream may send no new frame for
                        // a repeated pick. Startup monitoring ends at its first video.
                        if times.hello_first_frame_ms.is_none(){selection=Some(StartupSelection::new(s));}
                    },
                    Some(Command::NextDisplay)=>if ready {send(&tx,Message::new(kind::NEXT_DISPLAY,vec![])).await?;},
                    Some(Command::Launch(bundle))=>if ready {send(&tx,Message::json(kind::LAUNCH_APP,&serde_json::json!({"bundleID":bundle}))?).await?;},
                    Some(Command::ChangeSettings(change))=>if ready {send(&tx,Message::json(kind::CHANGE_SETTINGS,&change)?).await?;},
                    Some(Command::KeyMode(mode))=>{host.key_mode=mode;if let Some(s)=store {s.upsert(host.clone())?;}},
                    Some(Command::Mute(muted))=>{host.muted=muted;if let Some(s)=store {s.upsert(host.clone())?;}},
                    Some(Command::Clipboard(payload,receipt))=>if ready {
                        send(&tx,Message::new(kind::CLIPBOARD,payload)).await?;
                        if let Some(r)=receipt {send(&tx,Message::new(kind::PING,r.to_vec())).await?;}
                    },
                    Some(Command::PromptAction(action))=>if ready && heard_prompt {
                        send(&tx,Message::json(kind::PROMPT_ACTION,&action)?).await?;
                    },
                    Some(Command::SecretText(mut secret))=>{
                        if ready && heard_prompt {send(&tx,Message::json(kind::SECRET_TEXT,&secret)?).await?;}
                        else {tracing::info!("password held: this host has sent no kind 65");}
                        zeroize::Zeroize::zeroize(&mut secret.text);
                    },
                    Some(Command::Menu(k,payload))=>if ready && (k==kind::FETCH_MENU || k==kind::PRESS_MENU_ITEM) {send(&tx,Message::json(k,&payload)?).await?;},
                    Some(Command::SendFiles(paths))=>if ready {transfers.send(paths,elapsed);},
                    Some(Command::GetFiles)=>if ready {transfers.get(elapsed);},
                    Some(Command::Files(button))=>match button {
                        crate::transfer::Button::Cancel=>transfers.cancel(elapsed),
                        crate::transfer::Button::Save=>transfers.accept(elapsed),
                        crate::transfer::Button::Decline=>transfers.decline(),
                        crate::transfer::Button::ShowInFolder=>{},
                    },
                    Some(Command::Record(crate::recording::Control::Start{sound}))=>if ready && recorder.is_none() {
                        match crate::recording::Recorder::start(&host.name,sound,params.clone()) {
                            Ok(r)=>{record_sound.store(sound,Ordering::Relaxed);recorder=Some(r);},
                            Err(note)=>recorded(&mut interactive,crate::recording::Outcome{note:Some(note),movies:vec![]})?,
                        }
                    },
                    Some(Command::Record(crate::recording::Control::End(ending)))=>end_recording(&mut recorder,ending,&record_sound,&mut interactive)?,
                    Some(Command::SendAudio)=>if ready {
                        settings_token+=1;
                        send(&tx,Message::json(kind::CHANGE_SETTINGS,&serde_json::json!({"token":settings_token,"sendAudio":true}))?).await?;
                    },
                }
            },
            Some(m)=recorded_sound.recv()=>if let Some(r)=recorder.as_mut(){r.audio(&m.payload,m.timestamp);},
            m=rx.recv()=>{
                let m=m.context("session reader stopped")??;
                match m.kind {
                    kind::WINDOW_LIST=>{
                        let catalog:serde_json::Value=serde_json::from_slice(&m.payload)?;
                        if !ready {
                            let selected=selection.as_ref().map(|s|Ok(s.selected)).unwrap_or_else(||source(&catalog,&options.source))
                                .map_err(|e|anyhow::Error::new(SourceUnavailable(format!("could not select requested source {:?}: {e:#}",options.source))))?;
                            tracing::info!(requested = %options.source, ?selected, "selecting source from catalog");
                            send(&tx,Message::json(kind::FETCH_MENU,&serde_json::json!({"token":1}))?).await?;
                            send(&tx,Message::json(kind::VIEWPORT,&viewport)?).await?;
                            select_source(&tx,selected).await?;
                            selection=Some(StartupSelection::new(selected));
                            ready=true;streaming=true;host.last_connected=Some(wire::now());if let Some(s)=store{s.upsert(host.clone())?;}
                        }
                        transfers.catalog(&catalog);ready_at.get_or_insert(elapsed);
                        if let Some(ui)=interactive.as_mut(){ui.observer.event(Event::Catalog(catalog))?;}
                    },
                    kind::PARAMETER_SETS=>if let Ok(p)=Parameters::parse(&m.payload) && params.as_ref()!=Some(&p) {
                        if let Some(r)=recorder.as_mut(){r.parameters(&p);}
                        decoder.configure(&p)?;params=Some(p);need_key=true;
                    },
                    kind::FRAME=>{
                        if let Some(s)=selection.as_mut(){s.video_received=true;}
                        // A frame the reader dropped breaks the chain, the recording's too.
                        let gapped=gap.swap(false,Ordering::Relaxed);
                        // Every frame goes to a recording, whatever the decoder makes of it.
                        if let Some(r)=recorder.as_mut() {
                            let lost=gapped && r.gap().keyframe;
                            if r.frame(&m.payload,m.timestamp,m.keyframe).keyframe || lost {
                                send(&tx,Message::new(kind::KEYFRAME_REQUEST,vec![])).await?;keyframe_requests+=1;
                            }
                        }
                        second_frames+=1;ages.push(((wire::now()-m.timestamp)*1000.).max(0.) as i32);
                        times.hello_first_frame_ms.get_or_insert(elapsed*1000.);
                        if m.keyframe {times.first_keyframe_ms.get_or_insert(elapsed*1000.);}
                        // Hosts emit nothing on static screens. Only actual queue loss
                        // or decode failure invalidates the reference chain over TCP.
                        if gapped {need_key=true;decoder.reset();decoder_resets+=1;recovery.interrupted(elapsed);}
                        if need_key && !m.keyframe {continue;}
                        let Some(p)=&params else {continue;};
                        let start=Instant::now();let result=p.frame(&m.payload).and_then(|mut bytes|{if need_key {let mut all=p.annex_b();all.append(&mut bytes);bytes=all;}decoder.decode(&bytes,m.timestamp)});
                        match result {Ok(n)=>{decode_ms.push(start.elapsed().as_secs_f64()*1000.);times.frames_decoded+=n as u64;if n>0{first_decoded.get_or_insert_with(Instant::now);last_decoded_at=Instant::now();if m.keyframe{need_key=false;recovery.picture_back(elapsed);}}},Err(e)=>{if e.is::<crate::video::FatalPresentation>() {return Err(e);}need_key=true;decoder.reset();decoder_resets+=1;recovery.interrupted(elapsed);}}
                    },
                    kind::HOST_SETTINGS=>{if let Ok(v)=serde_json::from_slice::<serde_json::Value>(&m.payload){host.os=crate::keymap::HostOs::from_wire(v["os"].as_str());host.platform=v["os"].as_str().map(str::to_owned);transfers.settings(&v);transfers.host_name(&host.name);if let Some(ui)=interactive.as_mut(){ui.observer.event(Event::Host(host.clone()))?;ui.observer.event(Event::Sound(crate::sound::HostSound::from_settings(&v)))?;ui.observer.event(Event::Settings(v))?;}
                        if let Some(s)=store{s.upsert(host.clone())?;}}},
                    sill_core::files::FILE_CHUNK|sill_core::files::FILE_TRANSFER=>transfers.message(&m,elapsed),
                    kind::MAC_INFO=>{if host.apply_info(&m.payload).unwrap_or(false) {transfers.host_name(&host.name);if let Some(ui)=interactive.as_mut(){ui.observer.event(Event::Host(host.clone()))?;}
                        if let Some(s)=store {s.upsert(host.clone())?;}}},
                    kind::CURSOR_SHAPE=>{if let Ok(shape)=CursorShape::decode(&m.payload) && let Some(ui)=interactive.as_mut(){ui.observer.event(Event::Cursor(shape))?;}},
                    kind::THUMBNAIL=>if let Some(ui)=interactive.as_mut() && let Some((id,jpeg))=crate::source_picker::thumbnail(&m.payload) {ui.observer.event(Event::Thumbnail(id,jpeg.to_vec()))?;},
                    kind::APP_ICON=>if let Some(ui)=interactive.as_mut() && let Some((id,png))=crate::source_picker::app_icon(&m.payload) {ui.observer.event(Event::AppIcon(id,png.to_vec()))?;},
                    kind::APP_LIST=>if let Some(ui)=interactive.as_mut() && let Ok(apps)=serde_json::from_slice::<Vec<crate::source_picker::App>>(&m.payload) {ui.observer.event(Event::Apps(apps))?;},
                    kind::PING=>send(&tx,Message::new(kind::PONG,m.payload)).await?,
                    kind::CLIPBOARD=>if let Some(ui)=interactive.as_mut(){ui.observer.event(Event::Clipboard(m.payload))?;},
                    kind::TEXT_FOCUS=>if let Some(ui)=interactive.as_mut() && let Ok(focus)=serde_json::from_slice(&m.payload) {ui.observer.event(Event::TextFocus(focus))?;},
                    kind::SYSTEM_PROMPT=>if let Ok(prompt)=serde_json::from_slice::<sill_core::payloads::SystemPrompt>(&m.payload) {
                        heard_prompt=true;
                        if let Some(ui)=interactive.as_mut(){ui.observer.event(Event::SystemPrompt(prompt))?;}
                    },
                    kind::MAC_MENU=>{if let Ok(v)=serde_json::from_slice::<serde_json::Value>(&m.payload) {
                        if interactive.is_none() {tracing::info!(version=%v["version"], menus=v["menus"].as_array().map(Vec::len), answering=%v["answering"], "host menus");}
                        if let Some(ui)=interactive.as_mut(){ui.observer.event(Event::Menu(v))?;}}},
                    kind::PONG if m.payload.len()==crate::clipboard::RECEIPT_LEN=>if let Some(ui)=interactive.as_mut(){ui.observer.event(Event::Receipt(m.payload[..].try_into()?))?;},
                    kind::PONG=>if m.payload.len()==8 {let sent=f64::from_be_bytes(m.payload[..].try_into()?);let now=began.elapsed().as_secs_f64();if sent.is_finite() && sent<=now{rtts.push(((now-sent)*1000.).round() as i32);}},
                    kind::GOODBYE=>{let g:serde_json::Value=serde_json::from_slice(&m.payload).unwrap_or_default();return Err(goodbye_from(g["reason"].as_str().unwrap_or(""),g["message"].as_str().unwrap_or(""),g["reconnect"].as_bool().unwrap_or(false)));},
                    _=>{}
                }
            },
            _=tick.tick()=>{
                transfers.tick(elapsed);
                if ready && let Some(s)=selection.as_ref() {
                    s.check_deadline(s.began.elapsed())?;
                }
                send(&tx,Message::new(kind::PING,began.elapsed().as_secs_f64().to_be_bytes().to_vec())).await?;
                if recovery.ask(elapsed,streaming,rtt.load(Ordering::Relaxed) as f64){send(&tx,Message::new(kind::KEYFRAME_REQUEST,vec![])).await?;keyframe_requests+=1;}
                if let Some(h)=headless_record && ready && elapsed>=h.at {
                    match recorder.as_ref().map(|r|r.shown()) {
                        None=>match crate::recording::Recorder::start(&host.name,h.sound,params.clone()) {
                            Ok(r)=>{record_sound.store(h.sound,Ordering::Relaxed);recorder=Some(r);},
                            Err(note)=>{eprintln!("recording note: {note}");headless_record=None;},
                        },
                        Some(s) if s.seconds.is_some_and(|t|t>=h.seconds)=>{
                            headless_record=None;
                            end_recording(&mut recorder,crate::recording::Ending::Stop,&record_sound,&mut interactive)?;
                        },
                        Some(_)=>{},
                    }
                }
                if let Some(r)=recorder.as_mut() {
                    if r.tick().keyframe {send(&tx,Message::new(kind::KEYFRAME_REQUEST,vec![])).await?;keyframe_requests+=1;}
                    if let Some(ending)=r.ended().cloned() {headless_record=None;end_recording(&mut recorder,ending,&record_sound,&mut interactive)?;}
                }
                let shown=recorder.as_ref().map_or(crate::recording::Shown::IDLE,|r|r.shown());
                // The light's text changes once a second; the rest at once.
                if shown.phase!=recording_shown.phase || shown.light()!=recording_shown.light() {
                    match interactive.as_mut() {
                        Some(ui)=>ui.observer.event(Event::Recording(shown.clone()))?,
                        None=>eprintln!("recording: {:?} {}",shown.phase,shown.light()),
                    }
                    recording_shown=shown;
                }
            },
            _=second.tick()=>{
                let (age,max_age)=sample(&mut ages);let (round,max_round)=sample(&mut rtts);if max_round>=0{rtt.store(max_round as u64,Ordering::Relaxed);}
                let mut stats=serde_json::json!({"fps":second_frames,"frameAgeMs":age,"frameAgeMaxMs":max_age,"rttMs":round,"rttMaxMs":max_round,"device":crate::identity::computer_name()});second_frames=0;
                // Test only: report recording as an iPhone does while it records, to check a host's notice.
                if std::env::var_os("SILL_TEST_RECORDING").is_some() || recording_shown.reports() {stats["recording"]=true.into();}
                send(&tx,Message::json(kind::CLIENT_STATS,&stats)?).await?;
                if let Some(ui)=interactive.as_mut(){
                    ui.observer.event(Event::Stats(LiveStats {
                        rtt_ms:round,
                        decode_ms_p50:percentile(&mut decode_ms,0.5),decode_ms_p95:percentile(&mut decode_ms,0.95),
                        decoder:decoder.name().into(),host_os:host.os,key_map:host.key_mode,hello:hello_payload.clone(),last_key_event:last_key_event.clone(),decoder_resets,keyframe_requests,
                    }))?;
                    decode_ms.clear();
                }
            },
            _=tokio::time::sleep_until(script_at.into()),if script_started && script_at>Instant::now()=>{},
        }
        // Headless Send Files and Get Files start once the host takes (gives) them, or are dropped after 5 s.
        if let Some(at) = ready_at {
            let state = transfers.state();
            if !headless_send.is_empty() && state.send.enabled() {
                transfers.send(std::mem::take(&mut headless_send), elapsed);
            }
            if headless_get && state.get.enabled() {
                headless_get = false;
                transfers.get(elapsed);
            }
            if elapsed - at > 5. && (!headless_send.is_empty() || headless_get) {
                tracing::warn!(send = ?state.send, get = ?state.get, "files: the host doesn't take or give files now");
                headless_send.clear();
                headless_get = false;
            }
        }
        for m in transfers.take() {
            send(&tx, m).await?;
        }
        let state = transfers.state();
        if files_shown.as_ref() != Some(&state) {
            if let Some(ui) = interactive.as_mut() {
                ui.observer.event(Event::Files(state.clone()))?;
            } else if let Some(c) = &state.chip {
                let buttons: Vec<_> = c.buttons.iter().map(|b| b.label()).collect();
                let detail = c.detail.as_ref().map(|d| format!(" \u{b7} {d}")).unwrap_or_default();
                eprintln!("files chip: {}{detail} {buttons:?}", c.title);
            }
            files_shown = Some(state);
        }
        // A live host with ticks but no decodable video must not hang an ssh job forever.
        ensure!(
            (interactive.is_some() && first_decoded.is_some())
                || script_started
                || last_decoded_at.elapsed() < Duration::from_secs(30),
            "no decoded frame for 30 s"
        );
    } #[allow(unreachable_code)] Ok(()) }.await;
    // The session's end, however it came, closes the movie and says where it went.
    if recorder.is_some()
        && let Err(e) = end_recording(&mut recorder, crate::recording::Ending::SessionEnded, &record_sound, &mut interactive)
    {
        tracing::warn!("recording: {e:#}");
    }
    looped?;
    // A FIFO barrier ensures all scripted input has actually reached the socket before teardown.
    drop(tx);
    tokio::time::timeout(Duration::from_secs(5), &mut tasks.0[0]).await???;
    times.frames_received = received.load(Ordering::Relaxed);
    times.frames_dropped = times.frames_received.saturating_sub(times.frames_decoded);
    times.decode_ms_p50 = percentile(&mut decode_ms, 0.5);
    times.decode_ms_p95 = percentile(&mut decode_ms, 0.95);
    times.decode_ms_max = decode_ms.last().copied().unwrap_or(0.);
    times.achieved_fps = first_decoded
        .map(|start: Instant| {
            times.frames_decoded.saturating_sub(1) as f64 / start.elapsed().as_secs_f64().max(0.001)
        })
        .unwrap_or(0.);
    times.decoder = decoder.name().into();
    times.adapter = decoder.adapter().into();
    Ok(times)
}

/// `plays`: this session has somewhere to play the host's sound, so the Hello offers it.
/// A recording's end: its movies closed, and the note shown (or printed, headless).
fn end_recording(
    recorder: &mut Option<crate::recording::Recorder>,
    ending: crate::recording::Ending,
    record_sound: &AtomicBool,
    interactive: &mut Option<Interactive<'_>>,
) -> Result<()> {
    let Some(r) = recorder.take() else { return Ok(()) };
    record_sound.store(false, Ordering::Relaxed);
    let outcome = r.finish(ending);
    recorded(interactive, outcome)
}
fn recorded(interactive: &mut Option<Interactive<'_>>, outcome: crate::recording::Outcome) -> Result<()> {
    match interactive.as_mut() {
        Some(ui) => {
            ui.observer.event(Event::Recording(crate::recording::Shown::IDLE))?;
            ui.observer.event(Event::Recorded(outcome))
        }
        None => {
            if let Some(note) = &outcome.note {
                eprintln!("recording note: {note}");
            }
            eprintln!("recording movies: {:?}", outcome.movies);
            Ok(())
        }
    }
}
fn hello(plays: bool) -> Hello {
    Hello {
        protocol: Some(1),
        app_version: Some(env!("CARGO_PKG_VERSION").into()),
        build: Some("1".into()),
        device: Some(crate::identity::computer_name()),
        platform: Some("windows".into()),
        keys: Some("exact".into()),
        text_focus: Some(1),
        secrets: Some(1),
        audio: (cfg!(windows) && plays).then(|| crate::sound::CODECS.iter().map(|c| (*c).into()).collect()),
        files: Some(sill_core::files::TAKES),
        ..Default::default()
    }
}
/// A connected socket plus its first protocol messages, owned by one persistent
/// runtime through the sheet-to-stream handoff. No second dial or Hello is sent.
pub struct Prepared {
    pub link: TlsLink<tokio::net::TcpStream>,
    pub messages: Vec<Message>,
}
pub async fn prepare(mut link: TlsLink<tokio::net::TcpStream>) -> Result<Prepared> {
    tokio::time::timeout(Duration::from_secs(20), async {
        link.send(
            kind::HELLO,
            &serde_json::to_vec(&hello(true))?,
            sill_core::link::Lane::Control,
        )
        .await?;
        let mut messages = Vec::new();
        let mut bytes = 0usize;
        loop {
            let message = link.receive().await?;
            if message.kind == kind::PING {
                link.send(kind::PONG, &message.payload, sill_core::link::Lane::Control)
                    .await?;
                continue;
            }
            bytes += message.payload.len();
            ensure!(bytes <= 4 << 20, "host startup messages exceed 4 MiB");
            if message.kind == kind::GOODBYE {
                let g: serde_json::Value =
                    serde_json::from_slice(&message.payload).unwrap_or_default();
                let reason = g["reason"].as_str().unwrap_or("");
                return Err(goodbye_from(
                    reason,
                    g["message"].as_str().unwrap_or(""),
                    g["reconnect"].as_bool().unwrap_or(false),
                ));
            }
            let ready = message.kind == kind::WINDOW_LIST;
            messages.push(message);
            ensure!(messages.len() <= 16, "host sent too many startup messages");
            if ready {
                return Ok(Prepared { link, messages });
            }
        }
    })
    .await
    .map_err(|_| anyhow::anyhow!("The connection timed out. Check the address and try again."))?
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_clipboard_image_gets_its_bytes_at_2_mbit_on_top_of_the_write_timeout() {
        assert_eq!(super::write_timeout(0), super::WRITE_TIMEOUT);
        // A 2 MiB PNG as base64 JSON, the most this viewer sends.
        assert!(super::write_timeout(2_800_000) >= Duration::from_secs(16));
        assert!(super::write_timeout(crate::clipboard::MAX_HOST_PAYLOAD) > Duration::from_secs(50));
    }
    use super::*;
    #[test]
    fn selection_deadline_allows_15_seconds_and_stops_on_video_or_deselection() {
        let selected = StreamSource::Window { id: 42 };
        let mut startup = StartupSelection::new(selected);
        for millis in [0, 2_000, 4_000, 10_000, 14_999] {
            startup
                .check_deadline(Duration::from_millis(millis))
                .unwrap();
            assert_eq!(startup.selected, selected);
        }
        assert_eq!(
            startup
                .check_deadline(Duration::from_secs(15))
                .unwrap_err()
                .to_string(),
            "source selection Window { id: 42 } produced no video within 15 s"
        );
        startup.video_received = true;
        startup.check_deadline(Duration::from_secs(30)).unwrap();
        StartupSelection::new(StreamSource::None {})
            .check_deadline(Duration::from_secs(30))
            .unwrap();
    }
    #[tokio::test]
    async fn selection_waits_for_socket_write_and_reports_writer_failure() {
        let (tx, mut rx) = mpsc::channel::<Outgoing>(1);
        let selected = StreamSource::Window { id: 42 };
        let mut selecting = Box::pin(select_source(&tx, selected));
        let outgoing = tokio::select! {
            m = rx.recv() => m.unwrap(),
            _ = &mut selecting => panic!("selection finished before write"),
        };
        assert_eq!(outgoing.message.kind, kind::SELECT_SOURCE);
        assert_eq!(
            serde_json::from_slice::<StreamSource>(&outgoing.message.payload).unwrap(),
            selected
        );
        // Writer termination must fail immediately, instead of setting ready.
        drop(outgoing);
        assert!(
            selecting
                .await
                .unwrap_err()
                .to_string()
                .contains("before writing source selection")
        );

        let writer = tokio::spawn(async move {
            rx.recv()
                .await
                .unwrap()
                .written
                .unwrap()
                .send(Err("socket write stalled for 5 s".into()))
                .unwrap();
            rx.recv()
                .await
                .unwrap()
                .written
                .unwrap()
                .send(Ok(()))
                .unwrap();
        });
        assert!(
            select_source(&tx, selected)
                .await
                .unwrap_err()
                .to_string()
                .contains("source selection write failed: socket write stalled for 5 s")
        );
        select_source(&tx, selected).await.unwrap();
        writer.await.unwrap();
    }
    #[tokio::test]
    async fn fragmented_headers_caps_and_unknown_kinds() {
        let (mut w, mut r) = tokio::io::duplex(32);
        let writer = tokio::spawn(async move {
            let m = Message::new(222, vec![1, 2, 3]);
            for b in m.header().unwrap().into_iter().chain(m.payload) {
                w.write_all(&[b]).await.unwrap();
                tokio::task::yield_now().await;
            }
            let mut h = [0; 14];
            h[0] = kind::TICK;
            h[10..14].copy_from_slice(&(4u32 * 1024 * 1024 + 1).to_be_bytes());
            w.write_all(&h).await.unwrap();
        });
        let rtt = AtomicU64::new(0);
        let m = read_message(&mut r, &rtt).await.unwrap();
        assert_eq!(m.kind, 222);
        assert_eq!(m.payload, [1, 2, 3]);
        assert!(read_message(&mut r, &rtt).await.is_err());
        writer.await.unwrap();
    }
    #[test]
    fn window_selection_and_stats_samples() {
        let v = serde_json::json!({"windows":[{"title":"HELLO world","id":4294967295u32}]});
        assert_eq!(
            source(&v, "window:hello").unwrap(),
            StreamSource::Window { id: u32::MAX }
        );
        assert!(source(&v, "window:missing").is_err());
        assert!(source(&v, "HELLO world").is_err());
        assert_eq!(sample(&mut vec![]), (-1, -1));
        assert_eq!(sample(&mut vec![10, 1, 3, 8]), (8, 10));
    }
}

#[cfg(test)]
mod end_tests {
    #[test]
    fn only_protocol_pairing_reasons_request_pairing() {
        for r in ["removed", "pairing", "unpaired"] {
            assert!(super::goodbye(r, "").is::<super::PairingNeeded>());
        }
        assert!(!super::goodbye("error", "DXGI_ERROR_DEVICE_REMOVED").is::<super::PairingNeeded>());
    }
    #[test]
    fn endings_keep_the_goodbye_reason_and_its_reconnect() {
        use crate::reconnect::Ending;
        assert_eq!(super::ending(&Ok(())), Ending::Deliberate);
        assert_eq!(
            super::ending(&Err(anyhow::anyhow!("connection silent"))),
            Ending::Dropped
        );
        assert_eq!(
            super::ending(&Err(anyhow::Error::new(super::SourceUnavailable("gone".into()))
                .context("session"))),
            Ending::SourceGone
        );
        assert!(matches!(
            super::ending(&Err(super::goodbye("unpaired", ""))),
            Ending::Goodbye {
                reconnect: false,
                ..
            }
        ));
        assert_eq!(
            super::ending(&Err(
                super::goodbye_from("quit", "", true).context("session")
            )),
            Ending::Goodbye {
                reason: "quit".into(),
                message: None,
                reconnect: true
            }
        );
    }
}
