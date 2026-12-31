package me.saffer.sill.android.files

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowDownward
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.FolderOpen
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.PriorityHigh
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.delay
import me.saffer.sill.android.client.SillClient
import me.saffer.sill.android.ui.SillColors
import me.saffer.sill.android.ui.deviceWord
import me.saffer.sill.android.ui.liveSwitchColors
import me.saffer.sill.android.ui.reduceMotion

private val surface = SillColors.coal
private val secondary = SillColors.smoke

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
                Switch(checked = files.askBefore, onCheckedChange = files::changeAskBefore, colors = liveSwitchColors())
            }
        }
    }
    DeviceFilesCopy.footnote(offering, mac, device)?.let { Text(it, fontSize = 12.sp, color = secondary, lineHeight = 16.sp) }
    if (files.hostFiles != null && files.hostFiles!! >= FilePolicy.TAKES)
        Text(DeviceFilesCopy.receiveFootnote(files.askBefore, mac), fontSize = 12.sp, color = secondary, lineHeight = 16.sp)
}

private val good = SillColors.ash
private val warning = Color(0xFFFFB84D)

/** The files' card at the top of the screen, over whatever is open (FilesCard decides what it says). */
@Composable
fun FilesCardHost(client: SillClient, modifier: Modifier = Modifier) {
    val files = client.files ?: return
    val held = files.waiting
    val card = FilesCard.of(
        files.outgoing, files.incoming, held, files.notice, client.macName,
        macLocked = files.hostLocked && held?.macID.let { it == null || it == files.host?.macID }, canShow = files.lastKept.isNotEmpty(), device = deviceWord(LocalContext.current),
    )
    val view = LocalView.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(card?.key) {
        if (card == null) return@LaunchedEffect
        view.announceForAccessibility("${card.title}. ${card.detail}")
        // Counted only while the person can see it: an end that came in the background is still there when they return.
        card.lifetime?.let { life -> lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) { delay((life * 1000).toLong()); files.dismiss() } }
    }
    // The last card stays drawn while it leaves.
    var last by remember { mutableStateOf<FilesCard?>(null) }
    if (card != null) last = card
    val reduced = reduceMotion()
    AnimatedVisibility(
        card != null, modifier.windowInsetsPadding(WindowInsets.safeDrawing).padding(horizontal = 12.dp, vertical = 10.dp),
        enter = if (reduced) fadeIn() else fadeIn() + slideInVertically(spring(dampingRatio = .82f, stiffness = 420f)) { -it },
        exit = if (reduced) fadeOut() else fadeOut(tween(180)) + slideOutVertically(tween(220)) { -it / 2 },
    ) { last?.let { FilesCardView(it, files::act) } }
}

@Composable
fun FilesCardView(card: FilesCard, act: (FilesCard.Act) -> Unit) {
    val shape = RoundedCornerShape(22.dp)
    Column(
        Modifier.widthIn(max = 440.dp).fillMaxWidth().shadow(18.dp, shape).clip(shape).background(SillColors.card)
            .border(1.dp, SillColors.outline, shape)
            // Touches on the card are the card's, never the stream's under it.
            .pointerInput(Unit) { detectTapGestures { } }
            .animateContentSize().padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(13.dp)) {
            FilesMark(card)
            Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}, verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(card.title, fontSize = 15.sp, lineHeight = 19.sp, fontWeight = FontWeight.SemiBold, color = SillColors.snow, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Text(card.detail, fontSize = 13.sp, lineHeight = 17.sp, color = SillColors.smoke, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    style = LocalTextStyle.current.copy(fontFeatureSettings = "tnum"))
            }
            card.close?.let { close ->
                IconButton(onClick = { act(close) }, modifier = Modifier.size(44.dp)) {
                    Icon(Icons.Rounded.Close, close.spoken, tint = SillColors.smoke, modifier = Modifier.size(20.dp))
                }
            }
        }
        if (card.buttons.isNotEmpty()) Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            card.buttons.forEachIndexed { k, b ->
                val main = k == card.buttons.lastIndex
                Button(
                    onClick = { act(b) }, shape = RoundedCornerShape(14.dp), modifier = Modifier.heightIn(min = 44.dp), contentPadding = PaddingValues(horizontal = 20.dp),
                    colors = if (main) ButtonDefaults.buttonColors(containerColor = SillColors.ash, contentColor = SillColors.snow)
                    else ButtonDefaults.buttonColors(containerColor = SillColors.coalRaised, contentColor = SillColors.snow),
                ) { Text(b.label, fontSize = 14.sp, fontWeight = FontWeight.SemiBold) }
            }
        }
    }
}

/** The card's mark: a ring that fills as the files go, then a check, a warning or a cross. */
@Composable
private fun FilesMark(card: FilesCard) {
    val (icon, tint) = when (card.mark) {
        FilesCard.Mark.SENDING -> Icons.Rounded.ArrowUpward to SillColors.accent
        FilesCard.Mark.RECEIVING -> Icons.Rounded.ArrowDownward to SillColors.accent
        FilesCard.Mark.AWAY -> Icons.Rounded.Wifi to SillColors.accent
        FilesCard.Mark.LOCKED -> Icons.Rounded.Lock to SillColors.accent
        FilesCard.Mark.CHOOSE -> Icons.Rounded.FolderOpen to SillColors.accent
        FilesCard.Mark.DONE -> Icons.Rounded.Check to SillColors.snow
        FilesCard.Mark.WARNING -> Icons.Rounded.PriorityHigh to Color(0xFF3A2300)
        FilesCard.Mark.STOPPED -> Icons.Rounded.Close to SillColors.snow
    }
    val disc = when (card.mark) {
        FilesCard.Mark.DONE -> good
        FilesCard.Mark.WARNING -> warning
        FilesCard.Mark.STOPPED -> SillColors.outline
        else -> null
    }
    Box(Modifier.size(44.dp), contentAlignment = Alignment.Center) {
        val track = SillColors.outline
        val fraction = card.fraction
        when {
            disc != null -> Box(Modifier.size(44.dp).background(disc, CircleShape))
            fraction != null -> {
                val shown by animateFloatAsState(fraction.toFloat(), tween(180), label = "files")
                CircularProgressIndicator(progress = { shown }, modifier = Modifier.size(44.dp), color = SillColors.accent, strokeWidth = 3.dp, trackColor = track, gapSize = 0.dp)
            }
            reduceMotion() -> CircularProgressIndicator(progress = { .25f }, modifier = Modifier.size(44.dp), color = SillColors.accent, strokeWidth = 3.dp, trackColor = track, gapSize = 0.dp)
            else -> CircularProgressIndicator(Modifier.size(44.dp), color = SillColors.accent, strokeWidth = 3.dp, trackColor = track, gapSize = 0.dp)
        }
        Icon(icon, null, tint = tint, modifier = Modifier.size(22.dp))
    }
}
