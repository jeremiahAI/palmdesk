package me.saffer.sill.android.files

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import me.saffer.sill.android.client.SillClient

private val surface = Color(0xFF2C2C2E)
private val secondary = Color(0xFF98989F)
private val warning = Color(0xFFFF9F0A)

/** Whether the Files rows show and may be used, for this session (FilePolicy.deviceOffers / deviceGets). */
fun SillClient.filesOffering(files: DeviceFiles) = FilePolicy.deviceOffers(
    connected = phase is SillClient.Phase.Streaming, hostFiles = files.hostFiles, hostVersion = hostVersion,
    locked = lockWhy != null, sessionPaired = sessionPaired, sending = files.sending,
)

fun SillClient.filesGetting(files: DeviceFiles) = FilePolicy.deviceGets(
    connected = phase is SillClient.Phase.Streaming, hostFiles = files.hostFiles, locked = lockWhy != null,
    sessionPaired = sessionPaired, receiving = files.receiving,
)

/** Settings' Files rows: Send Files…, Send Photos…, Get Files…, Ask Before Receiving Files, and the footnotes. */
@Composable
fun FilesRows(client: SillClient, device: String) {
    val files = client.files ?: return
    val offering = client.filesOffering(files)
    val rows = DeviceFilesCopy.rows(offering)
    if (!rows.shown) return
    val mac = client.macName
    val documents = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { files.send(it) }
    val photos = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(FilePolicy.MAX_FILES)) { files.send(it) }
    val getting = DeviceFilesCopy.rows(client.filesGetting(files))
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(surface).padding(horizontal = 12.dp)) {
        TextButton(onClick = { documents.launch(arrayOf("*/*")) }, enabled = rows.enabled, modifier = Modifier.fillMaxWidth()) {
            Text(DeviceFilesCopy.sendFiles(mac), modifier = Modifier.fillMaxWidth())
        }
        TextButton(onClick = { photos.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo)) },
            enabled = rows.enabled, modifier = Modifier.fillMaxWidth()) {
            Text(DeviceFilesCopy.sendPhotos(mac), modifier = Modifier.fillMaxWidth())
        }
        if (getting.shown) TextButton(onClick = { files.getFiles() }, enabled = getting.enabled, modifier = Modifier.fillMaxWidth()) {
            Text(DeviceFilesCopy.getFiles(mac), modifier = Modifier.fillMaxWidth())
        }
        if (files.hostFiles != null && files.hostFiles!! >= FilePolicy.TAKES) {
            Row(Modifier.fillMaxWidth().padding(vertical = 4.dp).semantics(mergeDescendants = true) {}, verticalAlignment = Alignment.CenterVertically) {
                Text(DeviceFilesCopy.ASK_BEFORE_TITLE, fontSize = 15.sp, modifier = Modifier.weight(1f))
                Switch(checked = files.askBefore, onCheckedChange = files::changeAskBefore)
            }
        }
        files.note?.let { Text(it, fontSize = 12.sp, color = warning, modifier = Modifier.padding(bottom = 6.dp)) }
    }
    DeviceFilesCopy.footnote(offering, mac, device)?.let { Text(it, fontSize = 12.sp, color = secondary, lineHeight = 16.sp) }
    if (files.hostFiles != null && files.hostFiles!! >= FilePolicy.TAKES)
        Text(DeviceFilesCopy.receiveFootnote(files.askBefore, mac), fontSize = 12.sp, color = secondary, lineHeight = 16.sp)
}

/** The one transfer chip over the picture: a question first, then what runs, then the latest end. */
@Composable
fun FilesChip(client: SillClient, device: String, modifier: Modifier = Modifier) {
    val files = client.files ?: return
    val out = files.outgoing
    val inn = files.incoming
    val mac = client.macName
    val which = DeviceFilesCopy.chip(out, inn)
    if (which == DeviceFilesCopy.Chip.NONE) return
    val view = LocalView.current
    val context = LocalContext.current
    val title: String
    val detail: String?
    val fraction: Double?
    val warns: Boolean
    val spoken: String?
    when (which) {
        DeviceFilesCopy.Chip.OUTGOING -> {
            val o = out!!
            title = DeviceFilesCopy.title(o, mac, device); detail = DeviceFilesCopy.detail(o, mac)
            fraction = if (!o.isOver && o.phase != OutgoingFiles.Phase.Preparing && o.phase != OutgoingFiles.Phase.Offering) o.fraction else null
            warns = DeviceFilesCopy.warns(o); spoken = DeviceFilesCopy.announcement(o, mac, device)
        }
        else -> {
            val i = inn!!
            title = DeviceFilesCopy.incomingTitle(i, mac, device); detail = DeviceFilesCopy.incomingDetail(i)
            fraction = if (i.phase == IncomingFiles.Phase.Receiving) i.fraction else null
            warns = DeviceFilesCopy.incomingWarns(i); spoken = DeviceFilesCopy.incomingAnnouncement(i, mac, device)
        }
    }
    // TalkBack hears each phase once, as it comes.
    val phaseKey = if (which == DeviceFilesCopy.Chip.OUTGOING) out!!.phase::class else inn!!.phase::class
    LaunchedEffect(which, phaseKey) { spoken?.let { view.announceForAccessibility(it) } }
    Column(
        modifier.widthIn(max = 360.dp).clip(RoundedCornerShape(14.dp)).background(Color(0xE61C1C1E)).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(title, fontSize = 14.sp, color = if (warns) warning else Color.White, lineHeight = 18.sp)
        detail?.let { Text(it, fontSize = 12.sp, color = secondary) }
        fraction?.let { f -> LinearProgressIndicator(progress = { f.toFloat() }, modifier = Modifier.fillMaxWidth()) }
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            when {
                which == DeviceFilesCopy.Chip.OUTGOING && !out!!.isOver ->
                    TextButton(onClick = files::cancelSending, modifier = Modifier.semantics { contentDescription = DeviceFilesCopy.CANCEL_SPOKEN }) { Text(DeviceFilesCopy.CANCEL) }
                which == DeviceFilesCopy.Chip.INCOMING && inn!!.phase == IncomingFiles.Phase.Asking -> {
                    TextButton(onClick = files::decline) { Text(DeviceFilesCopy.DECLINE) }
                    TextButton(onClick = files::accept) { Text(DeviceFilesCopy.ACCEPT) }
                }
                which == DeviceFilesCopy.Chip.INCOMING && inn!!.phase == IncomingFiles.Phase.Picking ->
                    TextButton(onClick = files::cancelReceiving, modifier = Modifier.semantics { contentDescription = DeviceFilesCopy.CANCEL_PICK_SPOKEN }) { Text(DeviceFilesCopy.CANCEL) }
                which == DeviceFilesCopy.Chip.INCOMING && !inn!!.isOver ->
                    TextButton(onClick = files::cancelReceiving, modifier = Modifier.semantics { contentDescription = DeviceFilesCopy.CANCEL_RECEIVING_SPOKEN }) { Text(DeviceFilesCopy.CANCEL) }
                else -> {
                    if (which == DeviceFilesCopy.Chip.INCOMING && inn!!.phase is IncomingFiles.Phase.Done && files.lastKept.isNotEmpty())
                        TextButton(onClick = { runCatching { context.startActivity(files.showIntent()) } }) { Text(DeviceFilesCopy.SHOW) }
                    TextButton(onClick = files::dismiss) { Text("Dismiss") }
                }
            }
        }
    }
}
