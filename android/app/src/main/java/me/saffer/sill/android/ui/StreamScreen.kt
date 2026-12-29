package me.saffer.sill.android.ui

import android.os.SystemClock
import androidx.compose.material.icons.filled.LaptopMac
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.Close
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.horizontalScroll
import me.saffer.sill.android.ui.input.KeyboardSlide
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalContext
import me.saffer.sill.android.clipboard.ClipboardChip
import me.saffer.sill.android.clipboard.ClipboardHaptics
import me.saffer.sill.android.clipboard.ClipboardSync
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.statusBarsIgnoringVisibility
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Apps
import androidx.compose.material.icons.filled.DesktopMac
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material.icons.filled.Password
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material.icons.outlined.TouchApp
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.delay
import me.saffer.sill.android.client.Keys
import me.saffer.sill.android.client.MicUi
import me.saffer.sill.android.client.SillClient
import me.saffer.sill.android.protocol.KeyMods
import me.saffer.sill.android.protocol.DesktopDisplays
import me.saffer.sill.android.protocol.LockedMac
import me.saffer.sill.android.protocol.StreamSource
import me.saffer.sill.android.protocol.TextScale
import me.saffer.sill.android.protocol.WindowInfo
import me.saffer.sill.android.ui.input.KeyboardSink
import me.saffer.sill.android.ui.input.StreamZoomState
import me.saffer.sill.android.ui.input.TrackpadView

/** What is open over the stream: at most one panel at a time, as on iOS. */
enum class Overlay { NONE, APPS, SETTINGS, MENUS, SCALE }

/** The key row's latching modifiers (⌃ ⌥ ⌘ ⇧), spent by one key, click or drag. */
class Latch {
    var mods by mutableStateOf(0L)
    fun toggle(bit: Long) { mods = mods xor bit }
    fun spend() { mods = 0L }
}

/**
 * The stream screen (StreamScreen.swift, PortraitStreamScreen.swift) in three arrangements:
 * sideways, the bar over the picture; a phone upright, the picture in a fixed 16:10 pane at the top,
 * then the buttons, the thumbnails, six keys and the trackpad; a tablet or an unfolded Fold upright,
 * the picture in the top half and the bar, a key row and the trackpad below.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun StreamScreen(client: SillClient, fullScreen: Boolean = false, onFullScreen: (Boolean) -> Unit = {}) {
    var overlay by remember { mutableStateOf(Overlay.NONE) }
    var confirmLeave by remember { mutableStateOf(false) }
    LaunchedEffect(client.phase) {
        if (client.phase !is SillClient.Phase.Streaming) onFullScreen(false)
    }
    LaunchedEffect(client.active, client.lockShade) {
        if (client.active == StreamSource.None || client.lockShade != null) onFullScreen(false)
    }
    // Full screen as the last session to this Mac left it (ScreenResume), once its source streams.
    LaunchedEffect(client.active, client.fullScreenOwed, client.lockShade) {
        val owed = client.fullScreenOwed ?: return@LaunchedEffect
        // Nothing yet, or the Mac's cover is up: wait (the effect runs again when either changes).
        if (client.active == StreamSource.None || client.lockShade != null) return@LaunchedEffect
        if (client.active == owed) onFullScreen(true)
        client.fullScreenRestored()
    }
    val latch = remember { Latch() }
    var sink by remember { mutableStateOf<KeyboardSink?>(null) }
    // The picture's zoom: the screen's, so a turn's other layout keeps it (iOS's StreamZoomModel).
    val zoom = remember { StreamZoomState() }
    // Another source, whoever picked it: the Mac's caret is in another window.
    LaunchedEffect(client.active) { sink?.forgetTyped() }
    DisposableEffect(Unit) { onDispose { client.onCaretMayMove = null } }
    var keyboardWanted by remember { mutableStateOf(false) }
    /** Full screen's keys strip asked for by its button, where it does not fit by itself (a phone sideways). */
    var keysAsked by remember { mutableStateOf(false) }
    // The keyboard the Mac's focus brought up (kind 64), which focus leaving the field puts away again;
    // one the person brought up stays until they put it away.
    var keyboardByFocus by remember { mutableStateOf(false) }
    // The keyboard put away while a Mac field had focus: that field's focus sent again (its frame moved, as
    // the picture grows once the keyboard is gone) does not bring it back. A press on the Mac, or focus
    // leaving the field, ends that.
    var focusDeclined by remember { mutableStateOf(false) }
    val imeVisible = WindowInsets.isImeVisible
    var imeWasVisible by remember { mutableStateOf(false) }
    LaunchedEffect(imeVisible) {
        if (!imeVisible) {
            // Put away by the person, not by a panel opening (open() hides it).
            if (imeWasVisible && overlay == Overlay.NONE && client.macTextFocus?.editable == true) focusDeclined = true
            keyboardWanted = false; keyboardByFocus = false; keysAsked = false
        }
        imeWasVisible = imeVisible
    }
    LaunchedEffect(client.pressCount) { focusDeclined = false }
    // A panel takes the keyboard (HardwareKeyboardPolicy's takers): its keys reach nothing on the Mac, and
    // Esc falls through to Back, which closes it. Once it closes, hardware keys go to the Mac again.
    LaunchedEffect(overlay, sink) {
        sink?.takesKeys = overlay == Overlay.NONE
        if (overlay == Overlay.NONE) sink?.requestFocus()
    }

    var restoreKeyboard by remember { mutableStateOf(false) }
    LaunchedEffect(fullScreen) {
        if (fullScreen) {
            restoreKeyboard = keyboardWanted || imeVisible
            sink?.hide()
            keyboardWanted = false
            overlay = Overlay.NONE
            latch.spend()
        } else if (restoreKeyboard) {
            restoreKeyboard = false
            keyboardWanted = true
            sink?.show()
        }
    }

    fun toggleKeyboard() {
        val s = sink ?: return
        keyboardByFocus = false
        if (keyboardWanted || imeVisible) { keyboardWanted = false; s.hide() } else { overlay = Overlay.NONE; keyboardWanted = true; s.show() }
    }
    // The Mac's focus moved into a text field, or out of one (kind 64; each one counts, a click in a field
    // sends the same focus again), in full screen too. Never while a panel is open: it holds the keyboard.
    LaunchedEffect(client.textFocusCount) {
        val focus = client.macTextFocus ?: return@LaunchedEffect
        val s = sink ?: return@LaunchedEffect
        if (!client.autoKeyboard || overlay != Overlay.NONE) return@LaunchedEffect
        val up = keyboardWanted || imeVisible
        if (!focus.editable) focusDeclined = false
        if (focus.editable && !up && !focusDeclined) { keyboardWanted = true; keyboardByFocus = true; s.show() }
        else if (!focus.editable && up && keyboardByFocus) { keyboardWanted = false; keyboardByFocus = false; s.hide() }
    }
    fun open(o: Overlay) {
        if (o != Overlay.NONE && keyboardWanted) { sink?.hide(); keyboardWanted = false }
        overlay = if (overlay == o) Overlay.NONE else o
    }

    // A touch on the picture while a panel is open closes the panel and clicks nothing.
    val closePanel: () -> Boolean = { if (overlay != Overlay.NONE) { overlay = Overlay.NONE; true } else false }

    BackHandler(enabled = true) {
        when {
            fullScreen -> onFullScreen(false)
            overlay != Overlay.NONE -> overlay = Overlay.NONE
            else -> confirmLeave = true
        }
    }

    val bar = BarActions(
        client = client, overlay = overlay, keyboardUp = keyboardWanted || imeVisible,
        onApps = { open(Overlay.APPS) }, onSettings = { open(Overlay.SETTINGS) }, onMenus = { open(Overlay.MENUS) },
        onScale = { open(Overlay.SCALE) }, onKeyboard = { toggleKeyboard() },
        onDesktop = { client.tapDesktop() },
        onTrackpad = { client.changeTrackpadShown(!client.trackpadShown) },
    )

    BoxWithConstraints(Modifier.fillMaxSize().background(SillColors.background)) {
        val portrait = maxHeight > maxWidth
        val wide = maxWidth >= 600.dp
        ClipboardHaptics((client.clipboard as? ClipboardSync)?.note)
        val density = LocalDensity.current
        val imePx = WindowInsets.ime.getBottom(density)
        val imeHeight = with(density) { imePx.toDp() }
        val windowSize = IntSize(constraints.maxWidth, constraints.maxHeight)
        val heldNav = heldNavigationInsets(windowSize, imeVisible || imePx > 0)
        val navPadding = Modifier.windowInsetsPadding(WindowInsets(heldNav.left, heldNav.top, heldNav.right, heldNav.bottom))
        // Larger Picture's trackpad is the keyboard's footprint: the height seen last time, else 40 % of the
        // screen. Read once, so a height learned now waits for the next stream and never moves the picture.
        val keyboardPrefs = LocalContext.current.getSharedPreferences("keyboard", android.content.Context.MODE_PRIVATE)
        val seenKeyboard = remember { keyboardPrefs.getFloat("uprightHeight", 0f).dp }
        LaunchedEffect(imeHeight, portrait) {
            if (!portrait || imeHeight <= 120.dp) return@LaunchedEffect
            delay(500)   // settled, not a step of the keyboard's animation
            keyboardPrefs.edit().putFloat("uprightHeight", imeHeight.value).apply()
        }
        val keyboardHeight = if (seenKeyboard > 0.dp) minOf(seenKeyboard, maxHeight * 0.6f) else maxHeight * 0.4f
        // A fold across the screen, half open (the laptop pose): the picture above it, the controls below.
        val fold = rememberHorizontalFold()
        val foldTop = fold?.let { with(density) { it.first.toDp() } }
        val foldHeight = fold?.let { with(density) { (it.second - it.first).toDp() } }
        // Where the in-flow key row ends (root px): a keyboard over it brings a row up above the keyboard.
        var keyRowBottom by remember { mutableStateOf(0f) }
        val trackKeyRow = Modifier.onGloballyPositioned { keyRowBottom = it.positionInRoot().y + it.size.height }
        // The top of the buttons under the picture: the password pill sits just above them.
        var barTop by remember { mutableStateOf(0f) }
        val trackBar = Modifier.onGloballyPositioned { barTop = it.positionInRoot().y }
        // A phone upright: the standard rows, Larger Picture (the switch on, a window streaming, room for six
        // buttons) or the trackpad off (PhoneArrangement).
        val arrangement = PhoneArrangement.kind(client.trackpadShown, client.largerPicture, client.active is StreamSource.Window, maxWidth.value.toDouble())
        val phoneUpright = portrait && !wide
        val larger = phoneUpright && arrangement == PhoneArrangement.Kind.LARGER
        val padOff = phoneUpright && arrangement == PhoneArrangement.Kind.TRACKPAD_OFF
        val micShown = client.mic.state != MicUi.Hidden
        // Row 1's Trackpad button, where six (seven with Menus) keep a touch target's width.
        val trackpadButton = phoneUpright && PhoneArrangement.trackpadButton(arrangement, maxWidth.value.toDouble(),
            others = 5 + (if (client.hasMenus) 1 else 0) + (if (micShown) 1 else 0), mic = micShown)
        // The trackpad off: where the picture's box ends (root px), so the keyboard's cover of it slides the picture.
        var pictureBottom by remember { mutableStateOf(0f) }
        // The keyboard sink: invisible, it holds the soft keyboard and hardware keys.
        AndroidView(
            factory = { ctx ->
                KeyboardSink(ctx, client).also { s ->
                    sink = s
                    client.onCaretMayMove = { s.forgetTyped() }
                    s.post { s.requestFocus() }
                }
            },
            update = { s -> s.latched = { latch.mods }; s.spendLatch = { latch.spend() } },
            modifier = Modifier.size(1.dp),
        )
        // The keyboard up: the Mac's window fits the room above it only with Fit Window Above Keyboard on
        // and a window streaming; otherwise the picture keeps its size and slides up (KeyboardSlide).
        val fits = client.fitAboveKeyboard && client.active is StreamSource.Window
        // Full screen: esc, tab, the modifiers and the arrows on top of the keyboard, where they fit; the
        // picture slides above them too.
        val stripPx = with(density) { KEY_STRIP.roundToPx() }
        val stripFits = KeyboardSlide.keysStripFits(constraints.maxHeight.toDouble(), imePx.toDouble(), stripPx.toDouble())
        val keysOnKeyboard = fullScreen && imeVisible && (stripFits || keysAsked)
        val keyboardPx = if (imeVisible && !fits) imePx + (if (keysOnKeyboard) stripPx else 0) else 0
        // The trackpad off, or a keyboard taller than Larger Picture's trackpad: the keyboard and the key row
        // above it cover the picture's foot.
        val footCover = if ((padOff || larger) && imeVisible) PhoneArrangement.coveredPx(pictureBottom,
            (constraints.maxHeight - imePx).toFloat(), with(density) { KEY_ROW.toPx() }) else 0
        when {
            fullScreen -> StreamPicture(client,
                Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.displayCutout)
                    .then(if (imeVisible && fits) Modifier.imePadding().padding(bottom = if (keysOnKeyboard) KEY_STRIP else 0.dp) else Modifier)
                    .semantics {
                        contentDescription = "${client.macName}’s picture. Palmstation’s controls are hidden."
                        onClick("Show Controls") { onFullScreen(false); true }
                    },
                onTouched = closePanel, chipShown = false, zoom = zoom, composing = sink?.composingText, keyboard = keyboardPx)
            !portrait -> Column(Modifier.fillMaxSize()) {
                LandscapeBar(bar)
                StreamPicture(
                    client, Modifier.weight(1f).fillMaxWidth().then(if (imeVisible && fits) Modifier.imePadding() else Modifier),
                    keyboard = keyboardPx, onTouched = closePanel, chipCorner = Alignment.TopEnd, chipShown = overlay == Overlay.NONE, zoom = zoom, composing = sink?.composingText,
                )
            }
            wide && foldTop != null && foldTop > 160.dp -> Column(Modifier.fillMaxSize().then(navPadding)) {
                // Half open: the picture fills the top half, nothing interactive sits on the fold.
                StreamPicture(client, Modifier.height(foldTop).fillMaxWidth().padding(8.dp), onTouched = closePanel, chipShown = overlay == Overlay.NONE, zoom = zoom, composing = sink?.composingText)
                Spacer(Modifier.height(foldHeight ?: 0.dp))
                Box(trackBar) { LandscapeBar(bar) }
                KeyRow(client, latch, full = true, onKeyboard = { toggleKeyboard() }, keyboardUp = keyboardWanted || imeVisible, modifier = trackKeyRow)
                Trackpad(client, latch, zoom, Modifier.weight(1f).fillMaxWidth().padding(8.dp), span = null)
            }
            wide -> Column(Modifier.fillMaxSize().then(navPadding)) {
                StreamPicture(client, Modifier.weight(1f).fillMaxWidth().padding(8.dp), onTouched = closePanel, chipShown = overlay == Overlay.NONE, zoom = zoom, composing = sink?.composingText)
                Box(trackBar) { LandscapeBar(bar) }
                KeyRow(client, latch, full = true, onKeyboard = { toggleKeyboard() }, keyboardUp = keyboardWanted || imeVisible, modifier = trackKeyRow)
                Trackpad(client, latch, zoom, Modifier.weight(1f).fillMaxWidth().padding(8.dp), span = null)
            }
            padOff -> Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.displayCutout).then(navPadding)) {
                // The trackpad off (PhoneArrangement.Kind.TRACKPAD_OFF): the picture takes the trackpad's room and
                // the key row's, and its whole box is the viewport, so the Mac fits windows to it; the buttons and
                // the thumbnails stay under it, where the thumb already goes. The keyboard brings the key row up
                // over it, and the picture slides to keep what is typed in view.
                StreamPicture(client, Modifier.weight(1f).fillMaxWidth().padding(8.dp)
                    .onGloballyPositioned { pictureBottom = it.positionInRoot().y + it.size.height },
                    onTouched = closePanel, chipShown = overlay == Overlay.NONE, zoom = zoom, composing = sink?.composingText, keyboard = footCover)
                Box(trackBar) { PhoneButtons(bar, trackpad = true) }
                Strip(client, Modifier.fillMaxWidth().height(62.dp).padding(horizontal = 6.dp))
            }
            larger -> Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.displayCutout).then(navPadding)) {
                // Larger Picture (PhonePortraitLayout): no thumbnails' row; the picture takes every point
                // above the buttons and the key row, and the trackpad is the keyboard's footprint, so
                // nothing moves when the keyboard comes up.
                StreamPicture(client, Modifier.weight(1f).fillMaxWidth().padding(8.dp)
                    .onGloballyPositioned { pictureBottom = it.positionInRoot().y + it.size.height },
                    onTouched = closePanel, chipShown = overlay == Overlay.NONE, zoom = zoom, composing = sink?.composingText, keyboard = footCover)
                Box(trackBar) { PhoneButtons(bar, withMenus = true) }
                KeyRow(client, latch, full = false, onKeyboard = { toggleKeyboard() }, keyboardUp = keyboardWanted || imeVisible, modifier = trackKeyRow)
                BoxWithConstraints(Modifier.height(keyboardHeight).fillMaxWidth().padding(start = 8.dp, end = 8.dp, top = 8.dp, bottom = 16.dp)) {
                    Trackpad(client, latch, zoom, Modifier.fillMaxSize(), span = maxWidth / pictureShape(client))
                }
            }
            else -> Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.displayCutout).then(navPadding)) {
                // The picture in a fixed 16:10 pane: nothing below it moves when windows change.
                StreamPicture(client, Modifier.fillMaxWidth().padding(8.dp).aspectRatio(1.6f), onTouched = closePanel, chipShown = overlay == Overlay.NONE, zoom = zoom, composing = sink?.composingText)
                Box(trackBar) { PhoneButtons(bar, trackpad = trackpadButton) }
                Strip(client, Modifier.fillMaxWidth().height(62.dp).padding(horizontal = 6.dp))
                KeyRow(client, latch, full = false, onKeyboard = { toggleKeyboard() }, keyboardUp = keyboardWanted || imeVisible, modifier = trackKeyRow)
                BoxWithConstraints(Modifier.weight(1f).fillMaxWidth().padding(start = 8.dp, end = 8.dp, top = 8.dp, bottom = 16.dp)) {
                    // A phone's pad measures vertical motion against its width ÷ 1.6, as the picture is.
                    Trackpad(client, latch, zoom, Modifier.fillMaxSize(), span = maxWidth / 1.6f)
                }
            }
        }

        // The keyboard covers the key row (a tall keyboard on a phone, a Fold opened flat): the row comes
        // up above the keyboard, with the arrows and a key that puts the keyboard away (DuoPosture). Half
        // open, a keyboard that leaves no room between it and the fold gets a Keyboard button at the
        // picture's bottom left instead. Never while Apps is open: its search field has the keyboard, right
        // above it, and the keys would only show through the dim under the field.
        val imeTopPx = constraints.maxHeight - imePx
        val rowPx = with(density) { KEY_ROW.toPx() }
        if (!fullScreen && portrait && imeVisible && overlay != Overlay.APPS && (padOff || keyRowBottom > imeTopPx)) {
            val roomAboveKeyboard = fold == null || imeTopPx - rowPx >= fold.second
            if (roomAboveKeyboard) {
                Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().imePadding().background(SillColors.bar)) {
                    KeyRow(client, latch, full = true, onKeyboard = { toggleKeyboard() }, keyboardUp = true)
                }
            } else if (foldTop != null) {
                Box(Modifier.padding(start = 16.dp, top = foldTop - 52.dp).size(44.dp).clip(RoundedCornerShape(10.dp))
                    .background(SillColors.coal.copy(alpha = 0.80f)).clickable { toggleKeyboard() }, contentAlignment = Alignment.Center) {
                    Icon(Icons.Filled.Keyboard, "Hide the keyboard", tint = SillColors.snow)
                }
            }
        }

        if (keysOnKeyboard) {
            Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().imePadding().background(SillColors.bar)
                .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Horizontal))) {
                KeyStrip(client, latch, onKeyboard = { toggleKeyboard() }, onClose = if (stripFits) null else ({ keysAsked = false }))
            }
        } else if (fullScreen && imeVisible) {
            // No room for the strip: a button for it on the keyboard's top right.
            Box(Modifier.align(Alignment.BottomEnd).imePadding()
                .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Horizontal))
                .padding(end = 12.dp, bottom = 8.dp).size(44.dp).clip(CircleShape)
                .background(SillColors.coal.copy(alpha = 0.90f)).border(1.dp, SillColors.outline, CircleShape)
                .clickable(onClickLabel = "Show esc, tab, the modifiers and the arrows") { keysAsked = true }
                .semantics { contentDescription = "Keys" },
                contentAlignment = Alignment.Center) {
                Text(if (client.hostOS == "macos") "⌘" else "Ctrl", fontSize = 18.sp, color = SillColors.snow)
            }
        }

        // Full screen's controls handle, under any panel it opened.
        if (fullScreen && client.controlsHandle) ControlsHandle(
            spot = client.controlsHandleSpot, onSpot = client::changeControlsHandleSpot,
            keyboardUp = keyboardWanted || imeVisible, zoomScale = zoom.zoom.scale,
            onKeyboard = { toggleKeyboard() }, onApps = { open(Overlay.APPS) }, onZoom = { zoom.toggle() },
            scaleTitle = scaleTitle(client), scaleEnabled = TextScale.selectable(client.active), onScale = { open(Overlay.SCALE) },
            mic = client.mic.takeIf { micShown },
            onExit = { onFullScreen(false) }, onSettings = { open(Overlay.SETTINGS) },
        )

        // Panels over the stream: sideways under the bar; a phone upright under the picture, so a
        // change shows in it; a tablet upright under the picture's half; in full screen from the top,
        // clear of the status bar's room. A tap outside closes.
        val statusTop = with(density) { WindowInsets.statusBarsIgnoringVisibility.getTop(this).toDp() }
        val panelTop = when {
            fullScreen -> statusTop
            !portrait -> 56.dp
            larger || padOff -> 0.dp
            !wide -> maxWidth / 1.6f + 8.dp
            else -> 0.dp
        }
        if (overlay != Overlay.NONE) Box(Modifier.fillMaxSize().padding(top = panelTop).background(SillColors.background.copy(alpha = 0.40f))
            .clickable(interactionSource = null, indication = null) { overlay = Overlay.NONE })
        Box(Modifier.fillMaxSize().padding(top = panelTop)) {
            when (overlay) {
                // Apps stands on the screen's foot, its search field under the thumb and clear of the keyboard.
                Overlay.APPS -> Box(Modifier.align(Alignment.BottomStart).navigationBarsPadding().imePadding()) {
                    AppsPanel(client, Modifier, onDone = { overlay = Overlay.NONE })
                    Hairline(delayedVisible(client.appsLoading),
                        Modifier.align(Alignment.TopCenter).padding(horizontal = 8.dp, vertical = 8.dp).widthIn(max = 380.dp))
                }
                Overlay.SETTINGS -> SettingsPanel(client, Modifier.align(Alignment.TopEnd), onDone = { overlay = Overlay.NONE }, onDisconnect = { overlay = Overlay.NONE; client.disconnect() }, onFullScreen = { overlay = Overlay.NONE; onFullScreen(true) })
                Overlay.MENUS -> MenusPanel(client, Modifier.align(Alignment.TopEnd), onDone = { overlay = Overlay.NONE })
                Overlay.SCALE -> ScalePanel(client, Modifier.align(Alignment.TopEnd), onDone = { overlay = Overlay.NONE })
                Overlay.NONE -> Unit
            }
        }

        // The link's line while it cannot keep up (AwayCopy.streamLine), with nothing open over the
        // stream; it stays 2 s after the report clears so a quick flip back does not flicker.
        val linkNow = if (overlay == Overlay.NONE) me.saffer.sill.android.protocol.AwayCopy.streamLine(client.hostState?.link, client.hostState?.away, client.macName) else null
        var linkLine by remember { mutableStateOf<String?>(null) }
        LaunchedEffect(linkNow, overlay) {
            if (linkNow != null) linkLine = linkNow
            else if (overlay != Overlay.NONE) linkLine = null
            else { kotlinx.coroutines.delay(me.saffer.sill.android.protocol.AwayCopy.LINGER_MS); linkLine = null }
        }
        if (!fullScreen && client.notice == null) linkLine?.let { n ->
            Box(Modifier.align(Alignment.BottomCenter).padding(bottom = 28.dp, start = 24.dp, end = 24.dp)
                .clip(RoundedCornerShape(14.dp)).background(SillColors.coal.copy(alpha = 0.90f)).padding(horizontal = 16.dp, vertical = 10.dp)
                .semantics { liveRegion = androidx.compose.ui.semantics.LiveRegionMode.Polite }) {
                Text(n, fontSize = 14.sp)
            }
        }

        // A password, Touch ID or passkey sheet up on the Mac: what asks, and a tap opens the Password sheet.
        val rowDisplaced = !fullScreen && portrait && imeVisible && (padOff || keyRowBottom > imeTopPx)
        val promptBottom = when {
            keysOnKeyboard -> imeHeight + KEY_STRIP
            rowDisplaced -> imeHeight + if (fold == null || imeTopPx - rowPx >= fold.second) KEY_ROW else 0.dp
            fullScreen || !portrait -> maxOf(imeHeight, with(density) { WindowInsets.navigationBars.getBottom(density).toDp() })
            barTop > 0f -> maxHeight - with(density) { barTop.toDp() }
            padOff -> with(density) { heldNav.bottom.toDp() } + 124.dp
            keyRowBottom > 0f -> maxHeight - with(density) { keyRowBottom.toDp() } + KEY_ROW
            else -> 0.dp
        }
        // The lock screen streams live; once its display goes off nothing new comes, and the last picture
        // would stay up looking live: cover it until the display wakes.
        if (client.visiblePrompt?.lockScreen == true && client.lockDisplayAsleep) {
            Box(Modifier.align(Alignment.TopCenter).fillMaxWidth().height((maxHeight - promptBottom).coerceAtLeast(0.dp))
                .background(androidx.compose.ui.graphics.Brush.radialGradient(
                    listOf(SillColors.coal, SillColors.background), radius = with(density) { 420.dp.toPx() })),
                contentAlignment = Alignment.Center) {
                // The pill below says it in words and holds the action; this is only the picture of it.
                Column(Modifier.padding(bottom = 64.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Box(Modifier.size(112.dp)) {
                        Box(Modifier.size(104.dp).align(Alignment.Center).clip(CircleShape).background(SillColors.outline),
                            contentAlignment = Alignment.Center) {
                            Icon(Icons.Filled.LaptopMac, null, tint = SillColors.snow.copy(alpha = 0.85f), modifier = Modifier.size(52.dp))
                        }
                        Box(Modifier.align(Alignment.BottomEnd).size(36.dp).clip(CircleShape).background(SillColors.background).padding(3.dp)
                            .clip(CircleShape).background(SillColors.ash), contentAlignment = Alignment.Center) {
                            Icon(Icons.Filled.Lock, null, tint = SillColors.snow, modifier = Modifier.size(17.dp))
                        }
                    }
                    Spacer(Modifier.height(16.dp))
                    Text(client.macName, fontSize = 17.sp, color = SillColors.snow.copy(alpha = 0.90f))
                }
            }
        }
        if (overlay == Overlay.NONE) {
            Column(Modifier.align(Alignment.BottomCenter).padding(bottom = promptBottom.coerceAtLeast(0.dp) + 6.dp, start = 12.dp, end = 12.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                MicPill(client.mic, Modifier.padding(bottom = 6.dp))
                SystemPromptBanner(client, Modifier)
            }
        }
        if (fullScreen) MicBadge(client.mic, Modifier.align(Alignment.TopEnd)
            .windowInsetsPadding(WindowInsets.displayCutout).padding(top = 20.dp, end = 16.dp))
        if (client.passwordSheet) PasswordSheet(client)

        // The Mac's notices, the reconnect, the HUD.
        if (!fullScreen || client.isPasswordNotice) client.notice?.let { n ->
            Box(Modifier.align(Alignment.BottomCenter).padding(bottom = 28.dp, start = 24.dp, end = 24.dp)
                .clip(RoundedCornerShape(14.dp)).background(SillColors.coal.copy(alpha = 0.90f)).padding(horizontal = 16.dp, vertical = 10.dp)) {
                Text(n, fontSize = 14.sp)
            }
        }
        if (!fullScreen && client.showHud) client.stats?.let { s ->
            Text(
                "${s.fps} fps · age ${s.frameAgeMs} ms · dec ${client.decoder.decodeLatencyMs} ms · rtt ${s.rttMs}/${s.rttMaxMs} ms · ${client.videoSize?.let { "${it.first}×${it.second}" } ?: "–"}",
                fontSize = 11.sp, color = SillColors.snow,
                modifier = Modifier.align(Alignment.BottomStart).padding(8.dp).background(SillColors.background.copy(alpha = 0.60f)).padding(4.dp),
            )
        }
    }

    if (confirmLeave) {
        AlertDialog(
            onDismissRequest = { confirmLeave = false },
            title = { Text("Disconnect from ${client.macName}?") },
            confirmButton = { TextButton(onClick = { confirmLeave = false; client.disconnect() }) { Text("Disconnect") } },
            dismissButton = { TextButton(onClick = { confirmLeave = false }) { Text("Stay") } },
        )
    }
}

class BarActions(
    val client: SillClient, val overlay: Overlay, val keyboardUp: Boolean,
    val onApps: () -> Unit, val onSettings: () -> Unit, val onMenus: () -> Unit, val onScale: () -> Unit,
    val onKeyboard: () -> Unit, val onDesktop: () -> Unit, val onTrackpad: () -> Unit = {},
)

/** The bar sideways and on a tablet upright: Apps, the thumbnails, Menus, Aa, Keyboard, Desktop, Settings. */
@Composable
private fun LandscapeBar(a: BarActions) {
    Row(
        Modifier.fillMaxWidth().height(56.dp).background(SillColors.bar)
            .windowInsetsPadding(WindowInsets.displayCutout.only(androidx.compose.foundation.layout.WindowInsetsSides.Horizontal)).padding(horizontal = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        BarButton(Icons.Filled.Apps, "Apps", a.overlay == Overlay.APPS, a.onApps)
        Strip(a.client, Modifier.weight(1f).fillMaxHeight().padding(vertical = 5.dp))
        if (a.client.hasMenus) BarButton(Icons.Filled.Menu, "Menus", a.overlay == Overlay.MENUS, a.onMenus)
        ScaleButton(a.client, a.overlay == Overlay.SCALE, a.onScale)
        if (a.client.wantsPassword) BarButton(Icons.Filled.Password, "Password", true, a.client::openPasswordSheet)
        BarButton(Icons.Filled.Keyboard, if (a.keyboardUp) "Hide the keyboard" else "Show the keyboard", a.keyboardUp, a.onKeyboard)
        if (a.client.mic.state != MicUi.Hidden) MicBarButton(a.client.mic)
        BarButton(Icons.Filled.DesktopMac, a.client.desktopButton.label, (a.client.optimisticSource ?: a.client.active) == StreamSource.Desktop, a.onDesktop, desktop = a.client.desktopButton)
        BarButton(Icons.Filled.Tune, "Settings", a.overlay == Overlay.SETTINGS, a.onSettings)
    }
}

/** Row 1 of a phone upright: the bar's buttons, widened to the row. */
@Composable
private fun PhoneButtons(a: BarActions, withMenus: Boolean = false, trackpad: Boolean = false) {
    val mic = a.client.mic.state != MicUi.Hidden
    Row(Modifier.fillMaxWidth().height(62.dp).padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy((if (mic) PhoneArrangement.GAP_WITH_MIC else PhoneArrangement.GAP).dp)) {
        WideButton(Icons.Filled.Apps, "Apps", a.overlay == Overlay.APPS, a.onApps)
        if (withMenus && a.client.hasMenus) WideButton(Icons.Filled.Menu, "Menus", a.overlay == Overlay.MENUS, a.onMenus)
        WideButton(null, "Aa", a.overlay == Overlay.SCALE, a.onScale, label = scaleTitle(a.client), enabled = TextScale.selectable(a.client.active))
        WideButton(Icons.Filled.Keyboard, "Keyboard", a.keyboardUp, a.onKeyboard)
        if (mic) MicWideButton(a.client.mic)
        if (trackpad && !a.client.trackpadShown && a.client.wantsPassword) WideButton(Icons.Filled.Password, "Password", true, a.client::openPasswordSheet)
        WideButton(Icons.Filled.DesktopMac, a.client.desktopButton.label, (a.client.optimisticSource ?: a.client.active) == StreamSource.Desktop, a.onDesktop, desktop = a.client.desktopButton)
        if (!withMenus && a.client.hasMenus) WideButton(Icons.Filled.Menu, "Menus", a.overlay == Overlay.MENUS, a.onMenus)
        // Lit while the trackpad shows; a tap turns it off and the picture grows into its room, or back on.
        if (trackpad) WideButton(Icons.Outlined.TouchApp, PhoneArrangement.BUTTON, a.client.trackpadShown, a.onTrackpad)
        WideButton(Icons.Filled.Tune, "Settings", a.overlay == Overlay.SETTINGS, a.onSettings)
    }
}

@Composable
private fun RowScope.WideButton(icon: ImageVector?, description: String, lit: Boolean, onClick: () -> Unit, label: String? = null, enabled: Boolean = true, desktop: DesktopDisplays.Button? = null) {
    Box(
        Modifier.weight(1f).height(50.dp).alpha(if (enabled) 1f else 0.4f)
            .streamControl(RoundedCornerShape(12.dp), lit, enabled, desktop?.accessibilityHint, onClick = onClick)
            .then(desktopDescription(desktop))
            .then(if (enabled) Modifier else Modifier.semantics { stateDescription = TextScale.UNAVAILABLE_HINT }),
        contentAlignment = Alignment.Center,
    ) {
        Column(Modifier.then(if (desktop != null) Modifier.clearAndSetSemantics {} else Modifier), horizontalAlignment = Alignment.CenterHorizontally) {
            if (icon != null) ButtonIcon(icon, description, desktop, Modifier.size(22.dp))
            else Text(label ?: description, fontWeight = FontWeight.SemiBold, fontSize = 17.sp, color = SillColors.snow)
            Text(description, fontSize = 10.sp, color = if (lit) SillColors.snow else SillColors.secondaryText, maxLines = 1,
                lineHeight = if (desktop != null) 12.sp else androidx.compose.ui.unit.TextUnit.Unspecified)
            desktop?.let { DesktopStops(it) }
        }
    }
}

@Composable
private fun BarButton(icon: ImageVector, description: String, lit: Boolean, onClick: () -> Unit, desktop: DesktopDisplays.Button? = null) {
    Box(
        Modifier.padding(horizontal = 2.dp).size(44.dp)
            .streamControl(RoundedCornerShape(10.dp), selected = lit, hint = desktop?.accessibilityHint, onClick = onClick).then(desktopDescription(desktop)),
        contentAlignment = Alignment.Center,
    ) {
        Column(Modifier.then(if (desktop != null) Modifier.clearAndSetSemantics {} else Modifier), horizontalAlignment = Alignment.CenterHorizontally) {
            ButtonIcon(icon, description, desktop, Modifier.size(24.dp))
            desktop?.let { DesktopStops(it) }
        }
    }
}

private fun desktopDescription(button: DesktopDisplays.Button?): Modifier = if (button == null) Modifier else Modifier.semantics {
    contentDescription = listOfNotNull(button.accessibilityLabel, button.accessibilityValue).joinToString(", ")
}

/** A dashed screen on the Virtual stop, without changing the bar's touch target. */
@Composable
private fun ButtonIcon(icon: ImageVector, description: String, desktop: DesktopDisplays.Button?, modifier: Modifier) {
    val tint = SillColors.snow
    if (desktop?.onVirtual == true) Canvas(modifier) {
        drawRect(tint, topLeft = Offset(2.dp.toPx(), 4.dp.toPx()),
            size = Size(size.width - 4.dp.toPx(), size.height - 8.dp.toPx()),
            style = Stroke(width = 1.5.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(3.dp.toPx(), 2.dp.toPx()))))
    } else Icon(icon, description, modifier, tint = tint)
}

@Composable
private fun DesktopStops(button: DesktopDisplays.Button) {
    if (button.dots > 0) Row(Modifier.height(8.dp), horizontalArrangement = Arrangement.spacedBy(2.dp), verticalAlignment = Alignment.CenterVertically) {
        repeat(button.dots) { i ->
            Box(Modifier.size(3.dp).background(if (i + 1 == button.lit) SillColors.accent else SillColors.tertiaryText, CircleShape))
        }
    }
    button.counter?.let { Text(it, fontSize = 8.sp, lineHeight = 9.sp, color = SillColors.accent, maxLines = 1) }
}

@Composable
private fun ScaleButton(client: SillClient, lit: Boolean, onClick: () -> Unit) {
    // Aa sizes a window, never the Desktop: dimmed, and its ruler never opens, unless a window streams.
    val enabled = TextScale.selectable(client.active)
    Box(
        Modifier.padding(horizontal = 2.dp).height(44.dp).width(52.dp).alpha(if (enabled) 1f else 0.4f)
            .streamControl(RoundedCornerShape(10.dp), lit, enabled, onClick = onClick)
            .semantics { if (!enabled) stateDescription = TextScale.UNAVAILABLE_HINT },
        contentAlignment = Alignment.Center,
    ) {
        Text(scaleTitle(client), fontWeight = FontWeight.SemiBold, fontSize = 17.sp, color = SillColors.snow)
    }
}

/** Aa's label: "Aa" while it leaves the window alone, else the scale ("1.25×"). */
fun scaleTitle(client: SillClient): String {
    val offered = offersOff(client)
    val p = TextScale.position(client.textScale, offered)
    return if (p == TextScale.OFF || (client.textScale == null && offered)) "Aa" else TextScale.title(p)
}

/** Whether Aa offers Off here (not for a window on the Mac's virtual display). */
fun offersOff(client: SillClient): Boolean =
    TextScale.offersOff(client.shownSettings?.virtualDisplay, client.active, client.hostState?.stream?.onVirtualDisplay)

/** A phone's pad measures vertical motion against the picture's own shape (width ÷ height). */
private fun pictureShape(client: SillClient): Float =
    client.videoSize?.let { (w, h) -> if (w > 0 && h > 0) w.toFloat() / h else null } ?: 1.6f

/** The windows' thumbnails, in the Mac's order; a tap streams one, a long press shows its window's buttons. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun Strip(client: SillClient, modifier: Modifier) {
    LazyRow(modifier, horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        items(client.windows, key = { it.id }) { w -> Thumb(client, w) }
    }
}

@Composable
private fun Thumb(client: SillClient, w: WindowInfo) {
    val haptics = LocalHapticFeedback.current
    var lights by remember { mutableStateOf(false) }
    val active = ((client.optimisticSource ?: client.active) as? StreamSource.Window)?.id == w.id
    // Hold to Show Window Controls (ThumbnailHold): this device's own length, 0.5 s unless changed.
    val holdMs = (client.holdToShowControls * 1000).toLong()
    Box {
        Box(
            Modifier.fillMaxHeight().aspectRatio(1.45f).clip(RoundedCornerShape(8.dp))
                .border(if (active) 2.dp else 1.dp, if (active) SillColors.accent else SillColors.outline, RoundedCornerShape(8.dp))
                .background(SillColors.surfaceHigh)
                .holdOrTap(holdMs,
                    onTap = { client.select(StreamSource.Window(w.id)) },
                    onHold = { haptics.performHapticFeedback(HapticFeedbackType.LongPress); client.noteAction(); lights = true })
                .semantics {
                    onClick(label = "Stream ${w.title}") { client.select(StreamSource.Window(w.id)); true }
                    onLongClick(label = "Show window controls") { lights = true; true }
                },
        ) {
            val thumb = client.thumbnails[w.id]
            if (thumb != null) Image(thumb, w.title, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
            else Text(w.appName, fontSize = 10.sp, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.align(Alignment.Center).padding(4.dp))
            client.icons[w.bundleID]?.let { icon ->
                Image(icon, null, modifier = Modifier.align(Alignment.BottomEnd).padding(2.dp).size(18.dp))
            }
        }
        if (active) LiveDot(Modifier.align(Alignment.BottomCenter).offset(y = 5.dp))
        DropdownMenu(expanded = lights, onDismissRequest = { lights = false }) {
            Text(w.title.ifEmpty { w.appName }, fontSize = 13.sp, color = SillColors.secondaryText, maxLines = 1,
                overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(horizontal = 14.dp, vertical = 6.dp).width(220.dp))
            DropdownMenuItem(leadingIcon = { Dot(SillColors.close) }, text = { Text("Close Window") }, onClick = { lights = false; client.windowCommand(w.id, "close") })
            DropdownMenuItem(leadingIcon = { Dot(SillColors.minimize) }, text = { Text("Minimize") }, onClick = { lights = false; client.windowCommand(w.id, "minimize") })
            DropdownMenuItem(leadingIcon = { Dot(SillColors.zoom) }, text = { Text("Full Screen") }, onClick = { lights = false; client.windowCommand(w.id, "fullScreen") })
        }
    }
}

@Composable
private fun Dot(c: Color) = Box(Modifier.size(12.dp).clip(CircleShape).background(c))

/**
 * A tap, or a hold of `holdMs` that clicks nothing: the system's long press has a fixed length, and
 * the hold here is the person's own (0.2 to 2 s). A finger that moves past the touch slop first is the
 * strip's scroll, and neither.
 */
private fun Modifier.holdOrTap(holdMs: Long, onTap: () -> Unit, onHold: () -> Unit): Modifier = pointerInput(holdMs) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false)
        val slop = viewConfiguration.touchSlop
        var outcome = 0   // 0: still down at the timeout; 1: lifted (a tap); 2: moved or taken
        withTimeoutOrNull(holdMs) {
            while (true) {
                val ev = awaitPointerEvent()
                val c = ev.changes.firstOrNull { it.id == down.id }
                if (c == null) { outcome = 2; break }
                if (c.changedToUp()) { outcome = if (c.isConsumed) 2 else 1; break }
                if (c.isConsumed || (c.position - down.position).getDistance() > slop) { outcome = 2; break }
            }
        }
        when (outcome) {
            1 -> onTap()
            0 -> {
                onHold()
                // The rest of this touch belongs to the hold: its lift clicks nothing.
                while (true) {
                    val ev = awaitPointerEvent()
                    ev.changes.forEach { it.consume() }
                    if (ev.changes.all { !it.pressed }) break
                }
            }
        }
    }
}

@Composable
private fun heldNavigationInsets(windowSize: IntSize, keyboardUp: Boolean): HeldNavigationInsets.Insets {
    val orientation = LocalConfiguration.current.orientation
    val density = LocalDensity.current
    val direction = LocalLayoutDirection.current
    val bars = WindowInsets.navigationBars
    val insets = HeldNavigationInsets.Insets(bars.getLeft(density, direction), bars.getTop(density),
        bars.getRight(density, direction), bars.getBottom(density))
    var state by remember(windowSize, orientation) { mutableStateOf(HeldNavigationInsets.start(insets, keyboardUp)) }
    LaunchedEffect(windowSize, orientation, insets, keyboardUp) {
        // A persistent bar still gets its padding even if no more inset updates arrive.
        while (true) {
            val next = HeldNavigationInsets.update(state, insets, keyboardUp, SystemClock.elapsedRealtime())
            state = next
            val dueAt = next.nextUpdateAt ?: break
            delay((dueAt - SystemClock.elapsedRealtime()).coerceAtLeast(1))
        }
    }
    return state.insets
}

/**
 * The picture and what goes over it: a Mac switched to another user covered and said why (LockedMac),
 * "Unlocking…" until its picture is back, and the off-console view's line.
 */
@Composable
private fun StreamPicture(
    client: SillClient, modifier: Modifier, reportSize: Boolean = true, onTouched: () -> Boolean,
    chipCorner: Alignment = Alignment.BottomEnd, chipShown: Boolean = true,
    zoom: StreamZoomState, composing: String?, keyboard: Int = 0,
) {
    Box(modifier) {
        VideoPanel(client, Modifier.fillMaxSize(), reportSize = reportSize, onTouched = onTouched, zoom = zoom, composing = composing, keyboard = keyboard)
        // The clipboard's chip in the picture's corner (ClipboardPolicy.chipCorner: under the bar
        // sideways, at the picture's bottom upright), only while nothing is open over the stream.
        val clipboard = client.clipboard as? ClipboardSync
        if (clipboard != null && chipShown && client.lockShade == null && client.visiblePrompt == null) ClipboardChip(
            mac = client.macName, device = deviceWord(LocalContext.current), chip = clipboard.chip, note = clipboard.note,
            rightAway = clipboard.pasteRightAway, onPaste = { client.pasteClipboard() }, images = clipboard.offersImages,
            onDismiss = clipboard::dismissChip, onChipShown = clipboard::chipShown, modifier = Modifier.align(chipCorner).padding(8.dp),
        )
        val shade = client.lockShade
        if (shade != null) {
            Box(
                Modifier.fillMaxSize().background(SillColors.background.copy(alpha = 0.95f)).clickable(interactionSource = null, indication = null) {},
                contentAlignment = Alignment.Center,
            ) {
                Column(Modifier.padding(24.dp).semantics(mergeDescendants = true) {}, horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (shade == LockedMac.Shade.Unlocking) CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.dp, color = SillColors.accent)
                    Text(LockedMac.title(client.macName, shade, client.hostOS), fontSize = 17.sp, fontWeight = FontWeight.SemiBold,
                        textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                    LockedMac.detail(shade, client.sessionPaired)?.let {
                        Text(it, fontSize = 14.sp, color = SillColors.secondaryText, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                    }
                }
            }
        } else if (client.offConsoleView) {
            Text(
                LockedMac.viewLine(client.macName, client.hostOS), fontSize = 13.sp, maxLines = 3,
                modifier = Modifier.align(Alignment.TopCenter).padding(8.dp).clip(RoundedCornerShape(10.dp))
                    .background(SillColors.coal.copy(alpha = 0.90f)).padding(horizontal = 12.dp, vertical = 8.dp)
                    .semantics { liveRegion = androidx.compose.ui.semantics.LiveRegionMode.Polite },
            )
        }
    }
}

/**
 * The key row (PortraitStreamScreen's KeyRow): esc, tab and the latching modifiers; with room, the
 * arrows, the keyboard key and, while the Desktop streams, Spotlight (⌘Space).
 */
@Composable
private fun KeyRow(client: SillClient, latch: Latch, full: Boolean, onKeyboard: () -> Unit, keyboardUp: Boolean, modifier: Modifier = Modifier) {
    Row(modifier.fillMaxWidth().height(KEY_ROW).padding(horizontal = 8.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        // Twelve caps share a phone's width: the words take more of it than the arrows, so "shift" stays on one line.
        val w = if (full) 1.3f else 1f
        Cap("esc", w) { client.press(Keys.ESCAPE, latch.mods); latch.spend() }
        Cap("tab", w) { client.press(Keys.TAB, latch.mods); latch.spend() }
        if (client.wantsPassword) CapIcon(Icons.Filled.Password, "Password", lit = true) { client.openPasswordSheet() }
        // A Windows host gets ctrl and alt only: its Exact keys mode sends Command as the Windows key.
        val windows = client.hostOS == "windows"
        Cap("ctrl", w, lit = latch.mods and KeyMods.CONTROL != 0L) { latch.toggle(KeyMods.CONTROL) }
        Cap(if (windows) "alt" else "opt", w, lit = latch.mods and KeyMods.OPTION != 0L) { latch.toggle(KeyMods.OPTION) }
        if (!windows) Cap("cmd", w, lit = latch.mods and KeyMods.COMMAND != 0L) { latch.toggle(KeyMods.COMMAND) }
        Cap("shift", w, lit = latch.mods and KeyMods.SHIFT != 0L) { latch.toggle(KeyMods.SHIFT) }
        if (full) {
            CapIcon(Icons.AutoMirrored.Filled.KeyboardArrowLeft, "Left") { client.press(Keys.LEFT, latch.mods); latch.spend() }
            CapIcon(Icons.Filled.KeyboardArrowDown, "Down") { client.press(Keys.DOWN, latch.mods); latch.spend() }
            CapIcon(Icons.Filled.KeyboardArrowUp, "Up") { client.press(Keys.UP, latch.mods); latch.spend() }
            CapIcon(Icons.AutoMirrored.Filled.KeyboardArrowRight, "Right") { client.press(Keys.RIGHT, latch.mods); latch.spend() }
            CapIcon(Icons.Filled.Keyboard, if (keyboardUp) "Hide the keyboard" else "Show the keyboard", lit = keyboardUp, onClick = onKeyboard)
            if (client.hostOS == "macos" && client.active == StreamSource.Desktop) CapIcon(Icons.Filled.Search, "Spotlight") { client.press(Keys.SPACE, KeyMods.COMMAND); latch.spend() }
        }
    }
}

/** The key row's height (KeyRow), and the room it takes over the keyboard. */
private val KEY_ROW = 52.dp
private val KEY_STRIP = 56.dp

/**
 * Full screen's keys on top of the keyboard: esc and tab, the four modifiers, the four arrows, in groups,
 * each cap at least 48 dp wide with room around it; on a narrow phone the row scrolls sideways, its far
 * edge fading to say there is more. `onClose`, where the strip was asked for by its button, puts it away.
 */
@Composable
private fun KeyStrip(client: SillClient, latch: Latch, onKeyboard: () -> Unit, onClose: (() -> Unit)?) {
    val scroll = rememberScrollState()
    Row(
        Modifier.fillMaxWidth().height(KEY_STRIP)
            .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
            .drawWithContent {
                drawContent()
                if (scroll.value < scroll.maxValue) {
                    val fade = 32.dp.toPx()
                    drawRect(Brush.horizontalGradient(listOf(SillColors.background, Color.Transparent), startX = size.width - fade, endX = size.width),
                        topLeft = Offset(size.width - fade, 0f), blendMode = BlendMode.DstIn)
                }
            }
            .horizontalScroll(scroll).padding(horizontal = 10.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        val press = { key: Int -> { client.press(key, latch.mods); latch.spend() } }
        StripCap("esc", onClick = press(Keys.ESCAPE))
        StripCap("tab", onClick = press(Keys.TAB))
        if (client.wantsPassword) StripCap(icon = Icons.Filled.Password, label = "Password", lit = true) { client.openPasswordSheet() }
        Spacer(Modifier.width(6.dp))
        val windows = client.hostOS == "windows"
        StripCap("ctrl", lit = latch.mods and KeyMods.CONTROL != 0L) { latch.toggle(KeyMods.CONTROL) }
        StripCap(if (windows) "alt" else "opt", lit = latch.mods and KeyMods.OPTION != 0L) { latch.toggle(KeyMods.OPTION) }
        if (!windows) StripCap("cmd", lit = latch.mods and KeyMods.COMMAND != 0L) { latch.toggle(KeyMods.COMMAND) }
        StripCap("shift", lit = latch.mods and KeyMods.SHIFT != 0L) { latch.toggle(KeyMods.SHIFT) }
        Spacer(Modifier.width(6.dp))
        StripCap(icon = Icons.AutoMirrored.Filled.KeyboardArrowLeft, label = "Left", onClick = press(Keys.LEFT))
        StripCap(icon = Icons.Filled.KeyboardArrowDown, label = "Down", onClick = press(Keys.DOWN))
        StripCap(icon = Icons.Filled.KeyboardArrowUp, label = "Up", onClick = press(Keys.UP))
        StripCap(icon = Icons.AutoMirrored.Filled.KeyboardArrowRight, label = "Right", onClick = press(Keys.RIGHT))
        Spacer(Modifier.width(6.dp))
        StripCap(icon = Icons.Filled.Keyboard, label = "Hide the keyboard", lit = true, onClick = onKeyboard)
        if (onClose != null) {
            StripCap(icon = Icons.Filled.Close, label = "Hide the keys", onClick = onClose)
        }
    }
}

@Composable
private fun LiveDot(modifier: Modifier) {
    Box(modifier.size(5.dp).background(SillColors.accent, CircleShape))
}

@Composable
private fun StripCap(label: String, icon: ImageVector? = null, lit: Boolean = false, onClick: () -> Unit) {
    KeyCap(Modifier.widthIn(min = 48.dp).fillMaxHeight(), 10.dp, lit && icon == null, lit && icon != null, onClick) {
        Box(Modifier.padding(horizontal = 12.dp), contentAlignment = Alignment.Center) {
            if (icon != null) Icon(icon, label, tint = SillColors.snow, modifier = Modifier.size(22.dp))
            else Text(label, fontSize = 15.sp, color = if (lit) SillColors.accent else SillColors.snow, fontWeight = FontWeight.Medium)
        }
    }
}

@Composable
private fun RowScope.Cap(label: String, weight: Float = 1f, lit: Boolean = false, onClick: () -> Unit) {
    KeyCap(Modifier.weight(weight).fillMaxHeight(), 8.dp, lit, false, onClick) {
        Text(label, fontSize = 14.sp, color = if (lit) SillColors.accent else SillColors.snow,
            fontWeight = FontWeight.Medium, maxLines = 1, softWrap = false)
    }
}

@Composable
private fun RowScope.CapIcon(icon: ImageVector, description: String, lit: Boolean = false, onClick: () -> Unit) {
    KeyCap(Modifier.weight(1f).fillMaxHeight(), 8.dp, false, lit, onClick) {
        Icon(icon, description, tint = SillColors.snow, modifier = Modifier.size(22.dp))
    }
}

@Composable
private fun KeyCap(modifier: Modifier, radius: Dp, marked: Boolean, selected: Boolean, onClick: () -> Unit, content: @Composable () -> Unit) {
    val shape = RoundedCornerShape(radius)
    Box(modifier, propagateMinConstraints = true) {
        Box(
            Modifier.fillMaxHeight()
                .streamControl(shape, selected = selected, onClick = onClick)
                .then(if (marked) Modifier.border(2.dp, SillColors.accent, shape) else Modifier),
            contentAlignment = Alignment.Center,
        ) { content() }

        // A match-parent layer keeps the dot its own size (this box hands its children its
        // minimum size) and out of the row's measured bounds.
        if (marked) Box(Modifier.matchParentSize(), contentAlignment = Alignment.BottomCenter) {
            LiveDot(Modifier.offset(y = 8.dp))
        }
    }
}

@Composable
private fun Trackpad(client: SillClient, latch: Latch, zoom: StreamZoomState, modifier: Modifier, span: Dp?) {
    val density = androidx.compose.ui.platform.LocalDensity.current
    AndroidView(
        factory = { ctx -> TrackpadView(ctx, client) },
        update = { v ->
            v.verticalSpan = span?.let { with(density) { it.toPx() } }
            v.latched = { latch.mods }
            v.spendLatch = { latch.spend() }
            // A pinch on the pad zooms the picture above it, about the pointer (TrackpadView).
            v.zoomState = zoom
            v.pictureRect = { zoom.zoom.let { z -> fitRect(IntSize(z.paneW.toInt(), z.paneH.toInt()), client.videoSize) } }
        },
        modifier = modifier.clip(RoundedCornerShape(18.dp)).background(SillColors.coal),
    )
}

/**
 * A fold across the screen while the device is half open (the laptop pose), as its top and bottom in
 * window pixels; nil open flat, closed, or on a device without a fold (Jetpack WindowManager).
 */
@Composable
private fun rememberHorizontalFold(): Pair<Float, Float>? {
    val activity = androidx.compose.ui.platform.LocalContext.current as? android.app.Activity ?: return null
    var fold by remember { mutableStateOf<Pair<Float, Float>?>(null) }
    LaunchedEffect(activity) {
        androidx.window.layout.WindowInfoTracker.getOrCreate(activity).windowLayoutInfo(activity).collect { info ->
            val f = info.displayFeatures.filterIsInstance<androidx.window.layout.FoldingFeature>().firstOrNull {
                it.state == androidx.window.layout.FoldingFeature.State.HALF_OPENED &&
                    it.orientation == androidx.window.layout.FoldingFeature.Orientation.HORIZONTAL
            }
            fold = f?.let { it.bounds.top.toFloat() to it.bounds.bottom.toFloat() }
        }
    }
    return fold
}
