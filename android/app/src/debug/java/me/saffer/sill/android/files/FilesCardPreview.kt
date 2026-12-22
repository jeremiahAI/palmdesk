package me.saffer.sill.android.files

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import me.saffer.sill.android.ui.SillTheme

/** The files' card in every state, for looking at. */
@OptIn(ExperimentalLayoutApi::class)
@Preview(widthDp = 1200, heightDp = 1000)
@Composable
fun FilesCardGallery() {
    val photos = List(8) { "IMG_$it.jpg" }
    val docs = listOf("Plan.pdf", "Budget.xlsx", "Notes.txt")
    val mac = "MacBook Pro"
    fun card(o: OutgoingFiles? = null, i: IncomingFiles? = null, h: HeldFiles<Int>? = null, n: FilesNotice? = null, locked: Boolean = false) =
        FilesCard.of(o, i, h, n, mac, locked, canShow = true, device = "tablet")
    fun out(p: OutgoingFiles.Phase, acked: Long = 0, arrived: Int = 0) = OutgoingFiles(1, p, photos, 18_000_000, acked, 1.0, arrived)
    fun inn(p: IncomingFiles.Phase, written: Long = 0, names: List<String> = docs) = IncomingFiles(1, p, names, 120_000_000, written, 1.0, false)
    fun stop(r: FileReason, arrived: Int = 0) = card(out(OutgoingFiles.Phase.Stopped(r.wire, null, false, null), arrived = arrived))
    val held = HeldFiles(List(8) { it }, photos, "id", mac)
    val cards = listOfNotNull(
        card(h = held), card(h = held, locked = true), card(out(OutgoingFiles.Phase.Preparing)), card(out(OutgoingFiles.Phase.Sending, 11_200_000)),
        card(out(OutgoingFiles.Phase.Done(FileTransfer(op = "done")))), card(i = inn(IncomingFiles.Phase.Picking)), card(i = inn(IncomingFiles.Phase.Asking)),
        card(i = inn(IncomingFiles.Phase.Receiving, 46_000_000)), card(i = inn(IncomingFiles.Phase.Done(docs))),
        card(i = inn(IncomingFiles.Phase.Done(listOf("a")), names = listOf("Quarterly budget and forecast for 2027, final version with notes.xlsx"))),
        stop(FileReason.LOST, 3), stop(FileReason.NO_ROOM), stop(FileReason.CANCELLED, 3), card(n = FilesNotice.NOT_TAKING), card(n = FilesNotice.BUSY),
    )
    SillTheme {
        FlowRow(Modifier.fillMaxSize().background(Color(0xFF3A4660)).verticalScroll(rememberScrollState()).padding(20.dp),
            horizontalArrangement = Arrangement.spacedBy(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            cards.forEach { Box(Modifier.width(360.dp)) { FilesCardView(it) {} } }
        }
    }
}
