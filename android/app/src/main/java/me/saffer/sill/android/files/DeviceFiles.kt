package me.saffer.sill.android.files

import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.util.Log
import android.webkit.MimeTypeMap
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit

/**
 * Files and photos between this device and the Mac (DeviceFiles.swift on Android): the transfer engine on
 * its own thread, files read through the ContentResolver, received ones kept through MediaStore (Downloads,
 * Pictures and Movies: no storage permission), and the card's and rows' state.
 * SillClient feeds it the session's kind 49/34 and window lists; the UI reads its state on the main thread.
 */
class DeviceFiles(private val app: Context) {
    /** The session as the engine sees it; SillClient sets it at start. */
    interface Host {
        val session: Any?
        fun send(session: Any, kind: Int, payload: ByteArray)
        fun sendFile(session: Any, kind: Int, payload: ByteArray): Transfers.Sent
        fun sendAfterFile(session: Any, kind: Int, payload: ByteArray)
        val lastInputAt: Double?
        /** The computer connected or being reconnected to; nil before any. */
        val macID: String?
        val macName: String
    }

    var host: Host? = null

    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadScheduledExecutor { r -> Thread(r, "palmdesk-files").apply { isDaemon = true } }
    private val prefs = app.getSharedPreferences("files", Context.MODE_PRIVATE)
    private val inbox = MediaInbox(app.contentResolver)
    private val clock = { SystemClock.elapsedRealtime() / 1000.0 }
    private val engine = Transfers(object : Transfers.Link {
        override val current: Any? get() = host?.session
        override fun send(session: Any, kind: Int, payload: ByteArray) { host?.send(session, kind, payload) }
        override fun sendFile(session: Any, kind: Int, payload: ByteArray) = host?.sendFile(session, kind, payload) ?: Transfers.Sent.GONE
        override fun sendAfterFile(session: Any, kind: Int, payload: ByteArray) { host?.sendAfterFile(session, kind, payload) }
        override val lastInputAt: Double? get() = host?.lastInputAt
    }, inbox, clock)
    private var ticker: ScheduledFuture<*>? = null

    // The UI's state: main thread.
    var outgoing by mutableStateOf<OutgoingFiles?>(null); private set
    var incoming by mutableStateOf<IncomingFiles?>(null); private set
    /** The Mac's `WindowList.files`; nil from an older Mac. */
    var hostFiles by mutableStateOf<Int?>(null); private set
    var askBefore by mutableStateOf(prefs.getBoolean(ASK_KEY, true)); private set
    /** What Show opens: the last kept file, or the Downloads list for many. */
    var lastKept by mutableStateOf<List<Uri>>(emptyList()); private set
    var notice by mutableStateOf<FilesNotice?>(null); private set
    /** What was chosen while its Mac could not take it: sent to that Mac, and no other, as soon as it can. */
    var waiting by mutableStateOf<HeldFiles<Uri>?>(null); private set
    /** Whether the connected Mac is locked. */
    var hostLocked by mutableStateOf(false); private set
    /** What the outgoing transfer was given, and which Mac it was for: Try Again sends what is missing. */
    private var given: HeldFiles<Uri>? = null

    init {
        engine.context = Transfers.Context(askBefore = askBefore)
        engine.onOutgoing = { o -> main.post { outgoing = o } }
        engine.onIncoming = { i ->
            val kept = if (i.isOver) inbox.takeKept() else null
            main.post { incoming = i; kept?.let { lastKept = it } }
        }
        engine.onDropped = { main.post { notice = FilesNotice.BUSY } }
    }

    val sending get() = outgoing?.isOver == false
    val receiving get() = incoming?.isOver == false

    fun changeAskBefore(on: Boolean) {
        askBefore = on
        prefs.edit().putBoolean(ASK_KEY, on).apply()
        val ctx = engine.context
        worker.execute { engine.context = ctx.copy(askBefore = on) }
    }

    /** How the transfer's window is sized: away from home, the link behind. Main thread. */
    fun linkContext(away: Boolean, linkBehind: Boolean) {
        val ask = askBefore
        worker.execute { engine.context = Transfers.Context(away, linkBehind, ask) }
    }

    // MARK: From SillClient

    fun onWindowList(list: me.saffer.sill.android.protocol.WindowList) {
        hostFiles = list.files
        hostLocked = list.locked == true
        val held = waiting
        if (held != null && !hostLocked && !sending && (held.macID == null || held.macID == host?.macID)) {
            waiting = null
            if ((list.files ?: 0) >= FilePolicy.TAKES) send(held.items) else notice = FilesNotice.NOT_TAKING
        }
        if (list.locked == true && engine.busy) worker.execute { engine.stop(FileReason.LOCKED, tellPeer = true) }
    }

    /** A kind 49 or 34: any thread. */
    fun onMessage(kind: Int, payload: ByteArray, session: Any) {
        worker.execute {
            when (kind) {
                me.saffer.sill.android.protocol.Kind.FILE_TRANSFER -> FileTransfer.parse(payload)?.let { engine.received(it, session) }
                me.saffer.sill.android.protocol.Kind.FILE_CHUNK -> engine.receivedPart(payload, session)
            }
            keepTicking()
        }
    }

    /** The session's file lane has room: writer thread. */
    fun onRoom() { worker.execute { engine.roomCame() } }

    fun onSessionEnded() {
        hostFiles = null
        hostLocked = false
        worker.execute { engine.stop(FileReason.LOST, tellPeer = false) }
    }

    // MARK: The person's actions (main thread)

    /** Files another app shared to Palmdesk. */
    fun share(uris: List<Uri>) = send(uris)

    /**
     * Sent now, or held until a Mac that takes files is connected and unlocked. The picker and the share sheet put
     * Palmdesk in the background, which can end the session, so what was chosen often arrives before the Mac is back.
     */
    fun send(uris: List<Uri>) {
        if (uris.isEmpty()) return
        val session = host?.session
        val takes = hostFiles
        if (session == null || takes == null || hostLocked) { hold(uris, host?.macID, host?.macName); return }
        // Kinds 49/34 go only to a Mac that takes files (FilePolicy.TAKES).
        if (takes < FilePolicy.TAKES) { notice = FilesNotice.NOT_TAKING; return }
        if (sending) { notice = FilesNotice.BUSY; return }
        val resolver = app.contentResolver
        val now = HeldFiles(uris, emptyList(), host?.macID, host?.macName)
        worker.execute {
            if (!engine.sending) main.post { given = now }
            engine.send(uris.map { UriSource(resolver, it) }, session)
            keepTicking()
        }
    }

    /** The files held for the Mac are let go. */
    fun cancelWaiting() { waiting = null }

    private fun hold(uris: List<Uri>, macID: String?, mac: String?) {
        // Added to what waits for the same computer; what waited for another gives way to this choice.
        val before = waiting?.takeIf { it.macID == macID }?.items.orEmpty()
        val held = HeldFiles(before + uris, List(before.size + uris.size) { "" }, macID, mac.takeIf { macID != null })
        waiting = held
        val resolver = app.contentResolver
        worker.execute {
            val names = held.items.map { UriSource.nameOf(resolver, it) }
            main.post { if (waiting === held) waiting = held.copy(names = names) }
        }
    }

    /** Try Again: what did not arrive, to the Mac it was for. */
    fun retry() {
        val o = outgoing?.takeIf { it.isOver } ?: return
        val g = given ?: return
        outgoing = null
        val left = g.items.drop(o.arrived)
        if (g.macID == host?.macID) send(left) else hold(left, g.macID, g.mac)
    }

    fun cancelSending() = worker.execute { engine.cancel() }
    fun accept() = worker.execute { engine.acceptIncoming() }
    fun decline() = worker.execute { engine.declineIncoming() }
    fun cancelReceiving() = worker.execute { engine.cancelIncoming() }
    fun getFiles() {
        val session = host?.session ?: return
        worker.execute { engine.pickFiles(session); keepTicking() }
    }

    /** The card's end or notice leaves; what still runs or waits stays. */
    fun dismiss() {
        if (notice != null) { notice = null; return }
        outgoing = outgoing?.takeIf { !it.isOver }; incoming = incoming?.takeIf { !it.isOver }
    }

    fun act(act: FilesCard.Act) {
        when (act) {
            FilesCard.Act.DECLINE -> decline()
            FilesCard.Act.ACCEPT -> accept()
            FilesCard.Act.SHOW -> runCatching { app.startActivity(showIntent()) }
            FilesCard.Act.RETRY -> retry()
            FilesCard.Act.DISMISS -> dismiss()
            FilesCard.Act.CANCEL_WAITING -> cancelWaiting()
            FilesCard.Act.CANCEL_SENDING -> cancelSending()
            FilesCard.Act.CANCEL_RECEIVING -> cancelReceiving()
        }
    }

    /** Show: the file kept, the newest of several photos and videos (the gallery has the rest), or Downloads. */
    fun showIntent(): Intent {
        val media = lastKept.isNotEmpty() && lastKept.all { it.pathSegments.any { p -> p == "images" || p == "video" } }
        val one = if (media) lastKept.last() else lastKept.singleOrNull()
        return if (one != null) Intent(Intent.ACTION_VIEW, one).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        else Intent(android.app.DownloadManager.ACTION_VIEW_DOWNLOADS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }

    private fun keepTicking() {
        if (ticker != null || !engine.busy) return
        val ms = (Transfers.TICK_EVERY * 1000).toLong()
        ticker = worker.scheduleWithFixedDelay({
            engine.tick()
            if (!engine.busy) { ticker?.cancel(false); ticker = null }
        }, ms, ms, TimeUnit.MILLISECONDS)
    }

    companion object {
        const val ASK_KEY = "askBeforeReceiving"
    }
}

/** A file the person picked or shared, read through the ContentResolver. */
class UriSource(private val resolver: ContentResolver, private val uri: Uri) : Transfers.Source {
    override val name: String = nameOf(resolver, uri)
    /** Not the Mac's UTI: the Mac reads the type from the name. */
    override val type: String? = null
    override val isFolder: Boolean = runCatching { resolver.getType(uri) == DocumentsContract.Document.MIME_TYPE_DIR }.getOrDefault(false)

    override fun size(): Long? {
        val listed = runCatching {
            resolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { c ->
                if (c.moveToFirst() && !c.isNull(0)) c.getLong(0) else null
            }
        }.getOrNull()
        if (listed != null && listed > 0) return listed
        // Some providers list 0 for a size they do not know: the open file's own length says.
        return runCatching { resolver.openAssetFileDescriptor(uri, "r")?.use { it.length.takeIf { n -> n >= 0 } } }.getOrNull()
            ?: listed?.takeIf { it == 0L }
    }

    override fun open(): InputStream? = runCatching { resolver.openInputStream(uri) }.getOrNull()

    companion object {
        fun nameOf(resolver: ContentResolver, uri: Uri): String = runCatching {
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst() && !c.isNull(0)) c.getString(0) else null
            }
        }.getOrNull() ?: uri.lastPathSegment?.substringAfterLast('/') ?: FileNames.FALLBACK
    }
}

/**
 * Received files, written straight into MediaStore as pending items (invisible to other apps until whole),
 * hashed as they come, and published under a free name only when the size and SHA-256 match.
 */
class MediaInbox(private val resolver: ContentResolver) : Transfers.Inbox {
    override val place = DeviceFilesCopy.PLACE

    private class Part(val uri: Uri, val out: OutputStream, val name: String) : Transfers.Inbox.Part {
        val hash: MessageDigest = MessageDigest.getInstance("SHA-256")
        var written = 0L
    }

    private val kept = mutableListOf<Uri>()

    /** The files the last completed transfer kept (engine thread). */
    fun takeKept(): List<Uri> = synchronized(kept) { kept.toList().also { kept.clear() } }

    private data class Place(val collection: Uri, val folder: String, val mime: String)

    private fun placeFor(name: String): Place {
        val ext = name.substringAfterLast('.', "").lowercase()
        val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "application/octet-stream"
        return when {
            mime.startsWith("image/") -> Place(MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY), Environment.DIRECTORY_PICTURES, mime)
            mime.startsWith("video/") -> Place(MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY), Environment.DIRECTORY_MOVIES, mime)
            else -> Place(MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY), Environment.DIRECTORY_DOWNLOADS, mime)
        }
    }

    private fun taken(place: Place, name: String): Boolean = runCatching {
        resolver.query(place.collection, arrayOf(MediaStore.MediaColumns._ID),
            "${MediaStore.MediaColumns.RELATIVE_PATH} = ? AND ${MediaStore.MediaColumns.DISPLAY_NAME} = ?",
            arrayOf(place.folder + "/", name), null)?.use { it.count > 0 } ?: false
    }.getOrDefault(false)

    override fun open(transfer: Long, file: Long, name: String, size: Long): Transfers.Inbox.Part {
        val place = placeFor(name)
        val free = FileNames.unique(name) { taken(place, it) } ?: throw Transfers.Inbox.Failure.CantSave()
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, free)
            put(MediaStore.MediaColumns.MIME_TYPE, place.mime)
            put(MediaStore.MediaColumns.RELATIVE_PATH, place.folder)
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val uri = runCatching { resolver.insert(place.collection, values) }.getOrNull() ?: throw Transfers.Inbox.Failure.CantSave()
        val out = runCatching { resolver.openOutputStream(uri, "w") }.getOrNull()
        if (out == null) { runCatching { resolver.delete(uri, null, null) }; throw Transfers.Inbox.Failure.CantSave() }
        return Part(uri, out.buffered(256 * 1024), free)
    }

    override fun write(part: Transfers.Inbox.Part, bytes: ByteArray, from: Int, count: Int) {
        val p = part as Part
        try {
            p.out.write(bytes, from, count)
        } catch (e: IOException) {
            throw if (e.message?.contains("ENOSPC") == true || e.message?.contains("No space") == true) Transfers.Inbox.Failure.NoRoom()
            else Transfers.Inbox.Failure.CantSave()
        }
        p.hash.update(bytes, from, count)
        p.written += count
    }

    override fun finish(part: Transfers.Inbox.Part, size: Long, sha256: String, name: String): String {
        val p = part as Part
        try { p.out.close() } catch (e: IOException) { discard(p); throw Transfers.Inbox.Failure.CantSave() }
        if (p.written != size || Base64URL.encode(p.hash.digest()) != sha256) { discard(p); throw Transfers.Inbox.Failure.Damaged() }
        val done = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
        if (runCatching { resolver.update(p.uri, done, null, null) }.getOrDefault(0) == 0) { discard(p); throw Transfers.Inbox.Failure.CantSave() }
        val shown = runCatching {
            resolver.query(p.uri, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), null, null, null)?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
        }.getOrNull() ?: p.name
        synchronized(kept) { kept += p.uri }
        return shown
    }

    override fun discard(part: Transfers.Inbox.Part) {
        val p = part as Part
        runCatching { p.out.close() }
        runCatching { resolver.delete(p.uri, null, null) }
        Log.i("Palmdesk", "files: discarded a partial file")
    }
}
