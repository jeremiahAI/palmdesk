package me.saffer.sill.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Computer
import androidx.compose.material.icons.filled.QrCodeScanner
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import me.saffer.sill.android.client.SillClient
import me.saffer.sill.android.crypto.ScannedCode
import me.saffer.sill.android.ui.scan.QrScanner
import me.saffer.sill.android.ui.scan.WideButton

/**
 * The Mac opened its pairing window for this device's ask: a sheet with the Mac's name, Scan Code
 * first (the window shows a QR code beside the digits), and the 12 digits a tap away. A scanned
 * code is held to this Mac's key (ScannedCode) and pairs with nothing typed.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun HomePairSheet(client: SillClient, ask: SillClient.HomeAsk) {
    val mac = ask.found.serviceName
    var code by remember(ask) { mutableStateOf("") }
    var scanning by remember(ask) { mutableStateOf(false) }
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(
        onDismissRequest = { client.cancelHomeAsk() }, sheetState = sheet,
        containerColor = SillColors.surfaceHigh, contentColor = SillColors.snow,
        shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp),
    ) {
        Column(
            Modifier.fillMaxWidth().navigationBarsPadding().imePadding().padding(start = 24.dp, end = 24.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(18.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(48.dp).background(SillColors.coal, RoundedCornerShape(12.dp)), contentAlignment = Alignment.Center) {
                    Icon(Icons.Filled.Computer, null, tint = SillColors.snow, modifier = Modifier.size(26.dp))
                }
                Column(Modifier.padding(start = 14.dp)) {
                    Text("Pair with $mac", fontSize = 21.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.semantics { heading() })
                    Text("It’s showing a pairing code now.", color = SillColors.secondaryText, fontSize = 14.sp)
                }
            }
            WideButton("Scan Code", primary = code.length != 12, enabled = !client.pairing,
                icon = { Icon(Icons.Filled.QrCodeScanner, null, Modifier.size(20.dp)) }) { scanning = true }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                HorizontalDivider(Modifier.weight(1f), color = SillColors.outline)
                Text("or type the 12 digits", color = SillColors.secondaryText, fontSize = 13.sp)
                HorizontalDivider(Modifier.weight(1f), color = SillColors.outline)
            }
            OutlinedTextField(
                value = code, onValueChange = { v -> code = v.filter { it.isDigit() }.take(12); client.clearPairError() },
                label = { Text("Code") }, placeholder = { Text("1234 5678 9012") }, singleLine = true,
                visualTransformation = CodeGrouping,
                textStyle = TextStyle(fontFamily = FontFamily.Monospace, fontSize = 20.sp, letterSpacing = 2.sp),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { if (code.length == 12) client.pairHomeCode(code) }),
                shape = RoundedCornerShape(12.dp),
                colors = OutlinedTextFieldDefaults.colors(unfocusedContainerColor = SillColors.surface, focusedContainerColor = SillColors.surface),
                modifier = Modifier.fillMaxWidth(),
            )
            client.pairError?.let { Text(it, color = SillColors.danger, fontSize = 14.sp) }
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                TextButton(onClick = { client.cancelHomeAsk() }, modifier = Modifier.weight(1f).height(52.dp),
                    colors = ButtonDefaults.textButtonColors(containerColor = SillColors.ash, contentColor = SillColors.snow)) {
                    Text("Cancel", fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
                }
                Box(Modifier.weight(1f)) {
                    WideButton("Pair", primary = code.length == 12, enabled = code.length == 12 && !client.pairing) { client.pairHomeCode(code) }
                }
            }
        }
    }
    if (scanning) {
        QrScanner(
            macName = mac,
            onScanned = { text ->
                when (val r = ScannedCode.read(text, expectedMac = ask.macFingerprint, expectedName = mac, expectedOS = ask.found.effectiveOS)) {
                    is ScannedCode.Outcome.Refused -> r.message
                    is ScannedCode.Outcome.Pair -> { scanning = false; client.pairHomeLink(r.link); null }
                }
            },
            onClose = { scanning = false },
            onEnterCode = { scanning = false },
        )
    }
}
