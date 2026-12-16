use crate::{
    session::Host,
    stage2::{CONTROL_CAP, Clipboard, ClipboardEcho, ClipboardSubscription},
    wire::{Message, kind},
};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::Ordering,
        mpsc::{self, SyncSender},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{DataExchange::*, Memory::*},
        UI::WindowsAndMessaging::*,
    },
    core::w,
};
pub struct Request {
    pub arrived: crate::lock_policy::Snapshot,
    pub session: usize,
    /// The device is away from home: images to it are held to 2 MiB.
    pub away: bool,
    pub clip: Option<Clipboard>,
    pub output: tokio::sync::mpsc::Sender<Message>,
    pub done: tokio::sync::oneshot::Sender<()>,
}
struct Subscriber {
    policy: ClipboardSubscription,
    away: bool,
    output: tokio::sync::mpsc::Sender<Message>,
}
/// Where an image to send came from: a device's (never re-encoded: sent only to a device whose cap it fits),
/// or this PC's clipboard (a PNG, or a DIB), fitted to each cap once.
enum Source {
    Device(Vec<u8>),
    Encoded(Vec<u8>),
    Dib(image::DynamicImage),
}
struct Image {
    source: Source,
    fitted: HashMap<bool, Option<String>>,
}
impl Image {
    fn new(source: Source) -> Self {
        Self {
            source,
            fitted: HashMap::new(),
        }
    }
    /// The image as base64 within the cap for a device at home (`away` false) or away, if any fits.
    fn for_device(&mut self, away: bool) -> Option<String> {
        let cap = crate::clip_image::image_cap(away);
        self.fitted
            .entry(away)
            .or_insert_with(|| {
                let bytes = match &self.source {
                    Source::Device(bytes) => (bytes.len() <= cap).then(|| bytes.clone()),
                    Source::Encoded(bytes) => crate::clip_image::fitted(bytes, cap),
                    Source::Dib(image) => crate::clip_image::fitted_image(image, false, cap),
                };
                if bytes.is_none() {
                    tracing::debug!(away, "clipboard image does not fit");
                }
                bytes.map(|b| STANDARD.encode(b))
            })
            .clone()
    }
}
/// What this PC's clipboard holds for the devices: text, or else an image.
struct Copied {
    text: Clipboard,
    image: Option<Image>,
}
impl Copied {
    fn has_content(&self) -> bool {
        self.text.has_content() || self.image.is_some()
    }
}
struct Board;
impl Drop for Board {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}
fn open(hwnd: HWND) -> Result<Board> {
    unsafe {
        OpenClipboard(Some(hwnd))?;
    }
    Ok(Board)
}
unsafe fn get_bytes(format: u32) -> Result<Vec<u8>> {
    unsafe {
        let h = GetClipboardData(format)?;
        let h = HGLOBAL(h.0);
        let n = GlobalSize(h);
        // An 8K screenshot as a 32-bit DIB is 133 MB.
        ensure!(n <= 256 * 1024 * 1024 && n > 0, "clipboard allocation size");
        let ptr = GlobalLock(h);
        ensure!(!ptr.is_null(), "clipboard lock");
        let bytes = std::slice::from_raw_parts(ptr as *const u8, n).to_vec();
        let _ = GlobalUnlock(h);
        Ok(bytes)
    }
}
enum ReadError {
    Locked,
    Rejected(anyhow::Error),
}
fn marker() -> &'static [u8; 16] {
    static MARKER: std::sync::OnceLock<[u8; 16]> = std::sync::OnceLock::new();
    MARKER.get_or_init(rand::random)
}
fn read(hwnd: HWND, images: bool, host: &Host) -> std::result::Result<Copied, ReadError> {
    if host.lock_snapshot().reading.protected() {
        return Err(ReadError::Locked);
    }
    let _board = open(hwnd).map_err(|_| ReadError::Locked)?;
    if host.lock_snapshot().reading.protected() {
        return Err(ReadError::Locked);
    }
    read_open(images).map_err(ReadError::Rejected)
}
fn read_open(images: bool) -> Result<Copied> {
    let nothing = || Copied {
        text: Clipboard::default(),
        image: None,
    };
    unsafe {
        let own = RegisterClipboardFormatW(w!("PalmdeskClipboardOrigin"));
        if IsClipboardFormatAvailable(own).is_ok()
            && get_bytes(own).is_ok_and(|b| b.get(..16) == Some(marker().as_slice()))
        {
            return Ok(nothing());
        }
        if IsClipboardFormatAvailable(13).is_ok() {
            let bytes = get_bytes(13)?;
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .take_while(|u| *u != 0)
                .collect();
            let text = String::from_utf16(&units)?;
            let clip = Clipboard {
                text: Some(text),
                ..Default::default()
            };
            clip.validate()?;
            if clip.has_content() {
                return Ok(Copied {
                    text: clip,
                    image: None,
                });
            }
        }
        if images {
            // An app's own PNG keeps transparency; a JFIF is a photo as it was; else the DIB every app gives.
            let png_format = RegisterClipboardFormatW(w!("PNG"));
            if IsClipboardFormatAvailable(png_format).is_ok() {
                let bytes = get_bytes(png_format)?;
                ensure!(
                    crate::clip_image::image_type(&bytes) == Some("png"),
                    "clipboard PNG header"
                );
                return Ok(Copied {
                    text: Clipboard::default(),
                    image: Some(Image::new(Source::Encoded(bytes))),
                });
            }
            let jfif = RegisterClipboardFormatW(w!("JFIF"));
            if IsClipboardFormatAvailable(jfif).is_ok()
                && let Ok(bytes) = get_bytes(jfif)
                && crate::clip_image::image_type(&bytes) == Some("jpeg")
            {
                return Ok(Copied {
                    text: Clipboard::default(),
                    image: Some(Image::new(Source::Encoded(bytes))),
                });
            }
            // CF_DIB is a packed BITMAPINFO, without the 14-byte BMP file header.
            if IsClipboardFormatAvailable(8).is_ok() {
                let dib = get_bytes(8)?;
                let image = crate::clip_image::dib_image(&dib)?;
                return Ok(Copied {
                    text: Clipboard::default(),
                    image: Some(Image::new(Source::Dib(image))),
                });
            }
        }
    }
    Ok(nothing())
}
unsafe fn put_bytes(format: u32, bytes: &[u8]) -> Result<()> {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let ptr = GlobalLock(h);
        if ptr.is_null() {
            let _ = GlobalFree(Some(h));
            anyhow::bail!("clipboard write lock");
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
        let _ = GlobalUnlock(h);
        if let Err(e) = SetClipboardData(format, Some(HANDLE(h.0))) {
            let _ = GlobalFree(Some(h));
            return Err(e.into());
        }
    }
    Ok(())
}
fn write(
    hwnd: HWND,
    clip: &Clipboard,
    host: &Host,
    arrived: crate::lock_policy::Snapshot,
) -> Result<u32> {
    clip.validate()?;
    let text = clip.text.as_ref().filter(|s| !s.is_empty()).map(|s| {
        s.encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    });
    let image = clip
        .image
        .as_ref()
        .map(|s| STANDARD.decode(s))
        .transpose()?;
    let image_kind = image.as_deref().map(crate::clip_image::image_type);
    ensure!(
        image_kind.is_none_or(|k| k.is_some()),
        "clipboard image must be PNG or JPEG"
    );
    let dib = image.as_deref().map(crate::clip_image::dib).transpose()?;
    let _board = open(hwnd)?;
    ensure!(
        host.lock_snapshot() == arrived && !arrived.reading.protected(),
        "The PC is locked."
    );
    unsafe {
        EmptyClipboard()?;
        if let Some(bytes) = text {
            put_bytes(13, &bytes)?;
        }
        if let Some(bytes) = &image {
            let format = if image_kind == Some(Some("png")) {
                w!("PNG")
            } else {
                w!("JFIF")
            };
            put_bytes(RegisterClipboardFormatW(format), bytes)?;
        }
        if let Some(bytes) = dib {
            put_bytes(8, &bytes)?;
        }
        put_bytes(
            RegisterClipboardFormatW(w!("PalmdeskClipboardOrigin")),
            marker(),
        )?;
        drop(_board);
        Ok(GetClipboardSequenceNumber())
    }
}
unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}
pub fn start(host: Arc<Host>) -> (SyncSender<Request>, std::thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::sync_channel::<Request>(16);
    let worker = std::thread::spawn(move || {
        let result = (|| -> Result<()> {
            let hwnd = crate::platform_window::message_window("PalmdeskClipboard", Some(wndproc))?;
            unsafe {
                AddClipboardFormatListener(hwnd)?;
            }
            let mut subscribers = HashMap::<usize, Subscriber>::new();
            let mut echo = ClipboardEcho::default();
            let mut sequence = unsafe { GetClipboardSequenceNumber() };
            let mut changed = false;
            let mut retry = Instant::now();
            let mut progress = crate::stage2::ClipboardReadProgress::default();
            let mut attempted_sequence = sequence;
            while !host.shutdown.load(Ordering::Acquire) {
                while let Ok(request) = rx.try_recv() {
                    if !host
                        .input_counts
                        .lock()
                        .unwrap()
                        .contains_key(&request.session)
                    {
                        subscribers.remove(&request.session);
                        let _ = request.done.send(());
                        continue;
                    }
                    if let Some(clip) = request.clip {
                        if clip.has_content()
                            && (host.lock_snapshot() != request.arrived
                                || request.arrived.reading.protected())
                        {
                            host.refuse(kind::CLIPBOARD);
                            let _ = request.done.send(());
                            continue;
                        }
                        let was_empty = subscribers.is_empty();
                        let sub =
                            subscribers
                                .entry(request.session)
                                .or_insert_with(|| Subscriber {
                                    policy: Default::default(),
                                    away: request.away,
                                    output: request.output,
                                });
                        match sub.policy.receive(&clip, Instant::now()) {
                            Ok(set) => {
                                if !sub.policy.active {
                                    subscribers.remove(&request.session);
                                }
                                if was_empty {
                                    sequence = unsafe { GetClipboardSequenceNumber() };
                                    changed = false;
                                }
                                if set {
                                    // Complete the write before acknowledging: Android's following PING is its paste receipt.
                                    let mut result = write(hwnd, &clip, &host, request.arrived);
                                    for _ in 0..4 {
                                        if result.is_ok() {
                                            break;
                                        }
                                        std::thread::sleep(Duration::from_millis(10));
                                        result = write(hwnd, &clip, &host, request.arrived);
                                    }
                                    match result {
                                        Ok(n) => {
                                            echo.applied(n);
                                            sequence = n;
                                            let bytes = clip.text.as_ref().map_or(0, String::len)
                                                + clip.image.as_ref().map_or(0, String::len);
                                            tracing::info!(bytes, "clipboard in");
                                            let image = clip
                                                .image
                                                .as_ref()
                                                .and_then(|s| STANDARD.decode(s).ok())
                                                .map(|b| Image::new(Source::Device(b)));
                                            let text = Clipboard {
                                                text: clip.text.clone(),
                                                ..Default::default()
                                            };
                                            forward(
                                                &subscribers,
                                                Some(request.session),
                                                Copied { text, image },
                                            );
                                        }
                                        Err(e) => tracing::warn!("clipboard write: {e:#}"),
                                    }
                                }
                            }
                            Err(e) => {
                                tracing::debug!("clipboard refused: {e:#}");
                                if !sub.policy.active {
                                    subscribers.remove(&request.session);
                                }
                            }
                        }
                    } else {
                        subscribers.remove(&request.session);
                    }
                    let _ = request.done.send(());
                }
                subscribers.retain(|_, subscriber| !subscriber.output.is_closed());
                if !host.has_sessions() {
                    subscribers.clear();
                }
                let mut message = MSG::default();
                unsafe {
                    while PeekMessageW(&mut message, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
                        if message.message == WM_CLIPBOARDUPDATE {
                            changed = true;
                        }
                        let _ = DispatchMessageW(&message);
                    }
                }
                if !host.lock_snapshot().reading.protected()
                    && changed
                    && retry.elapsed() >= Duration::from_millis(40)
                {
                    retry = Instant::now();
                    let current = unsafe { GetClipboardSequenceNumber() };
                    if subscribers.is_empty() || current == sequence || echo.suppress(current) {
                        sequence = current;
                        changed = false;
                    } else {
                        if attempted_sequence != current {
                            progress.attempts = 0;
                            attempted_sequence = current;
                        }
                        match read(hwnd, subscribers.values().any(|s| s.policy.images), &host) {
                            Ok(copied) => {
                                progress.complete(current, false);
                                sequence = current;
                                changed = false;
                                if copied.has_content() {
                                    let image = copied.image.is_some();
                                    let bytes = forward(&subscribers, None, copied);
                                    tracing::info!(bytes, image, "clipboard out");
                                }
                            }
                            Err(ReadError::Rejected(e)) => {
                                progress.complete(current, false);
                                sequence = current;
                                changed = false;
                                tracing::debug!("clipboard content rejected: {e:#}");
                            }
                            Err(ReadError::Locked) => {
                                if progress.complete(current, true) {
                                    sequence = current;
                                    changed = false;
                                    tracing::debug!("clipboard lock retry budget exhausted");
                                }
                            }
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            unsafe {
                let _ = RemoveClipboardFormatListener(hwnd);
                let _ = DestroyWindow(hwnd);
            }
            Ok(())
        })();
        if let Err(e) = result {
            tracing::error!("clipboard listener: {e:#}");
        }
    });
    (tx, worker)
}
/// Sends a copy to every other subscriber: its text, or its image to those that take images and whose
/// cap it fits (fitted once per cap). The most bytes of JSON sent to one.
fn forward(
    subscribers: &HashMap<usize, Subscriber>,
    from: Option<usize>,
    mut copied: Copied,
) -> usize {
    let mut most = 0;
    for (id, sub) in subscribers {
        if Some(*id) == from || !sub.policy.active {
            continue;
        }
        let mut clip = copied.text.clone();
        clip.stop = None;
        clip.accepts = None;
        clip.image = None;
        if sub.policy.images
            && let Some(image) = copied.image.as_mut()
        {
            clip.image = image.for_device(sub.away);
        }
        let cap = if clip.image.is_some() {
            sill_core::wire::CLIPBOARD_CAP
        } else {
            CONTROL_CAP
        };
        if clip.has_content()
            && let Ok(message) = Message::json(kind::CLIPBOARD, &clip)
            && message.payload.len() <= cap
        {
            most = most.max(message.payload.len());
            if sub.output.try_send(message).is_err() {
                tracing::debug!(session = id, "clipboard: device queue full");
            }
        }
    }
    most
}
