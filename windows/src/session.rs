use crate::lock_policy::WindowListGate;
use crate::{
    identity::{self, Identity},
    lock_policy::{self, Decision, Picture, Reading, Request as LockRequest, Snapshot},
    pairing::{self, PairingWindow},
    payloads::*,
    tls,
    video_policy::BitrateControl,
    wire::{self, Message, kind},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::{Notify, broadcast, watch},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Desired {
    pub source: StreamSource,
    pub viewport: Viewport,
    pub viewport_received: bool,
    pub settings: Settings,
    pub generation: u64,
}
#[derive(Default)]
struct VideoQueue {
    batches: VecDeque<Vec<Message>>,
    waiting: bool,
    last_request: Option<Instant>,
    recovery_pending: bool,
}
impl VideoQueue {
    fn request_recovery(&mut self, now: Instant) -> bool {
        if self.recovery_pending
            && self
                .last_request
                .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(1))
        {
            self.recovery_pending = false;
            self.last_request = Some(now);
            true
        } else {
            false
        }
    }
}
#[derive(Default)]
struct VideoSink {
    queue: Mutex<VideoQueue>,
    notify: Notify,
}
impl VideoSink {
    /// Returns true only when this frame caused a new recovery request.
    #[cfg(test)]
    fn push(&self, batch: Vec<Message>) -> bool {
        self.push_at(batch, Instant::now())
    }
    fn push_at(&self, batch: Vec<Message>, now: Instant) -> bool {
        let key = batch.iter().any(|m| m.kind == kind::FRAME && m.keyframe);
        let mut q = self.queue.lock().unwrap();
        if q.waiting && !key {
            return q.request_recovery(now);
        }
        if q.batches.len() >= 16 {
            // Keep complete parameter-set/keyframe batches; discard dependent frames together.
            q.batches
                .retain(|b| b.iter().any(|m| m.kind == kind::FRAME && m.keyframe));
            if !key {
                q.waiting = true;
                q.recovery_pending = true;
                return q.request_recovery(now);
            }
        }
        if key {
            q.waiting = false;
            q.recovery_pending = false;
        }
        q.batches.push_back(batch);
        drop(q);
        self.notify.notify_one();
        false
    }
    fn pop(&self) -> Option<Vec<Message>> {
        self.queue.lock().unwrap().batches.pop_front()
    }
}
pub struct Host {
    pub identity: Mutex<Identity>,
    pub name: String,
    pub pairing: Mutex<Option<PairingWindow>>,
    pub desired: Mutex<Desired>,
    pub keyframe: AtomicBool,
    pub shutdown: AtomicBool,
    pub catalog: watch::Sender<Vec<WindowInfo>>,
    pub media: Mutex<HashMap<String, Message>>,
    sinks: Mutex<HashMap<usize, Arc<VideoSink>>>,
    next_session: AtomicUsize,
    pub events: broadcast::Sender<Message>,
    pub state: Mutex<HashMap<String, Message>>,
    pub connected: Mutex<HashMap<usize, String>>,
    /// Sessions Disconnect ended: each says goodbye "disconnected" at its next turn and closes.
    dismissed: Mutex<std::collections::HashSet<usize>>,
    pub input_counts: Mutex<HashMap<usize, u64>>,
    controls: Mutex<HashMap<usize, (String, tokio::sync::mpsc::Sender<Message>)>>,
    #[cfg(windows)]
    pub input: std::sync::OnceLock<crate::input::InputThread>,
    #[cfg(windows)]
    pub features: std::sync::OnceLock<std::sync::mpsc::SyncSender<crate::features::Request>>,
    #[cfg(windows)]
    pub clipboard:
        std::sync::OnceLock<std::sync::mpsc::SyncSender<crate::clipboard_windows::Request>>,
    #[cfg(windows)]
    pub updater: std::sync::OnceLock<Arc<crate::update::Updater>>,
    /// File transfer with devices; unset means this host offers none.
    pub files: std::sync::OnceLock<crate::file_hub::Hub>,
    /// Settings › General › Share files with devices.
    pub files_share: AtomicBool,
    /// Each connection's recording reports (`ClientStats.recording`) and the log lines they give.
    recording: Mutex<HashMap<usize, crate::recording::Lines>>,
    bitrate: Mutex<BitrateControl>,
    stats: Mutex<HashMap<usize, BitrateControl>>,
    closing: watch::Sender<u64>,
    pub icons: Mutex<HashMap<String, Message>>,
    settings_write: Mutex<()>,
    pub audio_sinks: Mutex<HashMap<usize, Arc<crate::audio::Sink>>>,
    pub audio_epoch: Mutex<Option<u16>>,
    pub audio_revision: AtomicUsize,
    audio_note: Mutex<Option<String>>,
    video_generation: AtomicU64,
    virtual_status: Mutex<(bool, bool, Option<String>)>,
    running: Mutex<Option<RunningStream>>,
    gate: Mutex<Snapshot>,
    restore: Mutex<lock_policy::Restore>,
    unlock_pending: Mutex<Option<(u64, bool)>>,
    refused: Mutex<HashMap<u8, Instant>>,
    lock_established: AtomicBool,
    catalog_revision: AtomicU64,
    #[cfg(windows)]
    pub secure: crate::secure::Bridge,
    /// Who is connected and from where, for the privacy rules and the away quality.
    pub presence: Mutex<crate::privacy::Presence>,
    privacy: Mutex<crate::privacy::Config>,
    /// Why the cover can't go up, when it can't.
    curtain_note: Mutex<Option<String>>,
    /// The quality not streaming now (the away pair at home, the home pair away).
    quality: Mutex<Quality>,
    away_switch: Mutex<()>,
    /// Require pairing, Remote access, the port, internet access and the address name (Settings).
    door: Mutex<crate::door::Config>,
    /// The port the door listens on now; the chosen one once it could bind it.
    pub port: std::sync::atomic::AtomicU16,
    /// Why the door isn't on the chosen port, or Windows Firewall doesn't follow it.
    door_note: Mutex<Option<String>>,
}
/// The stream's other quality: `desired.settings` holds the pair streaming now, this the other one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quality {
    pub away_active: bool,
    pub bitrate: u32,
    pub capture_scale: f64,
}
/// One stream quality: (bitrate per stream, capture scale).
pub type Pair = (u32, f64);
impl Host {
    pub fn new(id: Identity, name: String) -> Arc<Self> {
        let settings = std::fs::read(id.directory.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Settings>(&b).ok())
            .filter(Settings::valid)
            .unwrap_or_default();
        let mut app = crate::launch::AppSettings::load(&id.directory);
        let (door, migrated) = app.door_or_migrate(!id.devices.is_empty());
        if migrated && let Err(e) = app.save(&id.directory) {
            tracing::warn!("door settings: {e:#}");
        }
        let quality = Quality {
            away_active: false,
            bitrate: app.away_bitrate.clamp(500_000, 150_000_000),
            capture_scale: if (0.5..=2.).contains(&app.away_capture_scale) { app.away_capture_scale } else { 0.75 },
        };
        Arc::new(Self {
            presence: Mutex::new(crate::privacy::Presence::default()),
            privacy: Mutex::new(app.privacy),
            curtain_note: Mutex::new(None),
            quality: Mutex::new(quality),
            away_switch: Mutex::new(()),
            port: std::sync::atomic::AtomicU16::new(door.remote_port),
            door: Mutex::new(door),
            door_note: Mutex::new(None),
            identity: Mutex::new(id),
            name,
            pairing: Mutex::new(None),
            desired: Mutex::new(Desired {
                source: StreamSource::None {},
                viewport: Viewport::default(),
                viewport_received: false,
                settings,
                generation: 0,
            }),
            keyframe: AtomicBool::new(true),
            shutdown: AtomicBool::new(false),
            catalog: watch::channel(vec![]).0,
            media: Mutex::new(HashMap::new()),
            sinks: Mutex::new(HashMap::new()),
            next_session: AtomicUsize::new(1),
            bitrate: Mutex::new(BitrateControl::default()),
            stats: Mutex::new(HashMap::new()),
            closing: watch::channel(0).0,
            icons: Mutex::new(HashMap::new()),
            settings_write: Mutex::new(()),
            audio_sinks: Mutex::new(HashMap::new()),
            audio_epoch: Mutex::new(None),
            audio_revision: AtomicUsize::new(0),
            audio_note: Mutex::new(None),
            video_generation: AtomicU64::new(0),
            virtual_status: Mutex::new((false, false, Some("Virtual Display requires the Palmstation for Windows service and driver. Run sill-windows install as Administrator.".into()))),
            running: Mutex::new(None),
            gate: Mutex::new(Snapshot { reading: if cfg!(windows) { Reading::OffConsole } else { Reading::Unlocked }, epoch: 0 }),
            restore: Mutex::new(lock_policy::Restore::default()),
            unlock_pending: Mutex::new(None),
            refused: Mutex::new(HashMap::new()),
            lock_established: AtomicBool::new(false),
            catalog_revision: AtomicU64::new(0),
            #[cfg(windows)]
            secure: crate::secure::Bridge::default(),

            events: broadcast::channel(64).0,
            state: Mutex::new(HashMap::new()),
            connected: Mutex::new(HashMap::new()),
            dismissed: Mutex::new(std::collections::HashSet::new()),
            input_counts: Mutex::new(HashMap::new()),
            controls: Mutex::new(HashMap::new()),
            #[cfg(windows)]
            input: std::sync::OnceLock::new(),
            #[cfg(windows)]
            features: std::sync::OnceLock::new(),
            #[cfg(windows)]
            clipboard: std::sync::OnceLock::new(),
            #[cfg(windows)]
            updater: std::sync::OnceLock::new(),
            files: std::sync::OnceLock::new(),
            files_share: AtomicBool::new(false),
            recording: Mutex::new(HashMap::new()),
        })
    }
    pub fn request_shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
        self.closing.send_modify(|n| *n += 1);
    }
    pub fn send_to(&self, session: usize, message: Message) {
        if let Some((_, output)) = self.controls.lock().unwrap().get(&session) {
            let _ = output.try_send(message);
        }
    }
    fn initial_state(&self, text_focus: bool) -> VecDeque<Message> {
        let mut messages: Vec<_> = self
            .state
            .lock()
            .unwrap()
            .values()
            .filter(|m| m.kind != kind::MAC_INFO && (m.kind != kind::TEXT_FOCUS || text_focus))
            .cloned()
            .collect();
        messages.sort_by_key(|m| match m.kind {
            kind::MAC_INFO => 0,
            kind::APP_LIST => 1,
            kind::TEXT_FOCUS => 2,
            kind::CURSOR_SHAPE => 3,
            _ => 4,
        });
        messages.into()
    }
    /// Do not advance the per-device epoch or consume startup APP_LIST while
    /// the final writer would withhold it. Called by the upkeep tick.
    fn upkeep_initial(
        &self,
        epoch: &mut u64,
        initial: &mut VecDeque<Message>,
        text_focus: bool,
    ) -> Option<(bool, VecDeque<Message>)> {
        if self.lock_snapshot().reading.locked() || self.waiting_for_unlock_catalog() {
            return None;
        }
        let current = self.catalog_revision.load(Ordering::Acquire);
        let changed = *epoch != current;
        if changed {
            *epoch = current;
            *initial = self.initial_state(text_focus);
        }
        Some((changed, std::mem::take(initial)))
    }
    pub fn remove_device(&self, fingerprint: &str) -> Result<()> {
        let mut identity = self.identity.lock().unwrap();
        let previous = identity.devices.clone();
        identity.devices.retain(|d| d.fingerprint != fingerprint);
        if let Err(e) = identity.save_devices() {
            identity.devices = previous;
            return Err(e);
        }
        drop(identity);
        self.closing.send_modify(|n| *n += 1);
        tracing::info!("paired device removed");
        Ok(())
    }
    /// Settings' Rename: this PC's own name for a paired device, cleaned as a pairing's name is.
    pub fn rename_device(&self, fingerprint: &str, name: &str) -> Result<()> {
        let name = pairing::safe_text(name, 64);
        ensure!(!name.is_empty(), "Type a name for this device");
        let mut identity = self.identity.lock().unwrap();
        let previous = identity.devices.clone();
        let Some(device) = identity.devices.iter_mut().find(|d| d.fingerprint == fingerprint) else {
            anyhow::bail!("This device is no longer paired");
        };
        device.name = name;
        if let Err(e) = identity.save_devices() {
            identity.devices = previous;
            return Err(e);
        }
        tracing::info!("paired device renamed");
        Ok(())
    }
    /// Settings' Disconnect: every session of this paired device ends with goodbye "disconnected" (no reconnect by
    /// itself); it stays paired. Returns how many sessions it had.
    pub fn disconnect_device(&self, fingerprint: &str) -> usize {
        let ids: Vec<usize> =
            self.controls.lock().unwrap().iter().filter(|(_, (k, _))| k == fingerprint).map(|(id, _)| *id).collect();
        self.dismissed.lock().unwrap().extend(ids.iter().copied());
        if !ids.is_empty() {
            self.closing.send_modify(|n| *n += 1);
        }
        tracing::info!(sessions = ids.len(), "paired device disconnected");
        ids.len()
    }
    /// The paired keys with a session now.
    pub fn connected_keys(&self) -> std::collections::HashSet<String> {
        self.controls.lock().unwrap().values().map(|(k, _)| k.clone()).collect()
    }
    /// What every connected device watches: a window's title, "Desktop", or `None` before one is chosen.
    pub fn watching(&self) -> Option<String> {
        match self.desired.lock().unwrap().source {
            StreamSource::Window { id } => Some(
                self.catalog.borrow().iter().find(|w| w.id == id).map_or_else(|| "a window".into(), |w| w.title.clone()),
            ),
            StreamSource::Desktop {} => Some("Desktop".into()),
            StreamSource::None {} => None,
        }
    }
    fn dismissed(&self, session: usize) -> bool {
        self.dismissed.lock().unwrap().contains(&session)
    }
    pub fn publish(&self, key: &str, message: Message) {
        if message.payload.len() > crate::stage2::CONTROL_CAP {
            return;
        }
        let mut state = if key.starts_with("app-icon:") {
            self.icons.lock().unwrap()
        } else {
            self.state.lock().unwrap()
        };
        if state.get(key).is_some_and(|m| m.payload == message.payload) {
            return;
        }
        let total: usize = state.values().map(|m| m.payload.len()).sum();
        if total - state.get(key).map_or(0, |m| m.payload.len()) + message.payload.len()
            > 16 * 1024 * 1024
        {
            return;
        }
        state.insert(key.into(), message.clone());
        drop(state);
        let _ = self.events.send(message);
    }
    pub fn next_display(&self) {
        #[cfg(windows)]
        {
            let mut intent = self.restore.lock().unwrap();
            if self.lock_snapshot().reading.protected() {
                return;
            }
            crate::displays::next();
            tracing::info!(
                display = crate::displays::selected_index() + 1,
                "desktop display selected"
            );
            let source = self.desired.lock().unwrap().source;
            if matches!(source, StreamSource::Desktop {}) {
                let source = intent.pick(source, Reading::Unlocked);
                let _ = self.restart_with_focus(source, true);
            } else {
                self.catalog.send_modify(|_| {});
            }
        }
    }
    pub fn select(&self, source: StreamSource) {
        if let Err(error) = self.try_select(source) {
            tracing::error!("source placement queue: {error:#}");
        }
    }
    fn clear_source(&self) -> Result<()> {
        let mut intent = self.restore.lock().unwrap();
        if self.has_sessions() {
            return Ok(());
        }
        intent.clear();
        self.desired.lock().unwrap().viewport_received = false;
        self.restart_with_focus(StreamSource::None {}, false)
    }
    fn try_select(&self, source: StreamSource) -> Result<()> {
        self.try_select_at(source, self.lock_snapshot().reading)
    }
    fn try_select_at(&self, source: StreamSource, arrived: Reading) -> Result<()> {
        let mut intent = self.restore.lock().unwrap();
        let reading = self.lock_snapshot().reading;
        let request = match source {
            StreamSource::Window { .. } => LockRequest::PickWindow,
            StreamSource::Desktop {} => LockRequest::PickDesktop,
            StreamSource::None {} => LockRequest::PickNone,
        };
        if lock_policy::decide(request, arrived, reading, true) == Decision::Refuse {
            return Ok(());
        }
        let source = intent.pick(source, reading);
        self.restart_with_focus(source, true)
    }
    pub fn restart(&self, source: StreamSource) -> Result<()> {
        let mut intent = self.restore.lock().unwrap();
        let source = if self.lock_snapshot().reading.locked()
            && matches!(source, StreamSource::Window { .. })
        {
            intent.lock_began(source);
            StreamSource::Desktop {}
        } else {
            source
        };
        self.restart_with_focus(source, false)
    }
    fn restart_with_focus(&self, source: StreamSource, selecting: bool) -> Result<()> {
        #[cfg(not(windows))]
        let _ = selecting;
        let mut d = self.desired.lock().unwrap();
        #[cfg(windows)]
        if let Some(input) = self.input.get() {
            input.fit(
                source,
                d.viewport_received.then(|| d.viewport.clone()),
                if selecting {
                    crate::input_policy::PlacementIntent::Pick
                } else {
                    crate::input_policy::PlacementIntent::Restart
                },
                d.settings.virtual_display && self.lock_snapshot().reading == Reading::Unlocked,
                d.viewport.fps.unwrap_or(60).min(d.settings.max_fps),
                d.generation + 1,
            )?;
        }
        d.source = source;
        d.generation += 1;
        let cleared_running = self.running.lock().unwrap().take().is_some();
        if matches!(source, StreamSource::None {}) {
            self.audio_revision.fetch_add(1, Ordering::AcqRel);
        }
        // Keep desired -> audio lock order, as in activate_audio. Revoke before
        // another thread can publish a picture or activate the new generation.
        self.clear_audio();
        drop(d);
        if cleared_running && let Ok(message) = self.settings_message(None) {
            self.publish("settings", message);
        }
        if matches!(source, StreamSource::None {}) {
            self.bitrate.lock().unwrap().reset();
        }
        self.reset_video_queue();
        self.catalog.send_modify(|_| {});
        Ok(())
    }
    fn reset_video_queue(&self) {
        // Source changes invalidate every queued access unit (PROTOCOL.md 5.2).
        for sink in self.sinks.lock().unwrap().values() {
            let mut q = sink.queue.lock().unwrap();
            q.batches.clear();
            q.waiting = true;
            q.recovery_pending = false;
            q.last_request = None;
            sink.notify.notify_one();
        }
        self.keyframe.store(true, Ordering::Release);
    }
    pub fn set_viewport(&self, viewport: Viewport) -> Result<()> {
        let mut desired = self.desired.lock().unwrap();
        let mut restarted = false;
        let mut cleared_running = false;
        if desired.viewport != viewport || !desired.viewport_received {
            let restart = desired.settings.virtual_display
                && matches!(desired.source, StreamSource::Window { .. });
            #[cfg(windows)]
            if let Some(input) = self.input.get() {
                input.fit(
                    desired.source,
                    Some(viewport.clone()),
                    crate::input_policy::PlacementIntent::Viewport,
                    desired.settings.virtual_display,
                    viewport.fps.unwrap_or(60).min(desired.settings.max_fps),
                    desired.generation + u64::from(restart),
                )?;
            }
            if restart {
                restarted = true;
                desired.generation += 1;
                cleared_running = self.running.lock().unwrap().take().is_some();
                self.clear_audio();
            }
        }
        desired.viewport_received = true;
        desired.viewport = viewport;
        drop(desired);
        if cleared_running && let Ok(message) = self.settings_message(None) {
            self.publish("settings", message);
        }
        if restarted {
            self.reset_video_queue();
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn video(&self, batch: Vec<Message>) {
        let generation = self.desired.lock().unwrap().generation;
        self.video_for_source(batch, generation);
    }
    pub fn video_for_source(&self, batch: Vec<Message>, generation: u64) {
        let d = self.desired.lock().unwrap();
        if d.generation != generation
            || (d.source == (StreamSource::None {}) && !self.lock_snapshot().reading.protected())
            || !batch.iter().any(|m| m.kind == kind::FRAME)
        {
            return;
        }
        self.video_generation.store(generation, Ordering::Release);
        drop(d);
        self.video_at(batch, Instant::now());
    }
    fn video_at(&self, batch: Vec<Message>, now: Instant) {
        let mut recovery = false;
        let mut congested = false;
        for sink in self.sinks.lock().unwrap().values() {
            recovery |= sink.push_at(batch.clone(), now);
            let q = sink.queue.lock().unwrap();
            congested |= q.batches.len() >= 8 || q.recovery_pending || recovery;
        }
        if recovery {
            self.keyframe.store(true, Ordering::Release);
        }
        if congested {
            let desired = self.desired.lock().unwrap().settings.bitrate;
            let mut rate = self.bitrate.lock().unwrap();
            let before = rate.bitrate(desired);
            rate.congested(desired, now);
            let bitrate = rate.bitrate(desired);
            if before != bitrate {
                tracing::info!(
                    bitrate,
                    "video queue congested; dropping dependent frames and requesting recovery"
                );
            }
        }
    }
    pub fn encode_bitrate(&self) -> u32 {
        let desired = self.desired.lock().unwrap().settings.bitrate;
        self.bitrate.lock().unwrap().bitrate(desired)
    }
    pub fn apply_settings(&self, change: &ChangeSettings) {
        let (before, after, restart) = {
            let mut d = self.desired.lock().unwrap();
            let before = d.settings.bitrate;
            let audio_before = d.settings.send_audio;
            let virtual_before = d.settings.virtual_display;
            let fps_before = d.settings.max_fps;
            d.settings.apply(change);
            if audio_before != d.settings.send_audio {
                self.audio_revision.fetch_add(1, Ordering::AcqRel);
                self.clear_audio();
            }
            (
                before,
                d.settings.bitrate,
                (virtual_before != d.settings.virtual_display
                    || (d.settings.virtual_display && fps_before != d.settings.max_fps))
                    .then_some(d.source),
            )
        };
        if let Some(source) = restart
            && let Err(e) = self.restart(source)
        {
            tracing::warn!("settings restart: {e:#}");
        }
        if before != after {
            tracing::info!(bitrate = after, "host bitrate cap changed");
        }
        if change.bitrate.is_some() {
            self.bitrate.lock().unwrap().reset();
        }
    }
    /// A change made in Settings on this PC: applied, saved, and sent to connected devices.
    pub fn change_settings_here(&self, change: ChangeSettings) -> Result<()> {
        self.change_settings(&change)?;
        if let Ok(message) = self.settings_message(None) {
            self.publish("settings", message);
        }
        Ok(())
    }
    /// Virtual Display: (available, on now, note).
    pub fn virtual_status(&self) -> (bool, bool, Option<String>) {
        self.virtual_status.lock().unwrap().clone()
    }
    /// Applies a change and saves it, as one step against the away quality's switch.
    pub fn change_settings(&self, change: &ChangeSettings) -> Result<()> {
        let _switch = self.away_switch.lock().unwrap();
        self.apply_settings(change);
        self.persist_quality()
    }
    /// Saves the home quality in settings.json, whichever streams now, and the away quality in app.json.
    pub fn persist_settings(&self) -> Result<()> {
        let _switch = self.away_switch.lock().unwrap();
        self.persist_quality()
    }
    /// `persist_settings` for a caller already holding `away_switch`, so the two pairs are read as one.
    fn persist_quality(&self) -> Result<()> {
        let _write = self.settings_write.lock().unwrap();
        let quality = *self.quality.lock().unwrap();
        let mut settings = self.desired.lock().unwrap().settings.clone();
        let away = if quality.away_active {
            let away = (settings.bitrate, settings.capture_scale);
            (settings.bitrate, settings.capture_scale) = (quality.bitrate, quality.capture_scale);
            away
        } else {
            (quality.bitrate, quality.capture_scale)
        };
        let directory = self.identity.lock().unwrap().directory.clone();
        identity::atomic_write(
            &directory.join("settings.json"),
            &serde_json::to_vec_pretty(&settings)?,
        )?;
        let mut app = crate::launch::AppSettings::load(&directory);
        if (app.away_bitrate, app.away_capture_scale) != away {
            (app.away_bitrate, app.away_capture_scale) = away;
            app.save(&directory)?;
        }
        Ok(())
    }
    /// (away streaming now, the home quality, the away quality).
    pub fn qualities(&self) -> (bool, Pair, Pair) {
        let quality = *self.quality.lock().unwrap();
        let now = {
            let s = &self.desired.lock().unwrap().settings;
            (s.bitrate, s.capture_scale)
        };
        let other = (quality.bitrate, quality.capture_scale);
        if quality.away_active { (true, other, now) } else { (false, now, other) }
    }
    /// Settings on this PC: the home (`away` false) or away quality. The one streaming now changes at once and
    /// reaches devices; the other is kept for when it streams.
    pub fn set_quality(&self, away: bool, bitrate: Option<u32>, capture_scale: Option<f64>) -> Result<()> {
        let _switch = self.away_switch.lock().unwrap();
        if self.quality.lock().unwrap().away_active == away {
            self.apply_settings(&ChangeSettings { bitrate, capture_scale, ..Default::default() });
            self.persist_quality()?;
            drop(_switch);
            if let Ok(message) = self.settings_message(None) {
                self.publish("settings", message);
            }
            return Ok(());
        }
        {
            let mut quality = self.quality.lock().unwrap();
            if let Some(b) = bitrate {
                quality.bitrate = b.clamp(500_000, 150_000_000);
            }
            if let Some(s) = capture_scale.filter(|s| (0.5..=2.).contains(s)) {
                quality.capture_scale = s;
            }
        }
        self.persist_quality()
    }
    /// A session said HELLO: counted for privacy and the away quality before its catalog and settings go out.
    pub fn arrive(&self, id: usize, away: bool) {
        self.presence.lock().unwrap().arrive(id, away);
        self.update_away();
    }
    pub fn depart(&self, id: usize, departure: crate::privacy::Departure) {
        self.presence.lock().unwrap().depart(id, departure);
        self.update_away();
    }
    /// Streams the away quality while every connected device is away from home, the home one otherwise.
    fn update_away(&self) {
        let _switch = self.away_switch.lock().unwrap();
        let devices = self.presence.lock().unwrap().away();
        let current = self.quality.lock().unwrap().away_active;
        let wanted = crate::privacy::away_wanted(&devices, current);
        if wanted == current {
            return;
        }
        let now = {
            let s = &self.desired.lock().unwrap().settings;
            (s.bitrate, s.capture_scale)
        };
        let next = {
            let mut quality = self.quality.lock().unwrap();
            let next = (quality.bitrate, quality.capture_scale);
            (quality.bitrate, quality.capture_scale) = now;
            quality.away_active = wanted;
            next
        };
        self.apply_settings(&ChangeSettings { bitrate: Some(next.0), capture_scale: Some(next.1), ..Default::default() });
        if wanted {
            tracing::info!(
                "Away from home: every connected device is away; streaming at {} ({} Mbps). The home quality stays {}.",
                quality_title(next),
                next.0 / 1_000_000,
                quality_title(now)
            );
        } else {
            tracing::info!("Home quality again: a device connected at home; streaming at {}.", quality_title(next));
        }
        if let Ok(message) = self.settings_message(None) {
            self.publish("settings", message);
        }
    }
    pub fn privacy_config(&self) -> crate::privacy::Config {
        self.privacy.lock().unwrap().clone()
    }
    /// Settings › Screen & Lock: applied by the privacy thread within its next beat, and saved in app.json.
    pub fn set_privacy(&self, change: impl FnOnce(&mut crate::privacy::Config)) -> Result<()> {
        let _write = self.settings_write.lock().unwrap();
        let config = {
            let mut config = self.privacy.lock().unwrap();
            change(&mut config);
            config.clone()
        };
        let directory = self.identity.lock().unwrap().directory.clone();
        let mut app = crate::launch::AppSettings::load(&directory);
        app.privacy = config;
        app.save(&directory)
    }
    pub fn door_config(&self) -> crate::door::Config {
        self.door.lock().unwrap().clone()
    }
    /// Settings changes the door: saved in app.json, then every session is judged again (a device the door no longer
    /// serves gets its goodbye), and the listener moves to a new port at its next tick.
    pub fn set_door(&self, change: impl FnOnce(&mut crate::door::Config)) -> Result<()> {
        let _write = self.settings_write.lock().unwrap();
        let mut next = self.door_config();
        change(&mut next);
        let next = next.clamped();
        let directory = self.identity.lock().unwrap().directory.clone();
        let mut app = crate::launch::AppSettings::load(&directory);
        app.door = Some(next.clone());
        app.save(&directory)?;
        let old = std::mem::replace(&mut *self.door.lock().unwrap(), next.clone());
        if old != next {
            tracing::info!(
                require_pairing = next.require_pairing,
                remote_access = next.remote_access,
                port = next.remote_port,
                internet = next.internet_access,
                "door settings changed"
            );
            self.closing.send_modify(|n| *n += 1);
        }
        Ok(())
    }
    pub fn door_note(&self) -> Option<String> {
        self.door_note.lock().unwrap().clone()
    }
    pub fn set_door_note(&self, note: Option<String>) {
        *self.door_note.lock().unwrap() = note;
    }
    pub fn curtain_note(&self) -> Option<String> {
        self.curtain_note.lock().unwrap().clone()
    }
    pub fn set_curtain_note(&self, note: Option<String>) {
        *self.curtain_note.lock().unwrap() = note;
    }
    /// The names of the devices recording the stream now, in the order they connected.
    pub fn recording_names(&self) -> Vec<String> {
        let recording = self.recording.lock().unwrap();
        let connected = self.connected.lock().unwrap();
        let mut ids: Vec<usize> = recording.iter().filter(|(_, l)| l.recording).map(|(id, _)| *id).collect();
        ids.sort();
        ids.iter().filter_map(|id| connected.get(id).cloned()).collect()
    }
    /// The paired keys of the devices recording the stream now.
    pub fn recording_keys(&self) -> std::collections::HashSet<String> {
        let recording = self.recording.lock().unwrap();
        let controls = self.controls.lock().unwrap();
        recording
            .iter()
            .filter(|(_, l)| l.recording)
            .filter_map(|(id, _)| controls.get(id).map(|(key, _)| key.clone()))
            .collect()
    }
    /// "‹iPad› is recording the stream." while a device records, for the tray and its flyout.
    pub fn recording_notice(&self) -> Option<String> {
        crate::recording::notice(&self.recording_names())
    }
    fn recording_line(&self, session: usize, line: Option<crate::recording::Line>) {
        if let Some(line) = line {
            let device = self.connected.lock().unwrap().get(&session).cloned().unwrap_or_else(|| "A device".into());
            tracing::info!(session, "{}", crate::recording::text(line, &device));
        }
    }
    pub fn client_stats(&self, session: usize, stats: &ClientStats) {
        let line = self
            .recording
            .lock()
            .unwrap()
            .entry(session)
            .or_default()
            .report(stats.recording == Some(true), monotonic());
        self.recording_line(session, line);
        let desired = self.desired.lock().unwrap().settings.bitrate;
        let mut rate = self.bitrate.lock().unwrap();
        let before = rate.bitrate(desired);
        let mut samples = self.stats.lock().unwrap();
        let sample = samples.entry(session).or_default();
        let behind = sample.sample(
            desired,
            stats.frame_age_ms,
            stats.frame_age_max_ms,
            stats.rtt_ms,
            stats.rtt_max_ms,
            Instant::now(),
        );
        if behind {
            rate.congested(desired, Instant::now());
        }
        let after = rate.bitrate(desired);
        if after != before {
            tracing::info!(bitrate = after, "bitrate step from client stats");
        }
    }
    pub fn poll_recovery(&self) {
        self.poll_recovery_at(Instant::now());
    }
    fn poll_recovery_at(&self, now: Instant) {
        let mut blocked = false;
        for sink in self.sinks.lock().unwrap().values() {
            let mut q = sink.queue.lock().unwrap();
            if q.request_recovery(now) {
                self.keyframe.store(true, Ordering::Release);
            }
            blocked |= q.waiting || q.batches.len() >= 8;
        }
        if !blocked {
            let desired = self.desired.lock().unwrap().settings.bitrate;
            let mut rate = self.bitrate.lock().unwrap();
            let before = rate.bitrate(desired);
            rate.recover(desired, now);
            if before != rate.bitrate(desired) {
                tracing::info!(
                    bitrate = rate.bitrate(desired),
                    "bitrate step after recovery"
                );
                self.keyframe.store(true, Ordering::Release);
            }
        }
    }
    /// Pause encoder submission rather than discarding protected keyframes on a slow link.
    pub fn video_backed_up(&self) -> bool {
        self.sinks.lock().unwrap().values().any(|sink| {
            sink.queue
                .lock()
                .unwrap()
                .batches
                .iter()
                .filter(|b| b.iter().any(|m| m.kind == kind::FRAME && m.keyframe))
                .count()
                >= 4
        })
    }
    pub fn catalog_message(&self) -> Result<Message> {
        #[cfg(windows)]
        let displays = crate::displays::list();
        let windows = self.catalog.borrow().clone();
        Message::json(
            kind::WINDOW_LIST,
            &WindowList {
                mac_name: self.name.clone(),
                windows,
                active: self.desired.lock().unwrap().source,
                protocol: 1,
                host_version: env!("CARGO_PKG_VERSION").into(),
                clipboard: Some(2),
                recordings: Some(crate::recording::GENERATION),
                gestures: cfg!(windows).then_some(crate::payloads::TrackpadGesture::GENERATION),
                pinch: cfg!(windows).then_some(1),
                pencil: cfg!(windows).then_some(crate::payloads::PenInput::GENERATION),
                files: self.files.get().map(|_| {
                    if !self.files_share.load(Ordering::Acquire) {
                        0
                    } else if cfg!(windows) {
                        crate::files::GIVES
                    } else {
                        crate::files::TAKES
                    }
                }),
                locked: None,
                off_console: None,
                desktop_display_names: Some({
                    #[cfg(windows)]
                    {
                        displays.iter().map(|d| d.name.clone()).collect()
                    }
                    #[cfg(not(windows))]
                    {
                        vec![]
                    }
                }),
                desktop_displays: Some({
                    #[cfg(windows)]
                    {
                        displays.len().max(1)
                    }
                    #[cfg(not(windows))]
                    {
                        1
                    }
                }),
                desktop_display: Some({
                    #[cfg(windows)]
                    {
                        crate::displays::index_for(displays.len()) + 1
                    }
                    #[cfg(not(windows))]
                    {
                        1
                    }
                }),
            }
            .gated(
                if self.waiting_for_unlock_catalog() && !self.lock_snapshot().reading.locked() {
                    Reading::ScreenLocked
                } else {
                    self.lock_snapshot().reading
                },
            ),
        )
    }
    pub fn clear_audio(&self) {
        *self.audio_epoch.lock().unwrap() = None;
        for sink in self.audio_sinks.lock().unwrap().values() {
            sink.clear();
        }
    }
    pub fn audio_requested(&self) -> bool {
        let d = self.desired.lock().unwrap();
        self.audio_requested_for(&d)
    }
    fn audio_requested_for(&self, d: &Desired) -> bool {
        !self.lock_snapshot().reading.protected()
            && crate::audio::should_send(
                d.settings.send_audio,
                d.source != (StreamSource::None {}) && self.has_sessions(),
                !self.audio_sinks.lock().unwrap().is_empty(),
                self.shutdown.load(Ordering::Acquire),
            )
    }
    pub fn audio_wanted(&self) -> bool {
        let d = self.desired.lock().unwrap();
        self.audio_requested_for(&d)
            && self.video_generation.load(Ordering::Acquire) == d.generation
    }
    pub fn activate_audio(&self, generation: u64, revision: usize, epoch: u16) -> bool {
        let d = self.desired.lock().unwrap();
        if d.generation != generation
            || self.audio_revision.load(Ordering::Acquire) != revision
            || !self.audio_requested_for(&d)
            || self.video_generation.load(Ordering::Acquire) != d.generation
        {
            return false;
        }
        *self.audio_epoch.lock().unwrap() = Some(epoch);
        true
    }
    pub fn audio_packets(&self, epoch: u16, format: &Message, packet: Message) {
        if !self.audio_wanted() || *self.audio_epoch.lock().unwrap() != Some(epoch) {
            return;
        }
        for sink in self.audio_sinks.lock().unwrap().values() {
            sink.push(epoch, format, packet.clone());
        }
    }
    pub fn set_audio_note(&self, note: Option<String>) {
        let mut old = self.audio_note.lock().unwrap();
        if *old == note {
            return;
        }
        *old = note;
        drop(old);
        if let Ok(message) = self.settings_message(None) {
            self.publish("settings", message);
        }
    }
    /// True when the user turned Virtual Display on but this PC cannot provide it.
    pub fn virtual_display_missing(&self) -> bool {
        self.desired.lock().unwrap().settings.virtual_display
            && !self.virtual_status.lock().unwrap().0
    }
    pub fn set_virtual_status(&self, available: bool, on: bool, note: Option<String>) {
        let status = (available, on, note);
        let mut old = self.virtual_status.lock().unwrap();
        if *old == status {
            return;
        }
        *old = status;
        drop(old);
        if let Ok(message) = self.settings_message(None) {
            self.publish("settings", message);
        }
    }
    pub fn set_running(&self, generation: u64, stream: Option<RunningStream>) {
        let desired = self.desired.lock().unwrap();
        if desired.generation != generation {
            return;
        }
        let mut old = self.running.lock().unwrap();
        if *old == stream {
            return;
        }
        *old = stream;
        drop(old);
        drop(desired);
        if let Ok(message) = self.settings_message(None) {
            self.publish("settings", message);
        }
    }
    fn settings_message(&self, answering: Option<u64>) -> Result<Message> {
        let mut settings =
            HostSettings::new(self.desired.lock().unwrap().settings.clone(), answering);
        if settings.settings.send_audio {
            settings.audio_note = self.audio_note.lock().unwrap().clone();
        }
        let status = self.virtual_status.lock().unwrap();
        settings.virtual_display_available = status.0;
        settings.virtual_display_note = status.2.clone();
        settings.stream = self.running.lock().unwrap().clone().map(|mut s| {
            s.on_virtual_display = status.1;
            s
        });
        Message::json(kind::HOST_SETTINGS, &settings)
    }
    pub fn waiting_for_unlock_catalog(&self) -> bool {
        self.unlock_pending.lock().unwrap().is_some()
    }
    pub fn lock_snapshot(&self) -> Snapshot {
        *self.gate.lock().unwrap()
    }
    pub fn session_paired(&self, session: usize) -> bool {
        let fp = self
            .controls
            .lock()
            .unwrap()
            .get(&session)
            .map(|(fp, _)| fp.clone());
        fp.is_some_and(|fp| {
            self.identity
                .lock()
                .unwrap()
                .devices
                .iter()
                .any(|d| d.fingerprint == fp)
        })
    }
    pub fn refuse(&self, kind: u8) {
        let mut times = self.refused.lock().unwrap();
        if times
            .get(&kind)
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(60))
        {
            times.insert(kind, Instant::now());
            tracing::info!(
                kind,
                "Locked: refused a device request; the PC is locked or on its secure desktop."
            );
        }
    }
    pub fn set_lock_reading(&self, reading: Reading) {
        let initial;
        {
            // Remember the source under the same intent lock as picks, before a
            // peer can observe the new reading and submit a newer pick.
            let mut restore = self.restore.lock().unwrap();
            initial = !self.lock_established.swap(true, Ordering::AcqRel);
            let source = self.desired.lock().unwrap().source;
            let mut gate = self.gate.lock().unwrap();
            if gate.reading == reading && !initial {
                return;
            }
            let old = gate.reading;
            if reading == Reading::Unlocked {
                *self.unlock_pending.lock().unwrap() =
                    Some((restore.revision(), restore.pending()));
            }
            if reading.locked() || old.locked() {
                self.catalog_revision.fetch_add(1, Ordering::AcqRel);
            }
            gate.reading = reading;
            gate.epoch += 1;
            drop(gate);
            if reading.locked() && (!old.locked() || initial) {
                restore.lock_began(source);
            }
        }
        self.reset_video_queue();
        self.clear_audio();
        self.audio_revision.fetch_add(1, Ordering::AcqRel);
        if reading.locked() {
            self.media
                .lock()
                .unwrap()
                .retain(|_, m| m.kind != kind::THUMBNAIL);
        }
        match reading {
            Reading::Unlocked if initial => {}
            Reading::ScreenLocked => tracing::info!(
                "Locked: this PC's screen is locked; devices see only its lock screen, and only a paired device types at it."
            ),
            Reading::OffConsole => tracing::info!(
                "Locked: another session, or nobody, is on this PC's console; devices see none of this session and no device input is posted."
            ),
            Reading::Unlocked => tracing::info!(
                "Unlocked: this PC's screen is unlocked; devices see its windows again."
            ),
            Reading::SecureDesktop => tracing::info!(
                "Secure desktop: devices see the PC's secure desktop; only a paired device types at it."
            ),
        }
        if reading != Reading::Unlocked {
            self.catalog.send_modify(|_| {});
        }
    }
    /// Called after a fresh catalog read; the intent revision protects a newer pick.
    pub fn reconcile_lock(&self, listed: &[u32]) {
        self.reconcile_lock_at(listed, self.lock_snapshot());
    }
    pub fn reconcile_lock_at(&self, listed: &[u32], expected: Snapshot) {
        let mut intent = self.restore.lock().unwrap();
        if self.lock_snapshot() != expected {
            return;
        }
        let reading = expected.reading;
        if reading.locked() {
            if self.has_sessions()
                && matches!(
                    self.desired.lock().unwrap().source,
                    StreamSource::Window { .. }
                )
            {
                let _ = self.restart_with_focus(StreamSource::Desktop {}, false);
            }
            return;
        }
        if reading != Reading::Unlocked {
            return;
        }
        let pending = *self.unlock_pending.lock().unwrap();
        if let Some((revision, was_locked)) = pending {
            if self.lock_snapshot().reading.protected() {
                return;
            }
            if intent.revision() == revision && self.has_sessions() {
                // Commit restoration only when placement succeeds, keeping the encoder
                // behind the catalog barrier throughout the source change.
                let mut next_intent = intent.clone();
                let next = if was_locked {
                    next_intent.after_unlock(listed, revision)
                } else {
                    Some(self.desired.lock().unwrap().source)
                };
                if let Some(next) = next {
                    if self.restart_with_focus(next, false).is_err() {
                        return;
                    }
                    *intent = next_intent;
                }
            }
            *self.unlock_pending.lock().unwrap() = None;
            self.catalog.send_modify(|_| {});
        }
    }

    pub fn request_kind(&self, msg: &Message) -> LockRequest {
        match msg.kind {
            kind::SELECT_SOURCE => match serde_json::from_slice(&msg.payload) {
                Ok(StreamSource::Window { .. }) => LockRequest::PickWindow,
                Ok(StreamSource::Desktop {}) => LockRequest::PickDesktop,
                _ => LockRequest::PickNone,
            },
            kind::NEXT_DISPLAY => LockRequest::NextDisplay,
            kind::LAUNCH_APP => LockRequest::Launch,
            kind::WINDOW_COMMAND => LockRequest::WindowCommand,
            kind::PRESS_MENU_ITEM => LockRequest::Menu,
            kind::FETCH_MENU => {
                if serde_json::from_slice::<serde_json::Value>(&msg.payload)
                    .is_ok_and(|v| v.get("id").is_some_and(|id| !id.is_null()))
                {
                    LockRequest::Menu
                } else {
                    LockRequest::Other
                }
            }
            kind::GESTURE => LockRequest::Gesture,
            kind::PEN => LockRequest::Input {
                lets_go: serde_json::from_slice::<crate::payloads::PenInput>(&msg.payload)
                    .is_ok_and(|p| crate::pen::lets_go(&p)),
            },
            kind::CLIPBOARD => {
                if serde_json::from_slice::<serde_json::Value>(&msg.payload).is_ok_and(|v| {
                    v.get("text").is_some_and(|s| !s.is_null())
                        || v.get("image").is_some_and(|s| !s.is_null())
                }) {
                    LockRequest::ClipboardText
                } else {
                    LockRequest::Other
                }
            }
            kind::INPUT => LockRequest::Input {
                lets_go: serde_json::from_slice::<InputEvent>(&msg.payload)
                    .is_ok_and(|e| crate::input_policy::allowed_without_source(&e)),
            },
            _ => LockRequest::Other,
        }
    }
    pub fn locked_menu(&self, request: &Message) -> Result<Message> {
        let v: serde_json::Value = serde_json::from_slice(&request.payload)?;
        Message::json(
            kind::MAC_MENU,
            &serde_json::json!({"version":0,"answering":v["token"],"menus":[],"pressed":false,"note":"The PC is locked."}),
        )
    }
    /// The single outgoing gate, immediately before every session socket write.
    /// It also sanitizes lists/menu replies already queued before a transition.
    pub fn outgoing(&self, mut msg: Message) -> Option<Message> {
        let gate = self.lock_snapshot();
        if !gate.reading.locked()
            && self.waiting_for_unlock_catalog()
            && matches!(
                msg.kind,
                kind::WINDOW_LIST | kind::APP_LIST | kind::APP_ICON | kind::THUMBNAIL
            )
        {
            return None;
        }
        if matches!(msg.kind, kind::FRAME | kind::PARAMETER_SETS) {
            if !gate.allows_video(msg.video) {
                return None;
            }
        } else if lock_policy::withheld(msg.kind, Picture::Source, gate.reading) {
            return None;
        }
        if msg.kind == crate::files::FILE_TRANSFER
            && gate.reading.protected()
            && !crate::files::Transfer::parse(&msg.payload).is_some_and(|t| t.passes_locked())
        {
            return None;
        }
        if msg.kind == kind::WINDOW_LIST {
            let mut list: WindowList = serde_json::from_slice(&msg.payload).ok()?;
            if !gate.reading.locked()
                && !self.waiting_for_unlock_catalog()
                && list.locked == Some(true)
            {
                return self.catalog_message().ok();
            }
            list = list.gated(
                if self.waiting_for_unlock_catalog() && !gate.reading.locked() {
                    Reading::ScreenLocked
                } else {
                    gate.reading
                },
            );
            msg.payload = serde_json::to_vec(&list).ok()?;
        }
        if msg.kind == kind::MAC_MENU && gate.reading.protected() {
            let v: serde_json::Value = serde_json::from_slice(&msg.payload).ok()?;
            msg.payload=serde_json::to_vec(&serde_json::json!({"version":0,"answering":v["answering"],"menus":[],"pressed":false,"note":"The PC is locked."})).ok()?;
        }
        Some(msg)
    }
    /// What `pair` prints for a person: the code, the address and the link. It never goes to the log, and the
    /// host itself never prints it: an app-launched host's stdout can be `host.log` (`launch::free_console`).
    pub fn open_pairing(&self, addresses: &[String]) -> Result<String> {
        let open = self.open_pairing_window(addresses)?;
        let text = format!(
            "Pairing open for 5 minutes\nCode: {}\nAddress: {}\n{}\n",
            sill_viewer::design::group_code(&open.code),
            open.address,
            open.link
        );
        Ok(text)
    }
    /// Opens a five-minute pairing window and returns what a person needs to pair.
    pub fn open_pairing_window(&self, addresses: &[String]) -> Result<OpenPairing> {
        let fingerprint = self.identity.lock().unwrap().fingerprint;
        let w = PairingWindow::new(&fingerprint);
        let port = self.port.load(Ordering::Acquire);
        // Only addresses a device can reach now: this PC's VPN addresses wait for Remote access.
        let door = self.door_config();
        let addresses: Vec<String> = addresses
            .iter()
            .filter(|a| a.parse().is_ok_and(|ip| door.admits(crate::door::own_origin(ip))))
            .cloned()
            .collect();
        let open = OpenPairing {
            code: w.code.clone(),
            address: format!(
                "{}:{port}",
                crate::stage2::address_literal(
                    addresses
                        .first()
                        .map(String::as_str)
                        .unwrap_or("unavailable")
                )
            ),
            link: w.link_on(&fingerprint, &self.name, &addresses, port),
        };
        *self.pairing.lock().unwrap() = Some(w);
        tracing::info!("pairing started: window open for 5 minutes");
        Ok(open)
    }
}
pub struct OpenPairing {
    pub code: String,
    pub address: String,
    pub link: String,
}
/// The door's listeners on one port: IPv4, and IPv6 where this PC has it.
async fn bind(port: u16) -> std::io::Result<(TcpListener, Option<TcpListener>)> {
    let v4 = TcpListener::bind(("0.0.0.0", port)).await?;
    let v6 = socket2::Socket::new(socket2::Domain::IPV6, socket2::Type::STREAM, Some(socket2::Protocol::TCP))
        .and_then(|socket| {
            socket.set_only_v6(true)?;
            socket.set_nonblocking(true)?;
            socket.bind(&std::net::SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, port)).into())?;
            socket.listen(128)?;
            TcpListener::from_std(socket.into())
        })
        .ok();
    tracing::info!("Listening on 0.0.0.0:{port}; IPv6={}", v6.is_some());
    Ok((v4, v6))
}
fn busy_note(wanted: u16, port: u16) -> String {
    format!("Port {wanted} is in use by another app, so Palmstation still listens on port {port}. Palmstation tries again every 30 seconds.")
}
/// Windows Firewall's Sill rule follows the port: the service (LocalSystem) rewrites it for the installed host.
/// A note when it couldn't; none when it did, or when the installed rule already allows this port.
async fn follow_firewall(port: u16) -> Option<String> {
    #[cfg(windows)]
    {
        if tokio::task::spawn_blocking(crate::install::firewall_port).await.ok().flatten() == Some(port) {
            return None;
        }
        let answer = tokio::time::timeout(
            Duration::from_secs(5),
            crate::service::exchange(&crate::service::Request::Firewall { port }),
        )
        .await;
        match answer {
            Ok(Ok(r)) if r.ok && r.note.is_none() => {
                tracing::info!(port, "firewall rule follows the port");
                None
            }
            Ok(Ok(r)) => Some(r.note.unwrap_or_else(|| "the Palmstation service refused".into())),
            Ok(Err(e)) => Some(format!("{e:#}")),
            Err(_) => Some("the Palmstation service didn\u{2019}t answer".into()),
        }
        .map(|why| {
            tracing::warn!(port, "firewall rule: {why}");
            format!("Windows Firewall may block port {port}: Palmstation couldn\u{2019}t update its rule ({why}).")
        })
    }
    #[cfg(not(windows))]
    {
        let _ = port;
        None
    }
}
pub async fn listen(host: Arc<Host>) -> Result<()> {
    let config = tls::config(&host.identity.lock().unwrap())?;
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let chosen = host.door_config().remote_port;
    // A port that couldn't be bound yet, and when it was last tried.
    let mut retry: Option<(u16, Instant)> = None;
    // A chosen port another app took while Sill was off: listen on 7455 so Settings stays open to change it, and
    // keep trying the chosen one.
    let (mut port, (mut listener, mut ipv6)) = match bind(chosen).await {
        Ok(bound) => (chosen, bound),
        Err(e) if chosen != crate::door::DEFAULT_PORT => {
            tracing::warn!(port = chosen, "door port unavailable at start: {e}");
            retry = Some((chosen, Instant::now()));
            let port = crate::door::DEFAULT_PORT;
            let bound = bind(port)
                .await
                .with_context(|| format!("TCP {port} is occupied; use 'pair' to open pairing on the running host"))?;
            (port, bound)
        }
        Err(e) => {
            return Err(anyhow::Error::from(e))
                .with_context(|| format!("TCP {chosen} is occupied; use 'pair' to open pairing on the running host"));
        }
    };
    host.port.store(port, Ordering::Release);
    host.set_door_note(match retry {
        Some(_) => Some(busy_note(chosen, port)),
        None => follow_firewall(port).await,
    });
    // This PC's own addresses for judging a source, refreshed at most every 5 seconds.
    let mut own: (Vec<std::net::IpAddr>, Option<Instant>) = (vec![], None);
    // Refused sources since the last log line, which is written at most every 10 seconds.
    let mut refused: (u32, Option<Instant>) = (0, None);
    let admission = Arc::new(tokio::sync::Semaphore::new(10));
    #[cfg(windows)]
    let discovery = crate::discovery::Discovery::start(host.clone());
    let mut closing = host.closing.subscribe();
    let mut maintenance = tokio::time::interval(Duration::from_secs(1));
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        #[cfg(windows)]
        if crate::install::stop_requested() {
            host.request_shutdown();
        }
        if host.shutdown.load(Ordering::Acquire) {
            break;
        }
        let incoming = tokio::select! {
            v=listener.accept()=>Some(v),
            v=async {match &ipv6 { Some(l)=>l.accept().await,None=>std::future::pending().await }}=>Some(v),
            _=tokio::signal::ctrl_c()=>{host.request_shutdown(); break;},
            _=closing.changed()=>{if host.shutdown.load(Ordering::Acquire) {break;} None},
            _=maintenance.tick()=>{
                if host.shutdown.load(Ordering::Acquire) { break; }
                {
                    let mut pairing = host.pairing.lock().unwrap();
                    if pairing.as_ref().is_some_and(|w| w.expired(Instant::now())) {
                        *pairing = None;
                        tracing::info!(reason = "expired", "pairing ended");
                    }
                }
                let mut id=host.identity.lock().unwrap();
                match Identity::read_devices(&id.directory) {Ok(devices)=>id.devices=devices,Err(e)=>tracing::warn!("devices reload: {e:#}")}
                let request=id.directory.join("pair.request");
                let requested=request.exists(); if requested {let _=std::fs::remove_file(request);}
                drop(id);
                if requested { let h=host.clone(); tokio::task::spawn_blocking(move || {
                    if let Err(e)=write_pairing_response(&h) {tracing::error!("pairing: {e:#}");}
                }); }
                let wanted = host.door_config().remote_port;
                if wanted == port {
                    retry = None;
                } else if retry.is_none_or(|(p, at)| p != wanted || at.elapsed() >= Duration::from_secs(30)) {
                    // Sessions on the old port keep their connections; they learn the new one from kind 18.
                    match bind(wanted).await {
                        Ok((v4, v6)) => {
                            tracing::info!(from = port, to = wanted, "door moved to a new port");
                            (listener, ipv6, port, retry) = (v4, v6, wanted, None);
                            host.port.store(port, Ordering::Release);
                            host.set_door_note(follow_firewall(port).await);
                        }
                        Err(e) => {
                            tracing::warn!(port = wanted, "door port unavailable: {e}");
                            retry = Some((wanted, Instant::now()));
                            host.set_door_note(Some(busy_note(wanted, port)));
                        }
                    }
                }
                None
            },
            Some(result)=tasks.join_next()=>{if let Err(e)=result {tracing::warn!("connection task: {e}");} None}
        };
        let Some(incoming) = incoming else { continue };
        let (stream, address) = match incoming {
            Ok(connection) => connection,
            Err(e) => {
                tracing::warn!("TCP accept failed; listener remains active: {e}");
                // Back off on resource failures as well as reset half-open connections.
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        // Before TLS, so a source the door doesn't serve gets no byte.
        if own.1.is_none_or(|at| at.elapsed() >= Duration::from_secs(5)) {
            own = (crate::own_ips(), Some(Instant::now()));
        }
        let origin = crate::door::origin_from(address.ip(), &own.0);
        if !host.door_config().admits(origin) {
            refused.0 += 1;
            if refused.1.is_none_or(|at| at.elapsed() >= Duration::from_secs(10)) {
                tracing::info!(peer=%address, ?origin, count=refused.0, "connection refused: Remote access or internet access is off");
                refused = (0, Some(Instant::now()));
            }
            continue;
        }
        let Ok(permit) = admission.clone().try_acquire_owned() else {
            continue;
        };
        let h = host.clone();
        let a = acceptor.clone();
        tasks.spawn(async move {
            let _permit = permit;
            let result = async {
                stream.set_nodelay(true)?;
                socket2::SockRef::from(&stream).set_tcp_keepalive(
                    &socket2::TcpKeepalive::new()
                        .with_time(Duration::from_secs(5))
                        .with_interval(Duration::from_secs(2)),
                )?;
                let mut tls =
                    tokio::time::timeout(Duration::from_secs(4), a.accept(stream)).await??;
                let conn = tls.get_ref().1;
                let cert = conn
                    .peer_certificates()
                    .and_then(|c| c.first())
                    .context("client certificate missing")?;
                let fingerprint = identity::fingerprint(cert.as_ref())?;
                match conn.alpn_protocol() {
                    Some(b"sill-pair/1") => {
                        let msg = tokio::time::timeout(
                            Duration::from_secs(4),
                            Message::read(&mut tls, wire::PAIR_CAP),
                        )
                        .await??;
                        ensure!(
                            msg.kind == kind::PAIR_REQUEST && !msg.payload.is_empty(),
                            "expected PAIR_REQUEST"
                        );
                        let request: PairRequest = serde_json::from_slice(&msg.payload)?;
                        let answer = {
                            let mut id = h.identity.lock().unwrap();
                            let mut pairing = h.pairing.lock().unwrap();
                            let mut answer = pairing.as_mut().map_or_else(
                                || PairResult::failure("closed"),
                                |w| w.exchange(&request, &fingerprint, &id, &h.name, address.ip()),
                            );
                            if answer.ok {
                                let name = pairing::safe_text(&request.name, 64);
                                let model =
                                    request.model.as_ref().map(|s| pairing::safe_text(s, 64));
                                if let Err(e) = id.add_device(
                                    &fingerprint,
                                    if name.is_empty() {
                                        "Device".into()
                                    } else {
                                        name
                                    },
                                    model,
                                ) {
                                    tracing::error!("could not persist pairing: {e:#}");
                                    answer = PairResult::failure("closed");
                                }
                            }
                            if log_pair_result(&answer) {
                                *pairing = None;
                            }
                            answer
                        };
                        tokio::time::timeout(
                            Duration::from_secs(4),
                            Message::json(kind::PAIR_RESULT, &answer)?.write(&mut tls),
                        )
                        .await??;
                        tokio::time::timeout(Duration::from_secs(4), tls.shutdown()).await??;
                    }
                    Some(b"sill/1") => {
                        let paired = h.identity.lock().unwrap().paired(&fingerprint);
                        if !h.door_config().admits_session(origin, paired) {
                            let goodbye = Message::json(kind::GOODBYE, &Goodbye {
                                reason: "removed".into(), message: None, reconnect: false,
                            })?;
                            tokio::time::timeout(Duration::from_secs(4), goodbye.write(&mut tls)).await??;
                            tokio::time::timeout(Duration::from_secs(4), tls.shutdown()).await??;
                            drain_peer(&mut tls).await;
                            tracing::info!(peer=%address, "session closed: unpaired or revoked device (removed)");
                        } else {
                            run_session(h.clone(), tls, fingerprint, address.ip(), paired).await?;
                        }
                    }
                    _ => anyhow::bail!("unsupported ALPN"),
                }
                Ok::<_, anyhow::Error>(())
            }
            .await;
            if let Err(e) = result {
                tracing::warn!(peer=%address,"connection ended: {e:#}");
            }
        });
    }
    host.request_shutdown();
    let _ = tokio::time::timeout(Duration::from_secs(2), async {
        while tasks.join_next().await.is_some() {}
    })
    .await;
    #[cfg(windows)]
    discovery.finish().await;
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    Ok(())
}
/// "Low \u{b7} \u{be}": the presets nearest a quality, as Settings names them.
pub fn quality_title((bitrate, scale): Pair) -> String {
    use sill_viewer::design::{QUALITIES, SCALES};
    let q = QUALITIES.iter().min_by_key(|q| q.1.abs_diff(bitrate)).map_or("", |q| q.0);
    let s = SCALES.iter().min_by(|a, b| (a.1 - scale).abs().total_cmp(&(b.1 - scale).abs())).map_or("", |s| s.0);
    format!("{q} \u{b7} {s}")
}
/// A session a device ended itself (its connection closed cleanly while it was still heard), not one that dropped.
fn departure(result: &Result<()>, last_heard: Duration) -> crate::privacy::Departure {
    use crate::privacy::Departure;
    match result {
        Ok(()) => Departure::Leave,
        Err(e)
            if last_heard < Duration::from_secs(2)
                && e.chain().any(|c| {
                    c.downcast_ref::<std::io::Error>()
                        .is_some_and(|io| io.kind() == std::io::ErrorKind::UnexpectedEof)
                }) =>
        {
            Departure::Leave
        }
        Err(_) => Departure::Drop,
    }
}
/// Ends a session's presence however run_session returns.
struct Arrival {
    host: Arc<Host>,
    id: usize,
    departure: crate::privacy::Departure,
}
impl Drop for Arrival {
    fn drop(&mut self) {
        self.host.depart(self.id, self.departure);
    }
}
/// Logs only the outcome of one pairing attempt; true when it ended the open window (a device paired, five wrong
/// codes, or the five minutes were up).
fn log_pair_result(answer: &PairResult) -> bool {
    match (answer.ok, answer.reason.as_deref()) {
        (true, _) => tracing::info!("pairing ended: device paired"),
        (false, Some(reason @ ("expired" | "stopped"))) => tracing::info!(reason, "pairing ended"),
        (false, reason) => {
            tracing::info!(reason = reason.unwrap_or("unknown"), "pairing attempt refused");
            return false;
        }
    }
    true
}
/// Opens pairing and leaves its text in `pairing.dat` for the `pair` command that asked; returns the text.
pub fn write_pairing_response(host: &Host) -> Result<String> {
    let text = host.open_pairing(&crate::host_addresses())?;
    let path = host.identity.lock().unwrap().directory.join("pairing.dat");
    crate::identity::write_secret(&path, text.as_bytes())?;
    Ok(text)
}

async fn queue_control(sender: &tokio::sync::mpsc::Sender<Message>, msg: Message) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(4), sender.send(msg))
        .await
        .context("control enqueue timed out after 4 s")?
        .context("writer closed control channel")
}
async fn drain_peer(reader: &mut (impl tokio::io::AsyncRead + Unpin)) {
    // PROTOCOL.md 3.5: consume already queued HELLO/PING bytes before TCP close.
    let _ = tokio::time::timeout(Duration::from_millis(250), async {
        let mut bytes = [0u8; 4096];
        while let Ok(n) = reader.read(&mut bytes).await {
            if n == 0 {
                break;
            }
        }
    })
    .await;
}

/// Settings' Disconnect: Android and Apple devices show `message` for a reason they do not know, and wait for a tap.
fn disconnected_message(host_name: &str) -> Result<Message> {
    Message::json(
        kind::GOODBYE,
        &Goodbye {
            reason: "disconnected".into(),
            message: Some(format!("{host_name} ended this session. Tap it to connect again.")),
            reconnect: false,
        },
    )
}
impl Host {
    /// The goodbye a running session gets now, if any: shutdown ("quit"), or a door change it is no longer served
    /// under ("removed", "remoteOff", "internetOff", "pairingRequired").
    fn cut(&self, origin: crate::door::Origin, was_paired: bool, fp: &[u8; 32]) -> Result<Option<Message>> {
        let paired = self.identity.lock().unwrap().paired(fp);
        let reason = self.door_config().cut(origin, was_paired, paired);
        if reason.is_none() && !self.shutdown.load(Ordering::Acquire) {
            return Ok(None);
        }
        tracing::info!(reason = reason.unwrap_or("quit"), "session closing");
        Ok(Some(match reason {
            None => goodbye_message(false)?,
            Some("removed") => goodbye_message(true)?,
            Some(r) => Message::json(kind::GOODBYE, &Goodbye { reason: r.into(), message: None, reconnect: false })?,
        }))
    }
}
fn goodbye_message(revoked: bool) -> Result<Message> {
    Message::json(
        kind::GOODBYE,
        &Goodbye {
            reason: if revoked { "removed" } else { "quit" }.into(),
            message: None,
            reconnect: !revoked,
        },
    )
}
struct SessionGuard {
    host: Arc<Host>,
    id: usize,
}
impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.host.sinks.lock().unwrap().remove(&self.id);
        {
            // Serialize the last-listener check and revocation with activate_audio.
            let _desired = self.host.desired.lock().unwrap();
            self.host.audio_sinks.lock().unwrap().remove(&self.id);
            if self.host.audio_sinks.lock().unwrap().is_empty() {
                self.host.audio_revision.fetch_add(1, Ordering::AcqRel);
                self.host.clear_audio();
            }
        }
        self.host.stats.lock().unwrap().remove(&self.id);
        let line = self.host.recording.lock().unwrap().remove(&self.id).and_then(|mut l| l.closed());
        self.host.recording_line(self.id, line);
        self.host.bitrate.lock().unwrap().reset();
        if !self.host.has_sessions() {
            self.host.state.lock().unwrap().remove("focus");
        }
        self.host.connected.lock().unwrap().remove(&self.id);
        self.host.dismissed.lock().unwrap().remove(&self.id);
        self.host.input_counts.lock().unwrap().remove(&self.id);
        self.host.controls.lock().unwrap().remove(&self.id);
        if let Some(files) = self.host.files.get() {
            files.leave(self.id);
        }
        #[cfg(windows)]
        self.host.secure.release_session(self.id);
        #[cfg(windows)]
        {
            if let Some(input) = self.host.input.get() {
                input.release(self.id);
            }
            let (output, _) = tokio::sync::mpsc::channel(1);
            if let Some(tx) = self.host.features.get() {
                let _ = tx.try_send(crate::features::Request {
                    arrived: self.host.lock_snapshot(),
                    session: self.id,
                    kind: 255,
                    payload: vec![],
                    output: output.clone(),
                });
            }
            if let Some(tx) = self.host.clipboard.get() {
                let (done, _) = tokio::sync::oneshot::channel();
                let _ = tx.try_send(crate::clipboard_windows::Request {
                    arrived: self.host.lock_snapshot(),
                    session: self.id,
                    clip: None,
                    away: false,
                    output,
                    done,
                });
            }
        }
        if !self.host.has_sessions()
            && let Err(error) = self.host.clear_source()
        {
            tracing::error!("disconnect source cleanup: {error:#}");
        }
    }
}
/// Seconds on one monotonic clock, for the recording lines' spacing.
fn monotonic() -> f64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}
async fn write_messages(
    mut writer: impl tokio::io::AsyncWrite + Unpin,
    mut controls: tokio::sync::mpsc::Receiver<Message>,
    mut media_rx: tokio::sync::mpsc::Receiver<Message>,
    writer_sink: Arc<VideoSink>,
    writer_host: Arc<Host>,
    session: usize,
) -> Result<()> {
    let audio_sink = writer_host
        .audio_sinks
        .lock()
        .unwrap()
        .get(&session)
        .cloned();
    let mut pending = VecDeque::new();
    let mut last_write = tokio::time::Instant::now();
    let mut cursor_sent = false;
    // Only a successful socket write confirms the format; popping a queue is not delivery.
    let mut sent_epoch = None;
    let mut audio_burst = 0usize;
    loop {
        let msg = if let Ok(msg) = controls.try_recv() {
            msg
        } else if let Some(msg) = pending.pop_front() {
            msg
        } else if let Some(batch) = (audio_burst >= 8).then(|| writer_sink.pop()).flatten() {
            audio_burst = 0;
            pending.extend(batch);
            continue;
        } else if let Some(batch) = audio_sink.as_ref().and_then(|s| s.pop(sent_epoch)) {
            audio_burst = (audio_burst + 1).min(8);
            pending.extend(batch);
            continue;
        } else if let Some(batch) = writer_sink.pop() {
            audio_burst = 0;
            pending.extend(batch);
            continue;
        } else if let Ok(msg) = media_rx.try_recv() {
            msg
        } else {
            tokio::select! { biased;
                msg=controls.recv()=>match msg {Some(msg)=>msg,None=>break},
                _=writer_sink.notify.notified()=>continue,
                _=async { match &audio_sink {Some(s)=>s.notify.notified().await, None=>std::future::pending().await} }=>continue,
                msg=media_rx.recv()=>match msg {Some(msg)=>msg,None=>continue},
                _=tokio::time::sleep_until(last_write + Duration::from_millis(30))=>{
                    if writer_host.desired.lock().unwrap().source != (StreamSource::None {}) {
                        Message::new(kind::TICK, vec![])
                    } else {
                        // No streaming: wait for a notification/control instead of spinning.
                        tokio::select! { biased;
                            msg=controls.recv()=>match msg {Some(msg)=>msg,None=>break},
                            _=writer_sink.notify.notified()=>continue,
                            msg=media_rx.recv()=>match msg {Some(msg)=>msg,None=>continue},
                        }
                    }
                },
            }
        };
        let mut format_epoch = None;
        if msg.kind == kind::AUDIO {
            if !writer_host.audio_wanted() {
                sent_epoch = None;
                continue;
            }
            let epoch = if msg.payload.first() == Some(&2) {
                msg.payload
                    .get(1..3)
                    .map(|b| u16::from_be_bytes([b[0], b[1]]))
            } else {
                serde_json::from_slice::<serde_json::Value>(
                    msg.payload.get(1..).unwrap_or_default(),
                )
                .ok()
                .and_then(|v| v["epoch"].as_u64())
                .map(|v| v as u16)
            };
            if epoch.is_none() || epoch != *writer_host.audio_epoch.lock().unwrap() {
                continue;
            }
            if msg.payload.first() == Some(&2) {
                if epoch != sent_epoch {
                    continue;
                }
            } else {
                format_epoch = epoch;
            }
        }
        let Some(msg) = writer_host.outgoing(msg) else {
            continue;
        };
        let goodbye = msg.kind == kind::GOODBYE;
        // A clipboard image is one message of up to 12 MiB: it gets its bytes at 2 Mbit/s on top.
        let allowed = Duration::from_secs(4) + Duration::from_secs_f64(msg.payload.len() as f64 / 250_000.);
        tokio::time::timeout(allowed, msg.write(&mut writer))
            .await
            .context("socket write timed out")??;
        if format_epoch.is_some() {
            sent_epoch = format_epoch;
        }
        last_write = tokio::time::Instant::now();
        if msg.kind == kind::CURSOR_SHAPE {
            if cursor_sent {
                tracing::debug!(session, "cursor shape sent");
            } else {
                tracing::info!(session, "first cursor shape sent for session");
                cursor_sent = true;
            }
        }
        if goodbye {
            tokio::time::timeout(Duration::from_secs(4), writer.shutdown()).await??;
            break;
        }
    }
    Ok::<_, anyhow::Error>(())
}

async fn run_session<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static>(
    host: Arc<Host>,
    mut stream: tokio_rustls::server::TlsStream<T>,
    fp: [u8; 32],
    peer: std::net::IpAddr,
    was_paired: bool,
) -> Result<()> {
    let own = crate::own_ips();
    let origin = crate::door::origin_from(peer, &own);
    let hello = tokio::time::timeout(
        Duration::from_secs(4),
        Message::read(&mut stream, wire::CLIENT_CAP),
    )
    .await??;
    ensure!(hello.kind == kind::HELLO, "expected HELLO");
    let hello: Hello = serde_json::from_slice(&hello.payload)?;
    let away = crate::privacy::is_away_from(peer, &own);
    tracing::info!(device=?hello.device, platform=?hello.platform, keys=?hello.keys, away, "session started");
    let id = host.next_session.fetch_add(1, Ordering::Relaxed);
    host.arrive(id, away);
    let mut arrival = Arrival { host: host.clone(), id, departure: crate::privacy::Departure::Drop };
    #[cfg(windows)]
    let key_mode = hello.key_mode();
    let mut catalog = host.catalog.subscribe();
    let mut events = host.events.subscribe();
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            if let Some(message) = host.outgoing(host.catalog_message()?) {
                message.write(&mut stream).await?;
                break;
            }
            catalog.changed().await?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await??;
    tokio::time::timeout(
        Duration::from_secs(4),
        host.outgoing(host.settings_message(None)?)
            .context("settings gate")?
            .write(&mut stream),
    )
    .await??;
    let info = host.state.lock().unwrap().get("info").cloned();
    if let Some(info) = info {
        tokio::time::timeout(
            Duration::from_secs(4),
            host.outgoing(info)
                .context("identity gate")?
                .write(&mut stream),
        )
        .await??;
    }
    #[cfg(windows)]
    let mut input_failure = host
        .input
        .get()
        .ok_or_else(|| anyhow::anyhow!("input worker unavailable"))?
        .failed
        .clone();
    #[cfg(windows)]
    ensure!(!*input_failure.borrow(), "input worker stopped");
    let sink = Arc::new(VideoSink::default());
    sink.queue.lock().unwrap().waiting = true;
    {
        // Serialize new listeners with clear_source's last-listener check.
        let _intent = host.restore.lock().unwrap();
        host.sinks.lock().unwrap().insert(id, sink.clone());
    }
    host.bitrate.lock().unwrap().reset();
    host.connected.lock().unwrap().insert(
        id,
        pairing::safe_text(hello.device.as_deref().unwrap_or("Device"), 64),
    );
    host.input_counts.lock().unwrap().insert(id, 0);
    let mut guard = SessionGuard {
        host: host.clone(),
        id,
    };
    let _ = &mut guard;
    host.keyframe.store(true, Ordering::Release);
    let (mut reader, writer) = tokio::io::split(stream);
    let (control, controls) = tokio::sync::mpsc::channel::<Message>(64);
    host.controls
        .lock()
        .unwrap()
        .insert(id, (identity::encode(&fp), control.clone()));
    if let Some(files) = host.files.get() {
        files.join(
            id,
            pairing::safe_text(hello.device.as_deref().unwrap_or("Device"), 64),
            hello.files.unwrap_or(0) >= crate::files::TAKES,
            control.clone(),
        );
    }
    let (media_tx, media_rx) = tokio::sync::mpsc::channel::<Message>(4);
    if crate::audio::supported(hello.audio.as_deref()) {
        host.audio_sinks
            .lock()
            .unwrap()
            .insert(id, Arc::new(crate::audio::Sink::default()));
    }
    let writer_sink = sink.clone();
    let writer_host = host.clone();
    let mut write_task = tokio::spawn(write_messages(
        writer,
        controls,
        media_rx,
        writer_sink,
        writer_host,
        id,
    ));
    let mut initial = host.initial_state(hello.text_focus.is_some_and(|v| v >= 1));
    let mut closing = host.closing.subscribe();
    let mut writer_done = false;
    let mut sent_icons = HashMap::<String, [u8; 32]>::new();
    let mut upkeep = tokio::time::interval(Duration::from_millis(100));
    let mut sent_media = HashMap::<String, [u8; 32]>::new();
    let mut last_key = std::time::Instant::now() - Duration::from_secs(2);
    let mut last_received = Instant::now();
    let mut catalog_epoch = host.catalog_revision.load(Ordering::Acquire);
    #[cfg_attr(not(windows), allow(unused_mut, unused_variables))]
    let mut clipboard_images = false;
    let result=async {
        loop {
            // A kind 32 may carry an image only once this connection subscribed for images (the Mac's rule).
            let images=clipboard_images;
            let read=Message::read_capped(&mut reader,move |k| if k==kind::CLIPBOARD && images {wire::CLIPBOARD_CAP} else {wire::CLIENT_CAP});
            tokio::pin!(read);
            let msg=loop {tokio::select! {
                result=&mut read=>break result?,
                _=async {
                    #[cfg(windows)] {
                        loop {
                            match input_failure.changed().await {
                                Ok(()) if *input_failure.borrow() => break,
                                Ok(()) => {},
                                Err(_) => std::future::pending::<()>().await,
                            }
                        }
                    }
                    #[cfg(not(windows))] std::future::pending::<()>().await;
                }=>{anyhow::bail!("input delivery failed; see host log");},
                event=events.recv()=>{ match event {
                    Ok(message) if message.kind!=kind::APP_ICON && (message.kind!=kind::TEXT_FOCUS || hello.text_focus.is_some_and(|v| v >= 1))=>{queue_control(&control,message).await?;},
                    Err(broadcast::error::RecvError::Lagged(_))=>{initial=host.initial_state(hello.text_focus.is_some_and(|v| v >= 1)); if let Some(info)=host.state.lock().unwrap().get("info").cloned() {initial.push_front(info);} },
                    _=>{}
                } },
                _=catalog.changed()=>{queue_control(&control, host.catalog_message()?).await?;},
                writer=&mut write_task=>{
                    writer.context("writer task failed")??;
                    writer_done = true;
                    return Ok::<_,anyhow::Error>(());
                },
                _=closing.changed()=>{
                    if host.dismissed(id) {
                        queue_control(&control, disconnected_message(&host.name)?).await?;
                        tracing::info!(session=id, reason="disconnected", "session closing");
                        return Ok::<_,anyhow::Error>(());
                    }
                    if let Some(goodbye)=host.cut(origin, was_paired, &fp)? {
                        queue_control(&control, goodbye).await?;
                        return Ok::<_,anyhow::Error>(());
                    }
                },
                _=upkeep.tick()=>{
                    // A Disconnect between this session's registration and its subscribing to `closing` set no change it saw.
                    if host.dismissed(id) {
                        queue_control(&control, disconnected_message(&host.name)?).await?;
                        tracing::info!(session=id, reason="disconnected", "session closing");
                        return Ok::<_,anyhow::Error>(());
                    }
                    if let Some(goodbye)=host.cut(origin, was_paired, &fp)? {
                        queue_control(&control, goodbye).await?;
                        return Ok::<_,anyhow::Error>(());
                    }
                    ensure!(last_received.elapsed() <= Duration::from_secs(8), "client silent for more than 8 s");
                    let Some((changed, messages)) = host.upkeep_initial(&mut catalog_epoch, &mut initial, hello.text_focus.is_some_and(|v|v>=1)) else { continue; };
                    if changed { sent_icons.clear(); sent_media.clear(); }
                    for message in messages { queue_control(&control,message).await?; }
                    let icons=host.icons.lock().unwrap();
                    sent_icons.retain(|key,_|icons.contains_key(key));
                    for (key,msg) in icons.iter() {
                        use sha2::{Digest,Sha256};
                        let hash: [u8;32]=Sha256::digest(&msg.payload).into();
                        if sent_icons.get(key)==Some(&hash) {continue;}
                        if control.try_send(msg.clone()).is_ok() {sent_icons.insert(key.clone(),hash);}
                        break;
                    }
                    drop(icons);
                    let media=host.media.lock().unwrap();
                    sent_media.retain(|key, _| media.contains_key(key));
                    for (key,msg) in media.iter() {
                        use sha2::{Digest, Sha256};
                        let hash: [u8;32] = Sha256::digest(&msg.payload).into();
                        if sent_media.get(key)==Some(&hash) {continue;}
                        if (if msg.kind==kind::THUMBNAIL {media_tx.try_send(msg.clone())}else{control.try_send(msg.clone())}).is_ok() {
                            sent_media.insert(key.clone(),hash);
                        }
                        break;
                    }
                }
            }};
            last_received = Instant::now();
            let arrived = host.lock_snapshot();
            let paired = host.session_paired(id);
            let request = host.request_kind(&msg);
            let decision = lock_policy::decide(request, arrived.reading, host.lock_snapshot().reading, paired);
            if decision == Decision::Refuse {
                host.refuse(msg.kind);
                if matches!(msg.kind,kind::FETCH_MENU|kind::PRESS_MENU_ITEM) {queue_control(&control,host.locked_menu(&msg)?).await?;}
                continue;
            }
            match msg.kind {
                crate::files::FILE_CHUNK | crate::files::FILE_TRANSFER=>{
                    // The hub decides on the lock itself: cancels pass, everything else is refused.
                    if let Some(files)=host.files.get() { files.deliver(id,msg,arrived.reading).await; }
                },
                kind::PING=>{queue_control(&control, Message::new(kind::PONG,msg.payload)).await?;},
                kind::SELECT_SOURCE=>{
                    if let Ok(source)=serde_json::from_slice::<StreamSource>(&msg.payload) {
                        if let StreamSource::Window{id}=source && !host.catalog.borrow().iter().any(|w|w.id==id) {continue;}
                        host.try_select_at(source, arrived.reading)?;
                    }
                },
                kind::VIEWPORT=>{if let Ok(v)=serde_json::from_slice::<Viewport>(&msg.payload) && v.valid() {host.set_viewport(v)?;}},
                kind::INPUT=>{
                    #[cfg(windows)] crate::pointer::REMOTE_INPUT_SERIAL.fetch_add(1,Ordering::AcqRel);
                    *host.input_counts.lock().unwrap().entry(id).or_default()+=1;
                    if let Ok(event)=serde_json::from_slice::<InputEvent>(&msg.payload) {
                    #[cfg(windows)] { let desired=host.desired.lock().unwrap(); host.input.get().unwrap().apply(id,desired.source,event,arrived,paired,key_mode)?; }
                    #[cfg(not(windows))] let _=event;
                }},
                kind::PEN | kind::GESTURE=>{
                    #[cfg(windows)] crate::pointer::REMOTE_INPUT_SERIAL.fetch_add(1,Ordering::AcqRel);
                    *host.input_counts.lock().unwrap().entry(id).or_default()+=1;
                    let input=if msg.kind==kind::PEN {
                        serde_json::from_slice::<crate::payloads::PenInput>(&msg.payload).ok().map(crate::input_policy::Input::Pen)
                    } else {
                        serde_json::from_slice::<crate::payloads::TrackpadGesture>(&msg.payload).ok().map(crate::input_policy::Input::Gesture)
                    };
                    #[cfg(windows)] if let Some(input)=input { let desired=host.desired.lock().unwrap(); host.input.get().unwrap().other(id,desired.source,input,arrived,paired,key_mode)?; }
                    #[cfg(not(windows))] let _=input;
                },
                kind::KEYFRAME_REQUEST=>{if last_key.elapsed()>=Duration::from_secs(1) {last_key=std::time::Instant::now();host.keyframe.store(true,Ordering::Release);#[cfg(windows)] host.secure.request_frame();}},
                kind::NEXT_DISPLAY=>host.next_display(),
                #[cfg(windows)]
                kind::LAUNCH_APP | kind::WINDOW_COMMAND | kind::FETCH_MENU | kind::PRESS_MENU_ITEM=>{
                    if let Some(tx)=host.features.get() { let _=tx.try_send(crate::features::Request{arrived,session:id,kind:msg.kind,payload:msg.payload,output:control.clone()}); }
                },
                #[cfg(windows)]
                kind::CLIPBOARD=>{
                    if let Ok(clip)=serde_json::from_slice::<crate::stage2::Clipboard>(&msg.payload) && let Some(tx)=host.clipboard.get() {
                        clipboard_images=crate::stage2::takes_images(&clip,clipboard_images);
                        let wait=if clip.image.is_some() {Duration::from_secs(10)} else {Duration::from_secs(1)};
                        let (done,receipt)=tokio::sync::oneshot::channel();
                        if tx.try_send(crate::clipboard_windows::Request{arrived,session:id,away,clip:Some(clip),output:control.clone(),done}).is_ok() { let _=tokio::time::timeout(wait,receipt).await; }
                    }
                },
                kind::CHANGE_SETTINGS=>{if let Ok(change)=serde_json::from_slice::<ChangeSettings>(&msg.payload) {
                    let h=host.clone();
                    let token=change.token;
                    match tokio::task::spawn_blocking(move || h.change_settings(&change)).await {
                        Ok(Ok(())) => {},
                        error => tracing::warn!(?error,"settings persistence failed"),
                    }
                    host.publish("settings",host.settings_message(None)?);
                    queue_control(&control, host.settings_message(Some(token))?).await?;
                }},
                kind::CLIENT_STATS=>{if let Ok(stats)=serde_json::from_slice::<ClientStats>(&msg.payload) {host.client_stats(id, &stats);}},
                _=>{},
            }
        }
    }.await;
    drop(control);
    drop(media_tx);
    if result.is_ok() && !writer_done {
        let finish = tokio::time::timeout(Duration::from_secs(4), &mut write_task).await;
        match finish {
            Ok(writer) => {
                writer.context("writer task failed during close")??;
            }
            Err(_) => {
                write_task.abort();
                let _ = write_task.await;
                anyhow::bail!("session close timed out waiting for writer");
            }
        }
    }
    if result.is_ok() {
        drain_peer(&mut reader).await;
    } else {
        // The select branch may already have consumed the JoinHandle's result.
        write_task.abort();
    }
    if let Err(e) = &result {
        tracing::warn!(session = id, "session closed: {e:#}");
    }
    arrival.departure = departure(&result, last_received.elapsed());
    result
}

impl Host {
    pub fn has_sessions(&self) -> bool {
        !self.sinks.lock().unwrap().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_pairing_window_ends_on_a_paired_device_five_wrong_codes_or_expiry_only() {
        let paired = PairResult { ok: true, ..PairResult::default() };
        assert!(log_pair_result(&paired));
        for reason in ["expired", "stopped"] {
            assert!(log_pair_result(&PairResult::failure(reason)), "{reason}");
        }
        for reason in ["code", "busy", "closed"] {
            assert!(!log_pair_result(&PairResult::failure(reason)), "{reason}");
        }
    }
    fn batch(key: bool) -> Vec<Message> {
        let mut m = Message::new(kind::FRAME, vec![1]);
        m.keyframe = key;
        let mut out = vec![];
        if key {
            out.push(Message::new(kind::PARAMETER_SETS, vec![4, 3]));
        }
        out.push(m);
        out
    }
    #[test]
    fn source_and_viewport_transitions_publish_stream_null_without_encoder_help() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::new(identity::load(dir.path()).unwrap(), "my-pc".into());
        host.select(StreamSource::Window { id: 42 });
        let mut events = host.events.subscribe();
        let stream = RunningStream {
            width: 800,
            height: 800,
            fps: 60,
            mbps: 10,
            on_virtual_display: false,
        };
        let generation = host.desired.lock().unwrap().generation;
        host.set_running(generation, Some(stream.clone()));
        while events.try_recv().is_ok() {}
        host.select(StreamSource::None {});
        let message = events.try_recv().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&message.payload).unwrap();
        assert!(value["stream"].is_null());
        host.select(StreamSource::Window { id: 42 });
        host.desired.lock().unwrap().settings.virtual_display = true;
        let generation = host.desired.lock().unwrap().generation;
        host.set_running(generation, Some(stream));
        while events.try_recv().is_ok() {}
        host.set_viewport(Viewport {
            width: 1000.,
            height: 900.,
            ..Default::default()
        })
        .unwrap();
        let message = events.try_recv().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&message.payload).unwrap();
        assert!(value["stream"].is_null());
    }
    #[test]
    fn settings_persist_across_host_restart_and_capabilities_stay_truthful() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::new(identity::load(dir.path()).unwrap(), "my-pc".into());
        let change:ChangeSettings=serde_json::from_value(serde_json::json!({"token":11,"maxFPS":120,"bitrate":150000000,"captureScale":2,"prioritizeSpeed":true,"sendAudio":true,"virtualDisplay":true,"directWireless":true,"virtualDesktop":true,"virtualDesktopApps":true})).unwrap();
        host.apply_settings(&change);
        host.persist_settings().unwrap();
        let reloaded = Host::new(identity::load(dir.path()).unwrap(), "my-pc".into());
        let settings = reloaded.desired.lock().unwrap().settings.clone();
        assert_eq!(settings.max_fps, 120);
        assert_eq!(settings.bitrate, 150000000);
        assert_eq!(settings.capture_scale, 2.);
        assert!(settings.prioritize_speed);
        assert!(settings.virtual_display);
        let state: serde_json::Value =
            serde_json::from_slice(&reloaded.settings_message(Some(11)).unwrap().payload).unwrap();
        assert_eq!(state["persistent"], true);
        assert_eq!(state["answering"], 11);
        assert_eq!(state["settings"]["sendAudio"], true);
        let list: serde_json::Value =
            serde_json::from_slice(&host.catalog_message().unwrap().payload).unwrap();
        assert_eq!(list["clipboard"], 2);
        assert_eq!(list["recordings"], 1);
        assert_eq!(list["desktopDisplays"], 1);
    }
    #[test]
    fn virtual_setting_restarts_shared_source_and_reports_actual_placement() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::new(identity::load(dir.path()).unwrap(), "my-pc".into());
        host.select(StreamSource::Window { id: 42 });
        let first = host.desired.lock().unwrap().generation;
        let stream = RunningStream {
            width: 1132,
            height: 744,
            fps: 120,
            mbps: 30,
            on_virtual_display: false,
        };
        host.set_running(first, Some(stream.clone()));
        let value = || -> serde_json::Value {
            serde_json::from_slice(&host.settings_message(None).unwrap().payload).unwrap()
        };
        assert_eq!(value()["virtualDisplayAvailable"], false);
        assert_eq!(value()["stream"]["onVirtualDisplay"], false);
        assert!(
            value()["virtualDisplayNote"]
                .as_str()
                .unwrap()
                .contains("install")
        );
        host.apply_settings(
            &serde_json::from_value(serde_json::json!({"token":1,"virtualDisplay":true})).unwrap(),
        );
        let second = host.desired.lock().unwrap().generation;
        assert!(second > first);
        assert!(value()["stream"].is_null());
        host.set_running(first, Some(stream.clone())); // late encoder output cannot publish stats
        assert!(value()["stream"].is_null());
        host.set_virtual_status(true, true, None);
        host.set_running(second, Some(stream.clone()));
        assert_eq!(value()["stream"]["onVirtualDisplay"], true);
        let sink = Arc::new(VideoSink::default());
        sink.push(batch(false));
        host.sinks.lock().unwrap().insert(1, sink.clone());
        let viewport = Viewport {
            width: 744.,
            height: 1133.,
            ..Default::default()
        };
        host.set_viewport(viewport).unwrap();
        assert!(host.desired.lock().unwrap().generation > second);
        assert!(sink.pop().is_none());
        assert!(value()["stream"].is_null());
        host.set_virtual_status(true, false, Some("Window refused its move".into()));
        let generation = host.desired.lock().unwrap().generation;
        host.set_running(generation, Some(stream));
        assert_eq!(value()["settings"]["virtualDisplay"], true);
        assert_eq!(value()["stream"]["onVirtualDisplay"], false);
        assert_eq!(value()["virtualDisplayAvailable"], true);
        host.select(StreamSource::Desktop {});
        assert!(value()["stream"].is_null());
    }
    #[test]
    fn ordinary_viewports_keep_the_existing_source_generation() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::new(identity::load(dir.path()).unwrap(), "my-pc".into());
        host.select(StreamSource::Window { id: 42 });
        let generation = host.desired.lock().unwrap().generation;
        host.set_viewport(Viewport {
            width: 800.,
            height: 600.,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(host.desired.lock().unwrap().generation, generation);
    }
    #[test]
    fn static_window_polls_deferred_recovery_without_new_video() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::new(identity::load(dir.path()).unwrap(), "my-pc".into());
        let sink = Arc::new(VideoSink::default());
        host.sinks.lock().unwrap().insert(1, sink.clone());
        let now = Instant::now();
        for _ in 0..17 {
            host.video_at(batch(false), now);
        }
        assert!(host.keyframe.swap(false, Ordering::AcqRel));
        host.video_at(batch(true), now + Duration::from_millis(50));
        for _ in 0..16 {
            host.video_at(batch(false), now + Duration::from_millis(400));
        }
        assert!(!host.keyframe.load(Ordering::Acquire));
        host.poll_recovery_at(now + Duration::from_millis(999));
        assert!(!host.keyframe.load(Ordering::Acquire));
        host.poll_recovery_at(now + Duration::from_secs(1));
        assert!(host.keyframe.swap(false, Ordering::AcqRel));
        host.poll_recovery_at(now + Duration::from_secs(2));
        assert!(!host.keyframe.load(Ordering::Acquire));
        // Drain the slow writer and deliver the recovery keyframe, then resume bitrate.
        while sink.pop().is_some() {}
        host.video_at(batch(true), now + Duration::from_secs(2));
        host.poll_recovery_at(now + Duration::from_millis(5399));
        assert_eq!(host.encode_bitrate(), 11_250_000);
        host.poll_recovery_at(now + Duration::from_millis(5400));
        assert_eq!(host.encode_bitrate(), 14_062_500);
    }
    #[test]
    fn settings_bitrate_and_last_session_reset_congestion_cap() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::new(identity::load(dir.path()).unwrap(), "my-pc".into());
        let now = Instant::now();
        host.bitrate.lock().unwrap().congested(15_000_000, now);
        let unrelated: ChangeSettings = serde_json::from_str(r#"{"token":1,"maxFPS":30}"#).unwrap();
        host.apply_settings(&unrelated);
        assert_eq!(host.encode_bitrate(), 11_250_000);
        let change: ChangeSettings =
            serde_json::from_str(r#"{"token":2,"bitrate":25000000}"#).unwrap();
        host.apply_settings(&change);
        assert_eq!(host.encode_bitrate(), 25_000_000);
        host.bitrate.lock().unwrap().congested(25_000_000, now);
        host.sinks
            .lock()
            .unwrap()
            .insert(1, Arc::new(VideoSink::default()));
        host.sinks
            .lock()
            .unwrap()
            .insert(2, Arc::new(VideoSink::default()));
        for id in [1, 2] {
            drop(SessionGuard {
                host: host.clone(),
                id,
            });
            assert_eq!(host.encode_bitrate(), 25_000_000);
        }
        host.bitrate.lock().unwrap().congested(25_000_000, now);
        host.select(StreamSource::None {});
        assert_eq!(host.encode_bitrate(), 25_000_000);
    }
    #[test]
    fn slow_video_requests_one_keyframe_and_preserves_protected_batches() {
        let q = VideoSink::default();
        assert!(!q.push(batch(true)));
        for _ in 0..15 {
            assert!(!q.push(batch(false)));
        }
        assert!(q.push(batch(false)));
        assert!(q.queue.lock().unwrap().waiting);
        for _ in 0..100 {
            assert!(!q.push(batch(false)));
        }
        assert_eq!(q.queue.lock().unwrap().batches.len(), 1);
        assert!(!q.push(batch(true)));
        assert!(!q.queue.lock().unwrap().waiting);
        for _ in 0..14 {
            assert!(!q.push(batch(false)));
        }
        assert!(!q.push(batch(false))); // next overflow is rate limited
        assert_eq!(q.pop().unwrap()[0].kind, kind::PARAMETER_SETS);
    }
    #[test]
    fn later_congestion_can_request_another_keyframe() {
        let q = VideoSink::default();
        let now = Instant::now();
        for _ in 0..16 {
            assert!(!q.push_at(batch(false), now));
        }
        assert!(q.push_at(batch(false), now));
        assert!(!q.push_at(batch(true), now));
        for _ in 0..15 {
            assert!(!q.push_at(batch(false), now));
        }
        assert!(q.push_at(batch(false), now + Duration::from_secs(1)));
    }
    #[test]
    fn protected_frames_backpressure_encoder_instead_of_closing_session() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::new(identity::load(dir.path()).unwrap(), "my-pc".into());
        host.select(StreamSource::Desktop {});
        let sink = Arc::new(VideoSink::default());
        host.sinks.lock().unwrap().insert(1, sink.clone());
        for _ in 0..4 {
            host.video(batch(true));
        }
        assert!(host.video_backed_up());
        assert_eq!(sink.queue.lock().unwrap().batches.len(), 4);
        sink.pop();
        assert!(!host.video_backed_up());
    }
    #[test]
    fn congestion_reduces_bitrate_once_and_waiting_frames_do_not_retrigger() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::new(identity::load(dir.path()).unwrap(), "my-pc".into());
        host.select(StreamSource::Desktop {});
        host.keyframe.store(false, Ordering::Release);
        host.sinks
            .lock()
            .unwrap()
            .insert(1, Arc::new(VideoSink::default()));
        for _ in 0..17 {
            host.video(batch(false));
        }
        assert!(host.keyframe.swap(false, Ordering::AcqRel));
        assert_eq!(host.encode_bitrate(), 11_250_000);
        for _ in 0..100 {
            host.video(batch(false));
        }
        assert!(!host.keyframe.load(Ordering::Acquire));
        assert_eq!(host.encode_bitrate(), 11_250_000);
    }
    #[test]
    fn throttled_recovery_is_requested_later_once() {
        let sink = VideoSink::default();
        let now = Instant::now();
        for _ in 0..16 {
            sink.push_at(batch(false), now);
        }
        assert!(sink.push_at(batch(false), now));
        sink.push_at(batch(true), now);
        for _ in 0..15 {
            sink.push_at(batch(false), now);
        }
        assert!(!sink.push_at(batch(false), now));
        assert!(!sink.push_at(batch(false), now + Duration::from_millis(999)));
        assert!(sink.push_at(batch(false), now + Duration::from_secs(1)));
        assert!(!sink.push_at(batch(false), now + Duration::from_secs(2)));
    }
    #[tokio::test]
    async fn stalled_writer_keeps_control_capacity_and_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::new(identity::load(dir.path()).unwrap(), "my-pc".into());
        host.select(StreamSource::Desktop {});
        let sink = Arc::new(VideoSink::default());
        let (control, controls) = tokio::sync::mpsc::channel(64);
        let (media, media_rx) = tokio::sync::mpsc::channel(4);
        let (writer, mut reader) = tokio::io::duplex(64);
        let mut large = batch(true);
        large.last_mut().unwrap().payload = vec![7; 128 * 1024];
        sink.push(large);
        let task = tokio::spawn(write_messages(writer, controls, media_rx, sink, host, 1));
        for i in 0..8 {
            control
                .send(Message::new(kind::PONG, vec![i]))
                .await
                .unwrap();
        }
        // The next keyframe write stalls while the peer reads nothing. Keepalive must not queue.
        tokio::time::sleep(Duration::from_millis(1900)).await;
        assert!(!task.is_finished());
        assert!(control.capacity() >= 56);
        for i in 0..4 {
            media
                .try_send(Message::new(kind::THUMBNAIL, vec![i]))
                .unwrap();
        }
        assert!(
            media
                .try_send(Message::new(kind::APP_ICON, vec![]))
                .is_err()
        );
        control
            .send(Message::new(kind::PONG, vec![42]))
            .await
            .unwrap();
        let mut pongs = 0;
        let mut saw_frame = false;
        tokio::time::timeout(Duration::from_secs(2), async {
            while pongs < 9 || !saw_frame {
                let msg = Message::read(&mut reader, 4 << 20).await.unwrap();
                if msg.kind == kind::PONG {
                    pongs += 1;
                }
                if msg.kind == kind::FRAME {
                    saw_frame = true;
                    assert!(msg.keyframe);
                }
            }
        })
        .await
        .unwrap();
        control
            .send(Message::new(kind::GOODBYE, vec![]))
            .await
            .unwrap();
        while Message::read(&mut reader, 4 << 20).await.unwrap().kind != kind::GOODBYE {}
        task.await.unwrap().unwrap();
    }
    #[tokio::test]
    async fn android_session_startup_ping_settings_and_revoke() {
        use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
        use tokio::io::AsyncWriteExt;
        let host_dir = tempfile::tempdir().unwrap();
        let device_dir = tempfile::tempdir().unwrap();
        let mut identity = identity::load(host_dir.path()).unwrap();
        let device = identity::load(device_dir.path()).unwrap();
        identity
            .add_device(&device.fingerprint, "Tablet".into(), None)
            .unwrap();
        let server_config = tls::config(&identity).unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(CertificateDer::from(identity.certificate.clone()))
            .unwrap();
        let host = Host::new(identity, "my-pc".into());
        host.catalog.send_replace(vec![WindowInfo {
            id: u32::MAX,
            title: "Notes".into(),
            app_name: "Notepad".into(),
            bundle_id: "notepad.exe".into(),
            width: 800,
            height: 600,
        }]);
        let mut client_config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_root_certificates(roots)
        .with_client_auth_cert(
            vec![CertificateDer::from(device.certificate)],
            PrivatePkcs8KeyDer::from(device.private_key).into(),
        )
        .unwrap();
        client_config.alpn_protocols = vec![b"sill/1".to_vec()];
        let (server_io, client_io) = tokio::io::duplex(64 * 1024);
        let server_host = host.clone();
        let task = tokio::spawn(async move {
            let tls = tokio_rustls::TlsAcceptor::from(Arc::new(server_config))
                .accept(server_io)
                .await
                .unwrap();
            run_session(server_host, tls, device.fingerprint, std::net::Ipv6Addr::LOCALHOST.into(), true).await
        });
        let mut client = tokio_rustls::TlsConnector::from(Arc::new(client_config))
            .connect("sill".try_into().unwrap(), client_io)
            .await
            .unwrap();
        Message::json(kind::HELLO, &serde_json::json!({"appVersion":"0.6.2","build":"8","protocol":1,"device":"Tablet","textFocus":1})).unwrap().write(&mut client).await.unwrap();
        assert_eq!(
            Message::read(&mut client, 4 << 20).await.unwrap().kind,
            kind::WINDOW_LIST
        );
        let settings = Message::read(&mut client, 4 << 20).await.unwrap();
        assert_eq!(settings.kind, kind::HOST_SETTINGS);
        assert_eq!(
            serde_json::from_slice::<HostSettings>(&settings.payload)
                .unwrap()
                .os
                .as_deref(),
            Some("windows")
        );
        assert_eq!(
            serde_json::from_slice::<HostSettings>(&settings.payload)
                .unwrap()
                .settings
                .bitrate,
            15_000_000
        );
        Message::new(255, vec![1, 2, 3])
            .write(&mut client)
            .await
            .unwrap();
        for size in [8, 16] {
            let payload = vec![42; size];
            Message::new(kind::PING, payload.clone())
                .write(&mut client)
                .await
                .unwrap();
            assert_eq!(next_kind(&mut client, kind::PONG).await.payload, payload);
        }
        Message::json(
            kind::CHANGE_SETTINGS,
            &serde_json::json!({"token":7,"maxFPS":30,"bitrate":8_000_000,"captureScale":2}),
        )
        .unwrap()
        .write(&mut client)
        .await
        .unwrap();
        let settings = next_kind(&mut client, kind::HOST_SETTINGS).await;
        let settings: HostSettings = serde_json::from_slice(&settings.payload).unwrap();
        assert_eq!(settings.answering, Some(7));
        assert_eq!(settings.settings.max_fps, 30);
        Message::json(kind::SELECT_SOURCE, &StreamSource::Window { id: u32::MAX })
            .unwrap()
            .write(&mut client)
            .await
            .unwrap();
        let list = next_kind(&mut client, kind::WINDOW_LIST).await;
        assert_eq!(
            serde_json::from_slice::<WindowList>(&list.payload)
                .unwrap()
                .active,
            StreamSource::Window { id: u32::MAX }
        );
        // Fragments must survive intervening TICKs (PROTOCOL.md 3.1).
        let ping = Message::new(kind::PING, vec![9; 16]);
        let header = ping.header().unwrap();
        client.write_all(&header[..5]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        client.write_all(&header[5..]).await.unwrap();
        client.write_all(&ping.payload).await.unwrap();
        assert_eq!(
            next_kind(&mut client, kind::PONG).await.payload,
            vec![9; 16]
        );
        host.identity.lock().unwrap().devices.clear();
        let goodbye = next_kind(&mut client, kind::GOODBYE).await;
        assert_eq!(
            serde_json::from_slice::<Goodbye>(&goodbye.payload)
                .unwrap()
                .reason,
            "removed"
        );
        assert!(Message::read(&mut client, 4 << 20).await.is_err());
        task.await.unwrap().unwrap();
        assert!(!host.has_sessions());
        assert_eq!(host.desired.lock().unwrap().source, StreamSource::None {});
    }
    /// Settings › Privacy's Disconnect ends one device's session with its own goodbye and keeps it paired.
    #[tokio::test]
    #[cfg_attr(
        windows,
        ignore = "run_session needs the input worker, which unit tests don't start on Windows"
    )]
    async fn disconnect_ends_one_session_with_a_notice_and_keeps_the_pairing() {
        use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
        let host_dir = tempfile::tempdir().unwrap();
        let device_dir = tempfile::tempdir().unwrap();
        let mut identity = identity::load(host_dir.path()).unwrap();
        let device = identity::load(device_dir.path()).unwrap();
        let key = identity::encode(&device.fingerprint);
        identity.add_device(&device.fingerprint, "Tablet".into(), None).unwrap();
        let server_config = tls::config(&identity).unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(CertificateDer::from(identity.certificate.clone())).unwrap();
        let host = Host::new(identity, "my-pc".into());
        let mut client_config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_root_certificates(roots)
        .with_client_auth_cert(
            vec![CertificateDer::from(device.certificate)],
            PrivatePkcs8KeyDer::from(device.private_key).into(),
        )
        .unwrap();
        client_config.alpn_protocols = vec![b"sill/1".to_vec()];
        let (server_io, client_io) = tokio::io::duplex(64 * 1024);
        let server_host = host.clone();
        let task = tokio::spawn(async move {
            let tls = tokio_rustls::TlsAcceptor::from(Arc::new(server_config)).accept(server_io).await.unwrap();
            run_session(server_host, tls, device.fingerprint, std::net::Ipv6Addr::LOCALHOST.into(), true).await
        });
        let mut client = tokio_rustls::TlsConnector::from(Arc::new(client_config))
            .connect("sill".try_into().unwrap(), client_io)
            .await
            .unwrap();
        Message::json(kind::HELLO, &serde_json::json!({"appVersion":"0.6.2","build":"8","protocol":1,"device":"Tablet"})).unwrap().write(&mut client).await.unwrap();
        next_kind(&mut client, kind::HOST_SETTINGS).await;
        assert!(host.connected_keys().contains(&key));
        assert_eq!(host.disconnect_device("not-paired"), 0);
        assert_eq!(host.disconnect_device(&key), 1);
        let goodbye: Goodbye = serde_json::from_slice(&next_kind(&mut client, kind::GOODBYE).await.payload).unwrap();
        assert_eq!(goodbye.reason, "disconnected");
        assert!(!goodbye.reconnect);
        assert_eq!(goodbye.message.as_deref(), Some("my-pc ended this session. Tap it to connect again."));
        assert!(Message::read(&mut client, 4 << 20).await.is_err());
        task.await.unwrap().unwrap();
        assert!(!host.has_sessions());
        assert!(host.connected_keys().is_empty());
        assert!(host.identity.lock().unwrap().devices.iter().any(|d| d.fingerprint == key));
        assert!(host.dismissed.lock().unwrap().is_empty());
    }
    /// A device's stats say it records: the host says so (the tray's words, its Settings row), and stops saying
    /// it when the device leaves; the window list says this host shows it.
    #[tokio::test]
    #[cfg_attr(
        windows,
        ignore = "run_session needs the input worker, which unit tests don't start on Windows"
    )]
    async fn a_device_recording_the_stream_is_shown_until_it_leaves() {
        use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
        let host_dir = tempfile::tempdir().unwrap();
        let device_dir = tempfile::tempdir().unwrap();
        let mut identity = identity::load(host_dir.path()).unwrap();
        let device = identity::load(device_dir.path()).unwrap();
        let key = identity::encode(&device.fingerprint);
        identity.add_device(&device.fingerprint, "Studio iPad".into(), None).unwrap();
        let server_config = tls::config(&identity).unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(CertificateDer::from(identity.certificate.clone())).unwrap();
        let host = Host::new(identity, "my-pc".into());
        let mut client_config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_root_certificates(roots)
        .with_client_auth_cert(
            vec![CertificateDer::from(device.certificate)],
            PrivatePkcs8KeyDer::from(device.private_key).into(),
        )
        .unwrap();
        client_config.alpn_protocols = vec![b"sill/1".to_vec()];
        let (server_io, client_io) = tokio::io::duplex(64 * 1024);
        let server_host = host.clone();
        let task = tokio::spawn(async move {
            let tls = tokio_rustls::TlsAcceptor::from(Arc::new(server_config)).accept(server_io).await.unwrap();
            run_session(server_host, tls, device.fingerprint, std::net::Ipv4Addr::LOCALHOST.into(), true).await
        });
        let mut client = tokio_rustls::TlsConnector::from(Arc::new(client_config))
            .connect("sill".try_into().unwrap(), client_io)
            .await
            .unwrap();
        Message::json(kind::HELLO, &serde_json::json!({"appVersion":"0.7.1","protocol":1,"device":"Studio iPad"})).unwrap().write(&mut client).await.unwrap();
        let list: serde_json::Value = serde_json::from_slice(&next_kind(&mut client, kind::WINDOW_LIST).await.payload).unwrap();
        assert_eq!(list["recordings"], 1);
        assert_eq!(list["clipboard"], 2);
        next_kind(&mut client, kind::HOST_SETTINGS).await;
        assert_eq!(host.recording_notice(), None);
        let stats = |recording: bool| {
            let mut v = serde_json::json!({"fps":60,"frameAgeMs":9,"rttMs":7,"device":"Studio iPad"});
            if recording {
                v["recording"] = true.into();
            }
            Message::json(kind::CLIENT_STATS, &v).unwrap()
        };
        stats(true).write(&mut client).await.unwrap();
        let until = |want: Option<&str>| {
            let host = host.clone();
            let want = want.map(String::from);
            async move {
                for _ in 0..200 {
                    if host.recording_notice() == want {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                panic!("notice never became {want:?}: {:?}", host.recording_notice());
            }
        };
        until(Some("Studio iPad is recording the stream.")).await;
        assert!(host.recording_keys().contains(&key));
        stats(false).write(&mut client).await.unwrap();
        until(None).await;
        assert!(host.recording_keys().is_empty());
        stats(true).write(&mut client).await.unwrap();
        until(Some("Studio iPad is recording the stream.")).await;
        drop(client);
        let _ = task.await.unwrap();
        assert_eq!(host.recording_notice(), None);
        assert!(host.recording.lock().unwrap().is_empty());
    }
    /// Turning Remote access off ends a session that came in over the VPN, with the remoteOff goodbye.
    #[tokio::test]
    #[cfg_attr(
        windows,
        ignore = "run_session needs the input worker, which unit tests don't start on Windows"
    )]
    async fn turning_remote_access_off_ends_a_vpn_session_with_remote_off() {
        use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
        let host_dir = tempfile::tempdir().unwrap();
        let device_dir = tempfile::tempdir().unwrap();
        let mut identity = identity::load(host_dir.path()).unwrap();
        let device = identity::load(device_dir.path()).unwrap();
        identity.add_device(&device.fingerprint, "Tablet".into(), None).unwrap();
        let server_config = tls::config(&identity).unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(CertificateDer::from(identity.certificate.clone())).unwrap();
        let host = Host::new(identity, "my-pc".into());
        host.set_door(|d| d.remote_access = true).unwrap();
        let mut client_config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_root_certificates(roots)
        .with_client_auth_cert(
            vec![CertificateDer::from(device.certificate)],
            PrivatePkcs8KeyDer::from(device.private_key).into(),
        )
        .unwrap();
        client_config.alpn_protocols = vec![b"sill/1".to_vec()];
        let (server_io, client_io) = tokio::io::duplex(64 * 1024);
        let server_host = host.clone();
        let vpn: std::net::IpAddr = std::net::Ipv4Addr::new(100, 101, 102, 103).into();
        let task = tokio::spawn(async move {
            let tls = tokio_rustls::TlsAcceptor::from(Arc::new(server_config)).accept(server_io).await.unwrap();
            run_session(server_host, tls, device.fingerprint, vpn, true).await
        });
        let mut client = tokio_rustls::TlsConnector::from(Arc::new(client_config))
            .connect("sill".try_into().unwrap(), client_io)
            .await
            .unwrap();
        Message::json(kind::HELLO, &serde_json::json!({"appVersion":"0.6.2","build":"8","protocol":1,"device":"Tablet"})).unwrap().write(&mut client).await.unwrap();
        next_kind(&mut client, kind::HOST_SETTINGS).await;
        host.set_door(|d| d.remote_access = false).unwrap();
        let goodbye: Goodbye = serde_json::from_slice(&next_kind(&mut client, kind::GOODBYE).await.payload).unwrap();
        assert_eq!(goodbye.reason, "remoteOff");
        assert!(!goodbye.reconnect);
        assert!(Message::read(&mut client, 4 << 20).await.is_err());
        task.await.unwrap().unwrap();
        assert!(!host.has_sessions());
        assert_eq!(host.identity.lock().unwrap().devices.len(), 1);
    }
    /// A device sends a file to the PC over the real session: TLS, framing, the hub, the store, the lock.
    #[tokio::test]
    #[cfg_attr(
        windows,
        ignore = "run_session needs the input worker, which unit tests don't start on Windows"
    )]
    async fn a_device_sends_a_file_over_the_session_and_the_lock_refuses_the_next() {
        use crate::files::{self, Transfer};
        use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
        use sha2::Digest;
        let host_dir = tempfile::tempdir().unwrap();
        let device_dir = tempfile::tempdir().unwrap();
        let folder = host_dir.path().join("From devices");
        crate::launch::AppSettings { files_folder: Some(folder.clone()), ..Default::default() }
            .save(host_dir.path())
            .unwrap();
        let mut identity = identity::load(host_dir.path()).unwrap();
        let device = identity::load(device_dir.path()).unwrap();
        identity.add_device(&device.fingerprint, "iPad".into(), None).unwrap();
        let server_config = tls::config(&identity).unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(CertificateDer::from(identity.certificate.clone())).unwrap();
        let host = Host::new(identity, "my-pc".into());
        // A new host starts locked on Windows until the session watcher reports; this one is unlocked.
        host.set_lock_reading(Reading::Unlocked);
        host.reconcile_lock(&[]);
        let hub = crate::file_hub::start_for(&host);
        let mut client_config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_root_certificates(roots)
        .with_client_auth_cert(
            vec![CertificateDer::from(device.certificate)],
            PrivatePkcs8KeyDer::from(device.private_key).into(),
        )
        .unwrap();
        client_config.alpn_protocols = vec![b"sill/1".to_vec()];
        let (server_io, client_io) = tokio::io::duplex(256 * 1024);
        let server_host = host.clone();
        let task = tokio::spawn(async move {
            let tls = tokio_rustls::TlsAcceptor::from(Arc::new(server_config)).accept(server_io).await.unwrap();
            run_session(server_host, tls, device.fingerprint, std::net::Ipv6Addr::LOCALHOST.into(), true).await
        });
        let mut client = tokio_rustls::TlsConnector::from(Arc::new(client_config))
            .connect("sill".try_into().unwrap(), client_io)
            .await
            .unwrap();
        Message::json(kind::HELLO, &serde_json::json!({"protocol":1,"device":"iPad","files":1}))
            .unwrap()
            .write(&mut client)
            .await
            .unwrap();
        let list = next_kind(&mut client, kind::WINDOW_LIST).await;
        let list: WindowList = serde_json::from_slice(&list.payload).unwrap();
        assert_eq!(list.files, Some(if cfg!(windows) { files::GIVES } else { files::TAKES }));

        async fn send(client: &mut tokio_rustls::client::TlsStream<tokio::io::DuplexStream>, t: &Transfer) {
            Message::new(files::FILE_TRANSFER, t.payload().unwrap()).write(client).await.unwrap();
        }
        async fn reply(client: &mut tokio_rustls::client::TlsStream<tokio::io::DuplexStream>) -> Transfer {
            Transfer::parse(&next_kind(client, files::FILE_TRANSFER).await.payload).unwrap()
        }
        // Bigger than one part, so it comes in two.
        let bytes: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        let offer = files::File { id: 1, name: "notes.txt".into(), size: bytes.len() as u64, kind: None };
        send(&mut client, &Transfer::offer(3, vec![offer], false)).await;
        assert_eq!(reply(&mut client).await, Transfer::accepted(3));
        for (n, part) in bytes.chunks(files::CHUNK_BYTES).enumerate() {
            let offset = (n * files::CHUNK_BYTES) as u64;
            Message::new(files::FILE_CHUNK, files::chunk::pack(1, bytes.len() as u64, offset, part))
                .write(&mut client)
                .await
                .unwrap();
            assert_eq!(reply(&mut client).await, Transfer::ack(3, 1, offset + part.len() as u64));
        }
        send(&mut client, &Transfer::end(3, 1, files::sha256_text(&sha2::Sha256::digest(&bytes)))).await;
        let done = reply(&mut client).await;
        assert_eq!(done.kept, Some(vec!["notes.txt".to_string()]));
        assert_eq!(done.place.as_deref(), Some("From devices"));
        assert_eq!(std::fs::read(folder.join("notes.txt")).unwrap(), bytes);
        let log = crate::activity::read(host_dir.path(), 10);
        assert_eq!(log[0].title, "Received 1 file from iPad");

        // Locked: the next offer is refused, and the refusal itself still reaches the device.
        host.set_lock_reading(Reading::ScreenLocked);
        let offer = files::File { id: 1, name: "more.txt".into(), size: 3, kind: None };
        send(&mut client, &Transfer::offer(4, vec![offer], false)).await;
        assert_eq!(reply(&mut client).await, Transfer::refused(4, files::Reason::Locked));
        assert!(!folder.join("more.txt").exists());
        drop(client);
        let _ = task.await.unwrap();
        host.files.get().unwrap().quit();
        hub.join().unwrap();
    }
    async fn next_kind(
        stream: &mut tokio_rustls::client::TlsStream<tokio::io::DuplexStream>,
        kind: u8,
    ) -> Message {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let m = Message::read(stream, 4 << 20).await.unwrap();
                if m.kind == kind {
                    return m;
                }
            }
        })
        .await
        .unwrap()
    }
}

#[cfg(test)]
mod regression_tests {
    use super::*;
    fn host() -> (tempfile::TempDir, Arc<Host>) {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::new(identity::load(dir.path()).unwrap(), "host".into());
        (dir, host)
    }
    #[test]
    fn goodbye_uses_android_quit_and_removed_reasons() {
        for (revoked, reason) in [(false, "quit"), (true, "removed")] {
            let msg = goodbye_message(revoked).unwrap();
            let value: serde_json::Value = serde_json::from_slice(&msg.payload).unwrap();
            assert_eq!(msg.kind, kind::GOODBYE);
            assert_eq!(value["reason"], reason);
            assert_eq!(value["reconnect"], !revoked);
        }
    }
    #[test]
    fn icons_cannot_evict_singletons_and_focus_generation_zero_is_excluded() {
        let (_dir, host) = host();
        for i in 0..18 {
            host.publish(
                &format!("app-icon:{i}"),
                Message::new(kind::APP_ICON, vec![1; crate::stage2::CONTROL_CAP]),
            );
        }
        host.publish("apps", Message::new(kind::APP_LIST, b"[]".to_vec()));
        host.publish("focus", Message::new(kind::TEXT_FOCUS, b"{}".to_vec()));
        host.publish("info", Message::new(kind::MAC_INFO, b"{}".to_vec()));
        let initial = host.initial_state(false);
        assert_eq!(initial.len(), 1);
        assert_eq!(initial[0].kind, kind::APP_LIST);
        assert_eq!(host.state.lock().unwrap().len(), 3);
        assert_eq!(host.icons.lock().unwrap().len(), 16);
    }
    #[test]
    fn clients_have_independent_latency_baselines_and_stats_do_not_request_idr() {
        let (_dir, host) = host();
        let stats = |age, rtt| ClientStats {
            recording: None,
            fps: 60,
            device: "Tablet".into(),
            audio_behind_ms: None,
            audio_late: None,
            frame_age_ms: age,
            frame_age_max_ms: None,
            rtt_ms: rtt,
            rtt_max_ms: None,
        };
        host.keyframe.store(false, Ordering::Release);
        host.client_stats(1, &stats(20, 5));
        host.client_stats(2, &stats(2000, 300));
        assert_eq!(host.encode_bitrate(), 15_000_000);
        host.client_stats(2, &stats(2400, 500));
        assert_eq!(host.encode_bitrate(), 11_250_000);
        assert!(!host.keyframe.load(Ordering::Acquire));
    }
    #[test]
    fn initial_join_waiting_does_not_cut_bitrate() {
        let (_dir, host) = host();
        let sink = Arc::new(VideoSink::default());
        sink.queue.lock().unwrap().waiting = true;
        host.sinks.lock().unwrap().insert(1, sink);
        host.video(vec![Message::new(kind::FRAME, vec![1])]);
        assert_eq!(host.encode_bitrate(), 15_000_000);
    }
    #[test]
    fn failed_removal_persistence_keeps_device_and_does_not_notify() {
        let (dir, host) = host();
        let fp = [2; 32];
        host.identity
            .lock()
            .unwrap()
            .add_device(&fp, "device".into(), None)
            .unwrap();
        let fingerprint = identity::encode(&fp);
        // Make the target parent a regular file so persistence must fail on all platforms.
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, b"x").unwrap();
        host.identity.lock().unwrap().directory = blocker;
        let observer = host.closing.subscribe();
        assert!(host.remove_device(&fingerprint).is_err());
        assert!(host.identity.lock().unwrap().paired(&fp));
        assert!(!observer.has_changed().unwrap());
    }
}

#[cfg(test)]
mod audio_tests {
    use super::*;
    use crate::{audio, audio_encoder::EldEncoder};
    fn fixture() -> (tempfile::TempDir, Arc<Host>, Arc<audio::Sink>) {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::new(identity::load(dir.path()).unwrap(), "host".into());
        let sink = Arc::new(audio::Sink::default());
        host.audio_sinks.lock().unwrap().insert(1, sink.clone());
        (dir, host, sink)
    }
    fn enabled(host: &Host, on: bool) {
        host.apply_settings(
            &serde_json::from_value(serde_json::json!({"token":1,"sendAudio":on})).unwrap(),
        );
    }
    fn assert_revocation_holds_desired(change: impl FnOnce(Arc<Host>) + Send + 'static) {
        let (_dir, host, sink) = fixture();
        host.sinks
            .lock()
            .unwrap()
            .insert(1, Arc::new(VideoSink::default()));
        // Keep a legacy video listener so dropping listener 1 does not select None.
        host.sinks
            .lock()
            .unwrap()
            .insert(2, Arc::new(VideoSink::default()));
        enabled(&host, true);
        host.select(StreamSource::Desktop {});
        host.video(vec![Message::new(kind::FRAME, vec![1])]);
        let generation = host.desired.lock().unwrap().generation;
        let revision = host.audio_revision.load(Ordering::Acquire);
        assert!(host.activate_audio(generation, revision, 9));
        let format = audio::format(&EldEncoder::new(480).unwrap(), 9, None).unwrap();
        sink.push(9, &format, audio::packet(9, 0, true, 0., &[7]).unwrap());

        // Suspend revocation at the epoch lock. The new desired state must stay
        // inaccessible until revocation finishes, including its queue clearing.
        let epoch = host.audio_epoch.lock().unwrap();
        let worker_host = host.clone();
        let worker = std::thread::spawn(move || change(worker_host));
        let deadline = Instant::now() + Duration::from_secs(2);
        while host.audio_revision.load(Ordering::Acquire) == revision && Instant::now() < deadline {
            std::thread::yield_now();
        }
        let reached_revocation = host.audio_revision.load(Ordering::Acquire) != revision;
        let mut held_desired = reached_revocation;
        // Give the mutator time to release desired if it has the old unlocked gap.
        let deadline = Instant::now() + Duration::from_millis(25);
        while held_desired && Instant::now() < deadline {
            held_desired = matches!(
                host.desired.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        drop(epoch);
        worker.join().unwrap();
        assert!(reached_revocation, "mutator did not reach revocation");
        assert!(held_desired, "desired was exposed before audio revocation");
        assert_eq!(*host.audio_epoch.lock().unwrap(), None);
        // A removed listener is no longer in clear_audio's map.
        if host.audio_sinks.lock().unwrap().contains_key(&1) {
            assert!(sink.pop(None).is_none());
        }
    }
    #[test]
    fn source_revocation_holds_desired_until_audio_is_cleared() {
        assert_revocation_holds_desired(|host| host.select(StreamSource::None {}));
    }
    #[test]
    fn settings_revocation_holds_desired_until_audio_is_cleared() {
        assert_revocation_holds_desired(|host| enabled(&host, false));
    }
    #[test]
    fn last_audio_listener_revocation_holds_desired() {
        assert_revocation_holds_desired(|host| drop(SessionGuard { host, id: 1 }));
    }
    #[test]
    fn actual_session_picture_settings_and_generation_gate_audio() {
        let (_dir, host, sink) = fixture();
        enabled(&host, true);
        host.select(StreamSource::Desktop {});
        assert!(!host.audio_requested()); // no live session
        host.sinks
            .lock()
            .unwrap()
            .insert(1, Arc::new(VideoSink::default()));
        assert!(host.audio_requested());
        assert!(!host.audio_wanted()); // picture first
        host.video(vec![Message::new(kind::FRAME, vec![1])]);
        assert!(host.audio_wanted());
        let generation = host.desired.lock().unwrap().generation;
        assert!(host.activate_audio(generation, host.audio_revision.load(Ordering::Acquire), 1));
        let format = audio::format(&EldEncoder::new(480).unwrap(), 1, None).unwrap();
        let packet = audio::packet(1, 0, true, wire::now(), &[1, 2]).unwrap();
        host.audio_packets(1, &format, packet.clone());
        host.audio_packets(1, &format, packet.clone()); // burst, not a control send
        assert_eq!(
            sink.pop(None).unwrap(),
            vec![format.clone(), packet.clone()]
        );
        assert_eq!(sink.pop(Some(1)).unwrap(), vec![packet.clone()]);
        assert!(sink.pop(None).is_none());
        host.audio_packets(1, &format, packet.clone());
        let revision = host.audio_revision.load(Ordering::Acquire);
        enabled(&host, false);
        assert_eq!(host.audio_revision.load(Ordering::Acquire), revision + 1);
        assert!(!host.audio_wanted());
        assert!(sink.pop(None).is_none());
        enabled(&host, true);
        assert!(host.audio_wanted());
        assert!(!host.activate_audio(generation, revision, 1));
        host.select(StreamSource::Window { id: 42 });
        assert!(!host.activate_audio(generation, host.audio_revision.load(Ordering::Acquire), 1));
        host.video_for_source(vec![Message::new(kind::FRAME, vec![1])], generation);
        assert!(!host.audio_wanted());
        host.audio_packets(1, &format, packet);
        assert!(sink.pop(None).is_none());
        host.select(StreamSource::None {});
        assert!(!host.audio_requested());
        host.select(StreamSource::Desktop {});
        host.video(vec![]);
        host.shutdown.store(true, Ordering::Release);
        assert!(!host.audio_wanted());
    }
    #[test]
    fn reselects_and_same_process_switches_need_a_picture_from_the_new_generation() {
        let (_dir, host, _) = fixture();
        host.sinks
            .lock()
            .unwrap()
            .insert(1, Arc::new(VideoSink::default()));
        enabled(&host, true);
        let picture = || vec![Message::new(kind::FRAME, vec![1])];
        host.select(StreamSource::Desktop {});
        host.video(picture());
        assert!(host.audio_wanted());
        for source in [
            StreamSource::None {},
            StreamSource::Desktop {},
            StreamSource::Desktop {},
            StreamSource::Window { id: 1 },
            StreamSource::Window { id: 2 },
            StreamSource::Window { id: 1 },
        ] {
            let old = host.desired.lock().unwrap().generation;
            host.select(source);
            let generation = host.desired.lock().unwrap().generation;
            let revision = host.audio_revision.load(Ordering::Acquire);
            assert!(!host.audio_wanted());
            assert!(!host.activate_audio(generation, revision, 1));
            host.video_for_source(picture(), old);
            host.video(vec![Message::new(kind::PARAMETER_SETS, vec![1])]);
            assert!(!host.audio_wanted());
            host.video(picture());
            let wanted = source != (StreamSource::None {});
            assert_eq!(host.audio_wanted(), wanted);
            assert_eq!(host.activate_audio(generation, revision, 1), wanted);
        }
        host.audio_sinks.lock().unwrap().clear();
        let generation = host.desired.lock().unwrap().generation;
        assert!(!host.activate_audio(generation, host.audio_revision.load(Ordering::Acquire), 1));
    }
    #[test]
    fn legacy_settings_load_audio_defaults_and_live_note_persisted_switch() {
        let (dir, host, _) = fixture();
        let mut legacy = serde_json::to_value(Settings::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("sendAudio");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_vec(&legacy).unwrap(),
        )
        .unwrap();
        let reloaded = Host::new(identity::load(dir.path()).unwrap(), "host".into());
        assert!(!reloaded.desired.lock().unwrap().settings.send_audio);
        host.set_audio_note(Some("Device unavailable".into()));
        let state: HostSettings =
            serde_json::from_slice(&host.settings_message(None).unwrap().payload).unwrap();
        assert_eq!(state.audio_note, None);
        enabled(&host, true);
        host.persist_settings().unwrap();
        let state: HostSettings =
            serde_json::from_slice(&host.settings_message(Some(2)).unwrap().payload).unwrap();
        assert_eq!(state.audio_note.as_deref(), Some("Device unavailable"));
        assert_eq!(state.answering, Some(2));
        let reloaded = Host::new(identity::load(dir.path()).unwrap(), "host".into());
        assert!(reloaded.desired.lock().unwrap().settings.send_audio);
    }
    #[tokio::test]
    async fn writer_prioritizes_control_then_audio_over_queued_video_and_wakes_for_audio() {
        let (_dir, host, sink) = fixture();
        let video = Arc::new(VideoSink::default());
        host.sinks.lock().unwrap().insert(1, video.clone());
        enabled(&host, true);
        host.select(StreamSource::Desktop {});
        let mut picture = Message::new(kind::FRAME, vec![1]);
        picture.keyframe = true;
        host.video(vec![picture.clone()]);
        let generation = host.desired.lock().unwrap().generation;
        assert!(host.activate_audio(generation, host.audio_revision.load(Ordering::Acquire), 9));
        let (control, controls) = tokio::sync::mpsc::channel(64);
        let (_media, media_rx) = tokio::sync::mpsc::channel(4);
        let (writer, mut reader) = tokio::io::duplex(4096);
        control
            .try_send(Message::new(kind::PONG, vec![42]))
            .unwrap();
        let format = audio::format(&EldEncoder::new(480).unwrap(), 9, None).unwrap();
        let first = audio::packet(9, 0, true, wire::now() - 3600., &[7; 100]).unwrap();
        host.audio_packets(9, &format, first.clone());
        let task = tokio::spawn(write_messages(
            writer,
            controls,
            media_rx,
            video,
            host.clone(),
            1,
        ));
        assert_eq!(
            Message::read(&mut reader, 4096).await.unwrap().kind,
            kind::PONG
        );
        assert_eq!(
            Message::read(&mut reader, 4096).await.unwrap().payload,
            format.payload
        );
        assert_eq!(Message::read(&mut reader, 4096).await.unwrap(), first);
        assert_eq!(Message::read(&mut reader, 4096).await.unwrap(), picture);
        // No video/control wakes the writer: the audio notification alone must wake it.
        tokio::time::sleep(Duration::from_millis(5)).await;
        let second = audio::packet(9, 1, false, wire::now(), &[8; 100]).unwrap();
        assert!(sink.push(9, &format, second.clone()));
        let got = tokio::time::timeout(Duration::from_millis(200), async {
            loop {
                let msg = Message::read(&mut reader, 4096).await.unwrap();
                if msg.kind == kind::AUDIO {
                    break msg;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(got, second);
        enabled(&host, false);
        // Even a packet already handed to the writer cannot pass the live policy gate.
        sink.push(
            9,
            &format,
            audio::packet(9, 2, false, wire::now(), &[9]).unwrap(),
        );
        control
            .send(Message::new(kind::PONG, vec![43]))
            .await
            .unwrap();
        loop {
            let msg = Message::read(&mut reader, 4096).await.unwrap();
            assert_ne!(msg.kind, kind::AUDIO);
            if msg.kind == kind::PONG {
                break;
            }
        }
        control.send(goodbye_message(false).unwrap()).await.unwrap();
        while Message::read(&mut reader, 4096).await.unwrap().kind != kind::GOODBYE {}
        task.await.unwrap().unwrap();
    }
    #[tokio::test]
    async fn writer_yields_to_video_after_eight_audio_packets() {
        let (_dir, host, sink) = fixture();
        let video = Arc::new(VideoSink::default());
        host.sinks.lock().unwrap().insert(1, video.clone());
        enabled(&host, true);
        host.select(StreamSource::Desktop {});
        let parameters = Message::new(kind::PARAMETER_SETS, vec![4, 3]);
        let mut picture = Message::new(kind::FRAME, vec![1]);
        picture.keyframe = true;
        for _ in 0..2 {
            host.video(vec![parameters.clone(), picture.clone()]);
        }
        let generation = host.desired.lock().unwrap().generation;
        assert!(host.activate_audio(generation, host.audio_revision.load(Ordering::Acquire), 9));
        let format = audio::format(&EldEncoder::new(480).unwrap(), 9, None).unwrap();
        for seq in 0..17 {
            sink.push(
                9,
                &format,
                audio::packet(9, seq, seq == 0, 0., &[7]).unwrap(),
            );
        }
        let (control, controls) = tokio::sync::mpsc::channel(4);
        let (_media, media_rx) = tokio::sync::mpsc::channel(4);
        let pong = Message::new(kind::PONG, vec![42]);
        control.try_send(pong.clone()).unwrap();
        let (writer, mut reader) = tokio::io::duplex(4096);
        let task = tokio::spawn(write_messages(writer, controls, media_rx, video, host, 1));
        tokio::time::timeout(Duration::from_secs(2), async {
            assert_eq!(Message::read(&mut reader, 4096).await.unwrap(), pong);
            assert_eq!(Message::read(&mut reader, 4096).await.unwrap(), format);
            for group in 0..2 {
                for offset in 0..8 {
                    let packet = Message::read(&mut reader, 4096).await.unwrap();
                    assert_eq!(packet.kind, kind::AUDIO);
                    assert_eq!(packet.payload[0], 2);
                    assert_eq!(
                        packet,
                        audio::packet(9, group * 8 + offset, group + offset == 0, 0., &[7])
                            .unwrap()
                    );
                }
                assert_eq!(Message::read(&mut reader, 4096).await.unwrap(), parameters);
                assert_eq!(Message::read(&mut reader, 4096).await.unwrap(), picture);
            }
            assert_eq!(
                Message::read(&mut reader, 4096).await.unwrap(),
                audio::packet(9, 16, false, 0., &[7]).unwrap()
            );
            control.send(goodbye_message(false).unwrap()).await.unwrap();
            while Message::read(&mut reader, 4096).await.unwrap().kind != kind::GOODBYE {}
            task.await.unwrap().unwrap();
        })
        .await
        .unwrap();
    }
    #[tokio::test]
    async fn writer_resends_format_after_an_epoch_gate_dropped_the_previous_batch() {
        let (_dir, host, sink) = fixture();
        let video = Arc::new(VideoSink::default());
        host.sinks.lock().unwrap().insert(1, video.clone());
        enabled(&host, true);
        host.select(StreamSource::Desktop {});
        host.video(vec![Message::new(kind::FRAME, vec![1])]);
        let generation = host.desired.lock().unwrap().generation;
        let revision = host.audio_revision.load(Ordering::Acquire);
        assert!(host.activate_audio(generation, revision, 8));
        let format = audio::format(&EldEncoder::new(480).unwrap(), 9, None).unwrap();
        let packet = audio::packet(9, 1, true, wire::now(), &[7]).unwrap();
        // Simulate audio already queued when its live epoch was revoked.
        sink.push(9, &format, packet.clone());
        video.queue.lock().unwrap().batches.clear();
        let (control, controls) = tokio::sync::mpsc::channel(4);
        let (media, media_rx) = tokio::sync::mpsc::channel(4);
        let sentinel = Message::new(kind::THUMBNAIL, vec![42]);
        media.try_send(sentinel.clone()).unwrap();
        let (writer, mut reader) = tokio::io::duplex(4096);
        let task = tokio::spawn(write_messages(
            writer,
            controls,
            media_rx,
            video,
            host.clone(),
            1,
        ));
        // Media comes after audio: this proves the stale format/packet have both passed the gate.
        assert_eq!(Message::read(&mut reader, 4096).await.unwrap(), sentinel);
        assert!(host.activate_audio(generation, revision, 9));
        host.audio_packets(9, &format, packet.clone());
        assert_eq!(Message::read(&mut reader, 4096).await.unwrap(), format);
        assert_eq!(Message::read(&mut reader, 4096).await.unwrap(), packet);
        control.send(goodbye_message(false).unwrap()).await.unwrap();
        while Message::read(&mut reader, 4096).await.unwrap().kind != kind::GOODBYE {}
        task.await.unwrap().unwrap();
    }
    #[tokio::test]
    async fn writer_finishes_video_batch_before_audio_but_controls_can_interrupt() {
        let (_dir, host, sink) = fixture();
        let video = Arc::new(VideoSink::default());
        host.sinks.lock().unwrap().insert(1, video.clone());
        enabled(&host, true);
        host.select(StreamSource::Desktop {});
        let parameters = Message::new(kind::PARAMETER_SETS, vec![4, 3]);
        let mut picture = Message::new(kind::FRAME, vec![1]);
        picture.keyframe = true;
        host.video(vec![parameters.clone(), picture.clone()]);
        let generation = host.desired.lock().unwrap().generation;
        assert!(host.activate_audio(generation, host.audio_revision.load(Ordering::Acquire), 9));
        let (control, controls) = tokio::sync::mpsc::channel(4);
        let (_media, media_rx) = tokio::sync::mpsc::channel(4);
        let (writer, mut reader) = tokio::io::duplex(1);
        let task = tokio::spawn(write_messages(
            writer,
            controls,
            media_rx,
            video,
            host.clone(),
            1,
        ));
        let mut prefix = [0];
        reader.read_exact(&mut prefix).await.unwrap();
        assert_eq!(prefix, [kind::PARAMETER_SETS]);
        // The first message is blocked halfway through its header; its FRAME is still pending.
        let format = audio::format(&EldEncoder::new(480).unwrap(), 9, None).unwrap();
        let packet = audio::packet(9, 0, true, wire::now(), &[7]).unwrap();
        sink.push(9, &format, packet.clone());
        let pong = Message::new(kind::PONG, vec![42]);
        control.send(pong.clone()).await.unwrap();
        let mut rest = vec![0; wire::HEADER_LEN - 1 + parameters.payload.len()];
        reader.read_exact(&mut rest).await.unwrap();
        assert_eq!(Message::read(&mut reader, 4096).await.unwrap(), pong);
        assert_eq!(Message::read(&mut reader, 4096).await.unwrap(), picture);
        assert_eq!(Message::read(&mut reader, 4096).await.unwrap(), format);
        assert_eq!(Message::read(&mut reader, 4096).await.unwrap(), packet);
        control.send(goodbye_message(false).unwrap()).await.unwrap();
        while Message::read(&mut reader, 4096).await.unwrap().kind != kind::GOODBYE {}
        task.await.unwrap().unwrap();
    }
}

#[cfg(test)]
mod stage4b_tests {
    use super::*;
    fn host() -> (tempfile::TempDir, Arc<Host>) {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::new(identity::load(dir.path()).unwrap(), "my-pc".into());
        (dir, host)
    }
    fn window(id: u32) -> WindowInfo {
        WindowInfo {
            id,
            title: "private title".into(),
            app_name: "private app".into(),
            bundle_id: "private.exe".into(),
            width: 800,
            height: 600,
        }
    }
    #[test]
    fn last_disconnect_during_uac_clears_source_without_a_device_pick() {
        let (_dir, h) = host();
        h.select(StreamSource::Window { id: 7 });
        h.desired.lock().unwrap().viewport_received = true;
        h.sinks
            .lock()
            .unwrap()
            .insert(1, Arc::new(VideoSink::default()));
        h.set_lock_reading(Reading::SecureDesktop);
        h.select(StreamSource::None {}); // device picks remain refused
        assert_eq!(
            h.desired.lock().unwrap().source,
            StreamSource::Window { id: 7 }
        );
        drop(SessionGuard {
            host: h.clone(),
            id: 1,
        });
        assert!(!h.has_sessions());
        assert_eq!(h.desired.lock().unwrap().source, StreamSource::None {});
        assert!(!h.desired.lock().unwrap().viewport_received);
        assert!(!h.restore.lock().unwrap().pending());
        h.set_lock_reading(Reading::Unlocked);
        h.reconcile_lock(&[7]);
        h.sinks
            .lock()
            .unwrap()
            .insert(2, Arc::new(VideoSink::default()));
        assert_eq!(h.desired.lock().unwrap().source, StreamSource::None {});
    }
    #[test]
    fn delayed_last_disconnect_cleanup_preserves_a_new_listeners_source_and_viewport() {
        let (_dir, h) = host();
        h.select(StreamSource::Window { id: 7 });
        h.desired.lock().unwrap().viewport_received = true;
        h.set_lock_reading(Reading::SecureDesktop);
        h.sinks
            .lock()
            .unwrap()
            .insert(2, Arc::new(VideoSink::default()));
        // An old SessionGuard already observed zero listeners before this
        // connection arrived. clear_source must recheck under the restore lock.
        let pending = h.restore.lock().unwrap().pending();
        h.clear_source().unwrap();
        assert_eq!(
            h.desired.lock().unwrap().source,
            StreamSource::Window { id: 7 }
        );
        assert!(h.desired.lock().unwrap().viewport_received);
        assert_eq!(h.restore.lock().unwrap().pending(), pending);
    }
    #[test]
    fn none_before_lock_stays_none_after_unlock_with_a_connected_device() {
        for reading in [Reading::ScreenLocked, Reading::OffConsole] {
            let (_dir, h) = host();
            h.sinks
                .lock()
                .unwrap()
                .insert(1, Arc::new(VideoSink::default()));
            h.set_lock_reading(reading);
            h.reconcile_lock(&[]);
            assert!(!h.restore.lock().unwrap().pending());
            h.set_lock_reading(Reading::Unlocked);
            h.reconcile_lock(&[]);
            assert!(!h.waiting_for_unlock_catalog());
            assert_eq!(h.desired.lock().unwrap().source, StreamSource::None {});
        }
    }
    #[test]
    fn upkeep_keeps_epoch_and_initial_apps_until_the_fresh_catalog_barrier_opens() {
        let (_dir, h) = host();
        h.publish("apps", Message::new(kind::APP_LIST, b"[]".to_vec()));
        let mut initial = h.initial_state(false);
        let mut epoch = h.catalog_revision.load(Ordering::Acquire);
        let before = initial.clone();
        let old_epoch = epoch;
        h.set_lock_reading(Reading::ScreenLocked);
        assert!(h.upkeep_initial(&mut epoch, &mut initial, false).is_none());
        assert_eq!(epoch, old_epoch);
        assert_eq!(initial, before);
        h.set_lock_reading(Reading::Unlocked);
        assert!(h.waiting_for_unlock_catalog());
        assert!(h.upkeep_initial(&mut epoch, &mut initial, false).is_none());
        assert_eq!(epoch, old_epoch);
        assert_eq!(initial, before);
        // No changed app payload/event is needed to resend after unlocking.
        h.publish("apps", Message::new(kind::APP_LIST, b"[]".to_vec()));
        h.reconcile_lock(&[]);
        let (changed, messages) = h.upkeep_initial(&mut epoch, &mut initial, false).unwrap();
        assert!(changed);
        assert_eq!(epoch, h.catalog_revision.load(Ordering::Acquire));
        assert!(initial.is_empty());
        assert_eq!(messages.len(), 1);
        assert_eq!(
            h.outgoing(messages[0].clone()).unwrap().kind,
            kind::APP_LIST
        );
        let (changed, messages) = h.upkeep_initial(&mut epoch, &mut initial, false).unwrap();
        assert!(!changed);
        assert!(messages.is_empty());
    }
    #[test]
    fn refused_selects_do_not_change_restore_or_restart_even_after_unlock() {
        for handled in [
            Reading::ScreenLocked,
            Reading::OffConsole,
            Reading::Unlocked,
        ] {
            let (_dir, h) = host();
            h.sinks
                .lock()
                .unwrap()
                .insert(1, Arc::new(VideoSink::default()));
            h.select(StreamSource::Window { id: 7 });
            h.set_lock_reading(Reading::ScreenLocked);
            h.reconcile_lock(&[]);
            h.set_lock_reading(handled);
            let before = h.desired.lock().unwrap().clone();
            let revision = h.restore.lock().unwrap().revision();
            let pending = *h.unlock_pending.lock().unwrap();
            h.try_select_at(StreamSource::Window { id: 42 }, Reading::ScreenLocked)
                .unwrap();
            assert_eq!(*h.desired.lock().unwrap(), before);
            assert_eq!(h.restore.lock().unwrap().revision(), revision);
            assert_eq!(*h.unlock_pending.lock().unwrap(), pending);
            h.set_lock_reading(Reading::Unlocked);
            h.reconcile_lock(&[7, 42]);
            assert_eq!(
                h.desired.lock().unwrap().source,
                StreamSource::Window { id: 7 }
            );
        }
    }
    #[test]
    fn uac_picks_preserve_source_and_explicit_none_survives_lock_reconciliation() {
        let (_dir, h) = host();
        h.sinks
            .lock()
            .unwrap()
            .insert(1, Arc::new(VideoSink::default()));
        h.select(StreamSource::Window { id: 7 });
        h.set_lock_reading(Reading::SecureDesktop);
        let before = h.desired.lock().unwrap().clone();
        for source in [
            StreamSource::Desktop {},
            StreamSource::None {},
            StreamSource::Window { id: 9 },
        ] {
            h.try_select_at(source, Reading::Unlocked).unwrap();
            assert_eq!(*h.desired.lock().unwrap(), before);
        }
        h.set_lock_reading(Reading::ScreenLocked);
        h.reconcile_lock(&[]);
        h.select(StreamSource::None {});
        h.reconcile_lock(&[]);
        assert_eq!(h.desired.lock().unwrap().source, StreamSource::None {});
        h.set_lock_reading(Reading::Unlocked);
        h.reconcile_lock(&[7]);
        assert_eq!(h.desired.lock().unwrap().source, StreamSource::None {});
    }
    #[test]
    fn unlock_catalog_barrier_hides_stale_lists_and_rejects_old_epoch_reads() {
        let (_dir, h) = host();
        h.sinks
            .lock()
            .unwrap()
            .insert(1, Arc::new(VideoSink::default()));
        h.catalog.send_replace(vec![window(7)]);
        h.select(StreamSource::Window { id: 7 });
        let stale = h.catalog_message().unwrap();
        let old = h.lock_snapshot();
        h.set_lock_reading(Reading::ScreenLocked);
        h.reconcile_lock(&[]);
        h.set_lock_reading(Reading::Unlocked);
        assert!(h.waiting_for_unlock_catalog());
        let direct: WindowList =
            serde_json::from_slice(&h.catalog_message().unwrap().payload).unwrap();
        assert!(direct.windows.is_empty());
        assert!(h.outgoing(stale).is_none());
        h.reconcile_lock_at(&[7], old);
        assert!(h.waiting_for_unlock_catalog());
        h.reconcile_lock(&[7]);
        assert!(!h.waiting_for_unlock_catalog());
        assert_eq!(
            h.desired.lock().unwrap().source,
            StreamSource::Window { id: 7 }
        );
        let list: WindowList =
            serde_json::from_slice(&h.catalog_message().unwrap().payload).unwrap();
        assert_eq!(list.locked, None);
        assert_eq!(list.windows.len(), 1);
    }
    #[test]
    fn relock_during_catalog_wait_sends_the_new_locked_list() {
        let (_dir, h) = host();
        h.set_lock_reading(Reading::ScreenLocked);
        h.set_lock_reading(Reading::Unlocked);
        assert!(h.waiting_for_unlock_catalog());
        h.set_lock_reading(Reading::OffConsole);
        let message = h.outgoing(h.catalog_message().unwrap()).unwrap();
        let list: WindowList = serde_json::from_slice(&message.payload).unwrap();
        assert_eq!(list.locked, Some(true));
        assert_eq!(list.off_console, Some(true));
    }
    #[test]
    fn a_lock_holds_back_file_parts_and_offers_but_lets_refusals_and_cancels_through() {
        use crate::files::{self, Reason, Transfer};
        let (_dir, h) = host();
        h.set_lock_reading(Reading::Unlocked);
        h.reconcile_lock(&[]);
        let transfer = |t: Transfer| Message::new(files::FILE_TRANSFER, t.payload().unwrap());
        let part = Message::new(files::FILE_CHUNK, files::chunk::pack(1, 3, 0, b"abc"));
        let offer = transfer(Transfer::offer(1, vec![], true));
        let ack = transfer(Transfer::ack(1, 1, 3));
        let refused = transfer(Transfer::refused(2, Reason::Locked));
        let cancel = transfer(Transfer::cancel(1, Reason::Locked));
        for m in [&part, &offer, &ack, &refused, &cancel] {
            assert!(h.outgoing(m.clone()).is_some());
        }
        for reading in [Reading::SecureDesktop, Reading::ScreenLocked, Reading::OffConsole] {
            h.set_lock_reading(reading);
            for m in [&part, &offer, &ack] {
                assert!(h.outgoing(m.clone()).is_none(), "{reading:?} {}", m.kind);
            }
            for m in [&refused, &cancel] {
                assert_eq!(h.outgoing(m.clone()).as_ref(), Some(m));
            }
        }
    }
    #[test]
    fn unlocked_list_is_byte_identical_and_secure_desktop_does_not_lock_list() {
        let (_dir, h) = host();
        let before = h.catalog_message().unwrap();
        assert_eq!(
            String::from_utf8(before.payload.clone()).unwrap(),
            format!(
                r#"{{"macName":"my-pc","windows":[],"active":{{"none":{{}}}},"protocol":1,"hostVersion":"{}","clipboard":2,"desktopDisplays":1,"desktopDisplay":1,"desktopDisplayNames":[],"recordings":1}}"#,
                env!("CARGO_PKG_VERSION")
            )
        );
        assert_eq!(h.outgoing(before.clone()).unwrap(), before);
        h.set_lock_reading(Reading::SecureDesktop);
        assert_eq!(h.catalog_message().unwrap().payload, before.payload);
        for reading in [Reading::ScreenLocked, Reading::OffConsole] {
            h.set_lock_reading(reading);
            let list = h.outgoing(before.clone()).unwrap();
            let value: serde_json::Value = serde_json::from_slice(&list.payload).unwrap();
            assert_eq!(value["locked"], true);
            assert_eq!(value["windows"], serde_json::json!([]));
            assert_eq!(
                value.get("offConsole").is_some(),
                reading == Reading::OffConsole
            );
            for key in [
                "clipboard",
                "desktopDisplays",
                "desktopDisplay",
                "desktopDisplayNames",
                "offConsoleView",
            ] {
                assert!(value.get(key).is_none());
            }
        }
        h.set_lock_reading(Reading::Unlocked);
        h.reconcile_lock(&[]); // first fresh post-unlock catalog
        assert_eq!(h.catalog_message().unwrap().payload, before.payload);
    }
    #[test]
    fn coalesced_lock_unlock_restores_and_a_newer_pick_wins() {
        let (_dir, h) = host();
        h.sinks
            .lock()
            .unwrap()
            .insert(1, Arc::new(VideoSink::default()));
        h.catalog.send_replace(vec![window(1), window(2)]);
        h.select(StreamSource::Window { id: 1 });
        let first = h.desired.lock().unwrap().generation;
        h.set_lock_reading(Reading::ScreenLocked);
        h.set_lock_reading(Reading::Unlocked);
        h.reconcile_lock(&[1, 2]);
        assert_eq!(
            h.desired.lock().unwrap().source,
            StreamSource::Window { id: 1 }
        );
        assert!(h.desired.lock().unwrap().generation > first);
        h.set_lock_reading(Reading::ScreenLocked);
        h.reconcile_lock(&[]);
        assert_eq!(h.desired.lock().unwrap().source, StreamSource::Desktop {});
        h.set_lock_reading(Reading::Unlocked);
        h.select(StreamSource::Window { id: 2 });
        h.reconcile_lock(&[1, 2]);
        assert_eq!(
            h.desired.lock().unwrap().source,
            StreamSource::Window { id: 2 }
        );
        h.set_lock_reading(Reading::SecureDesktop);
        h.set_lock_reading(Reading::Unlocked);
        h.reconcile_lock(&[1, 2]);
        assert_eq!(
            h.desired.lock().unwrap().source,
            StreamSource::Window { id: 2 }
        );
        h.set_lock_reading(Reading::ScreenLocked);
        h.reconcile_lock(&[]);
        h.set_lock_reading(Reading::Unlocked);
        h.reconcile_lock(&[]);
        assert_eq!(h.desired.lock().unwrap().source, StreamSource::Desktop {});
    }
    #[tokio::test]
    async fn final_writer_drops_queued_private_data_and_sanitizes_old_lists_and_menus() {
        for reading in [Reading::ScreenLocked, Reading::OffConsole] {
            let (_dir, h) = host();
            h.catalog.send_replace(vec![window(1)]);
            h.select(StreamSource::Window { id: 1 });
            let old_list = h.catalog_message().unwrap();
            let old_gate = h.lock_snapshot();
            h.set_lock_reading(reading);
            let gate = h.lock_snapshot();
            let (tx, rx) = tokio::sync::mpsc::channel(64);
            let (_media_tx, media_rx) = tokio::sync::mpsc::channel(4);
            for k in [
                kind::THUMBNAIL,
                kind::APP_ICON,
                kind::APP_LIST,
                kind::CURSOR_SHAPE,
                kind::MAC_POINTER,
                kind::CLIPBOARD,
                kind::AUDIO,
                kind::TEXT_FOCUS,
            ] {
                tx.send(Message::new(k, b"private".to_vec())).await.unwrap();
            }
            tx.send(old_list).await.unwrap();
            tx.send(Message::json(kind::MAC_MENU,&serde_json::json!({"version":99,"appName":"private","menus":[{"title":"private"}],"answering":17})).unwrap()).await.unwrap();
            for picture in [Picture::Source, Picture::Secure, Picture::Placeholder] {
                for epoch in [old_gate.epoch, gate.epoch] {
                    let mut m = Message::new(kind::FRAME, vec![picture as u8]);
                    m.keyframe = true;
                    m.video = Some(lock_policy::VideoTag { picture, epoch });
                    tx.send(m).await.unwrap();
                }
            }
            tx.send(Message::new(kind::PONG, vec![7])).await.unwrap();
            tx.send(goodbye_message(false).unwrap()).await.unwrap();
            let (server, mut client) = tokio::io::duplex(65536);
            let task = tokio::spawn(write_messages(
                server,
                rx,
                media_rx,
                Arc::new(VideoSink::default()),
                h,
                1,
            ));
            let mut frames = vec![];
            loop {
                let m = Message::read(&mut client, wire::CLIENT_CAP).await.unwrap();
                match m.kind {
                    kind::WINDOW_LIST => {
                        let v: serde_json::Value = serde_json::from_slice(&m.payload).unwrap();
                        assert_eq!(v["locked"], true);
                        assert_eq!(v["windows"], serde_json::json!([]));
                    }
                    kind::MAC_MENU => {
                        let v: serde_json::Value = serde_json::from_slice(&m.payload).unwrap();
                        assert_eq!(v["note"], "The PC is locked.");
                        assert_eq!(v["answering"], 17);
                        assert!(!String::from_utf8_lossy(&m.payload).contains("private"));
                    }
                    kind::FRAME => frames.push(m.payload[0]),
                    kind::PONG => assert_eq!(m.payload, vec![7]),
                    kind::GOODBYE => break,
                    _ => panic!("private kind {} escaped gate", m.kind),
                }
            }
            assert_eq!(
                frames,
                if reading == Reading::ScreenLocked {
                    vec![Picture::Secure as u8, Picture::Placeholder as u8]
                } else {
                    vec![Picture::Placeholder as u8]
                }
            );
            task.await.unwrap().unwrap();
        }
    }
    #[test]
    fn settings_and_display_restarts_preserve_the_window_remembered_at_lock() {
        let (_dir, h) = host();
        h.sinks
            .lock()
            .unwrap()
            .insert(1, Arc::new(VideoSink::default()));
        h.select(StreamSource::Window { id: 1 });
        h.set_lock_reading(Reading::ScreenLocked);
        h.reconcile_lock(&[]);
        h.apply_settings(
            &serde_json::from_value(serde_json::json!({"token":1,"virtualDisplay":true})).unwrap(),
        );
        h.restart(StreamSource::Desktop {}).unwrap(); // display topology refresh
        h.set_lock_reading(Reading::Unlocked);
        h.reconcile_lock(&[1]);
        assert_eq!(
            h.desired.lock().unwrap().source,
            StreamSource::Window { id: 1 }
        );
    }
    #[test]
    fn concurrent_unlock_restore_never_overwrites_a_new_pick() {
        let (_dir, h) = host();
        h.sinks
            .lock()
            .unwrap()
            .insert(1, Arc::new(VideoSink::default()));
        for _ in 0..64 {
            h.select(StreamSource::Window { id: 1 });
            h.set_lock_reading(Reading::ScreenLocked);
            h.reconcile_lock(&[]);
            h.set_lock_reading(Reading::Unlocked);
            std::thread::scope(|s| {
                let barrier = Arc::new(std::sync::Barrier::new(2));
                let other = barrier.clone();
                let h = &h;
                s.spawn(move || {
                    other.wait();
                    h.reconcile_lock(&[1, 2]);
                });
                barrier.wait();
                h.select(StreamSource::Window { id: 2 });
            });
            assert_eq!(
                h.desired.lock().unwrap().source,
                StreamSource::Window { id: 2 }
            );
        }
    }
    #[test]
    fn old_picture_cannot_escape_after_a_complete_lock_cycle() {
        let (_dir, h) = host();
        let old = h.lock_snapshot();
        let mut m = Message::new(kind::FRAME, vec![1]);
        m.video = Some(lock_policy::VideoTag {
            picture: Picture::Source,
            epoch: old.epoch,
        });
        assert!(h.outgoing(m.clone()).is_some());
        h.set_lock_reading(Reading::ScreenLocked);
        h.set_lock_reading(Reading::Unlocked);
        assert!(h.outgoing(m).is_none());
    }
}
