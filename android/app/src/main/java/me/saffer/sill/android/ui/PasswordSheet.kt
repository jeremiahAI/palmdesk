package me.saffer.sill.android.ui

import android.content.Context
import android.content.ContextWrapper
import android.text.InputType
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import androidx.biometric.BiometricPrompt
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Fingerprint
import androidx.compose.material.icons.filled.Password
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import me.saffer.sill.android.client.SavedSecrets
import me.saffer.sill.android.client.SillClient
import me.saffer.sill.android.protocol.SystemPrompt
import javax.crypto.Cipher

/** What the banner over the picture says while a sheet is up on the Mac. */
fun systemPromptLine(macName: String, kind: SystemPrompt.Kind?): String = when (kind) {
    SystemPrompt.Kind.TOUCH_ID -> "$macName is asking for Touch ID"
    SystemPrompt.Kind.PASSKEY -> "$macName is asking for a passkey"
    else -> "$macName is asking for a password"
}

/** While a sheet is up on the Mac: what asks, and a tap opens the Password sheet. */
@Composable
fun SystemPromptBanner(client: SillClient, modifier: Modifier = Modifier) {
    val prompt = client.systemPrompt ?: return
    Row(
        modifier.clip(RoundedCornerShape(14.dp)).background(Color(0xF0202226)).clickable { client.openPasswordSheet() }
            .padding(horizontal = 14.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Icon(if (prompt.kind == SystemPrompt.Kind.TOUCH_ID) Icons.Filled.Fingerprint else Icons.Filled.Password, null, tint = SillColors.accent)
        Text(systemPromptLine(client.macName, prompt.kind), fontSize = 14.sp)
        Text("Type", fontSize = 14.sp, color = SillColors.accent, fontWeight = FontWeight.Medium)
    }
}

/**
 * The Password sheet: a password field password managers fill, Send (Return after it) or Send without
 * Return, and, with a strong biometric on this phone, saving it for this Mac or using the saved one.
 * The field's text is copied into a CharArray once, overwritten in the field, and wiped once sent.
 */
@Composable
fun PasswordSheet(client: SillClient) {
    val context = LocalContext.current
    val activity = remember(context) { context.fragmentActivity() }
    val macID = client.currentMac?.macID
    val secrets = client.savedSecrets
    val canSave = remember { secrets.available() } && macID != null && activity != null
    val hasSaved = canSave && client.hasSavedPassword(macID)
    var save by remember { mutableStateOf(false) }
    var field by remember { mutableStateOf<EditText?>(null) }
    val mac = client.macName

    fun take(): CharArray? {
        val e = field?.text ?: return null
        val n = e.length
        if (n == 0) return null
        val chars = CharArray(n).also { android.text.TextUtils.getChars(e, 0, n, it, 0) }
        e.replace(0, n, " ".repeat(n))       // over the field's own characters, then gone
        e.clear()
        return chars
    }

    fun deliver(chars: CharArray, enter: Boolean) {
        if (!client.sendSecret(chars, enter)) client.notice("$mac isn't taking passwords right now.")
        client.closePasswordSheet()
    }

    fun send(enter: Boolean) {
        val chars = take() ?: return
        val sealer = if (save && canSave) secrets.sealer(macID!!) else null
        if (save && canSave && sealer == null) client.notice("The password couldn't be saved on this phone.")
        if (sealer == null) { deliver(chars, enter); return }
        authenticate(activity!!, sealer, "Save the password for $mac", "Use your fingerprint to keep it on this phone",
            onOk = { c ->
                if (secrets.seal(macID!!, c, chars)) client.savedSecretsChanged()
                else client.notice("The password couldn't be saved on this phone.")
                deliver(chars, enter)
            },
            onFail = { deliver(chars, enter) },
        )
    }

    fun useSaved() {
        when (val o = secrets.opener(macID ?: return)) {
            is SavedSecrets.Opener.Ready -> authenticate(activity ?: return, o.cipher, "Password for $mac", "Use your fingerprint to send the saved password",
                onOk = { c ->
                    val chars = secrets.open(macID, c)
                    if (chars == null) client.notice("The saved password couldn't be read.") else deliver(chars, true)
                },
                onFail = {},
            )
            SavedSecrets.Opener.Invalidated -> {
                client.savedSecretsChanged()
                client.notice("Fingerprints changed on this phone, so the saved password was removed. Type it again.")
            }
            SavedSecrets.Opener.Missing -> { client.savedSecretsChanged(); client.notice("No password is saved for $mac.") }
        }
    }

    Dialog(onDismissRequest = { field?.text?.let { e -> e.replace(0, e.length, " ".repeat(e.length)); e.clear() }; client.closePasswordSheet() }) {
        Column(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(20.dp)).background(SillColors.surface).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("Password for $mac", fontSize = 18.sp, fontWeight = FontWeight.SemiBold, color = Color.White)
            Text(
                client.systemPrompt?.let { systemPromptLine(mac, it.kind) + "." }
                    ?: "Typed once into the password field on $mac.",
                fontSize = 14.sp, color = SillColors.secondaryText,
            )
            AndroidView(
                factory = { ctx ->
                    EditText(ctx).apply {
                        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
                        setAutofillHints(View.AUTOFILL_HINT_PASSWORD)
                        importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_YES
                        hint = "Password"
                        setSingleLine()
                        setTextColor(android.graphics.Color.WHITE)
                        setHintTextColor(0x66FFFFFF)
                        imeOptions = EditorInfo.IME_ACTION_SEND
                        setOnEditorActionListener { _, action, _ -> if (action == EditorInfo.IME_ACTION_SEND) { send(true); true } else false }
                        field = this
                        post {
                            requestFocus()
                            ctx.getSystemService(InputMethodManager::class.java)?.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT)
                        }
                    }
                },
                modifier = Modifier.fillMaxWidth().height(56.dp),
            )
            if (canSave) Row(
                Modifier.fillMaxWidth().clickable { save = !save }, verticalAlignment = Alignment.CenterVertically,
            ) {
                Checkbox(save, { save = it }, colors = CheckboxDefaults.colors(checkedColor = SillColors.accent))
                Text("Save on this phone with fingerprint", fontSize = 14.sp, color = Color.White)
            }
            if (hasSaved) OutlinedButton(onClick = { useSaved() }, modifier = Modifier.fillMaxWidth()) {
                Icon(Icons.Filled.Fingerprint, null)
                Text("  Use fingerprint")
            }
            Button(
                onClick = { send(true) }, modifier = Modifier.fillMaxWidth(),
                colors = ButtonDefaults.buttonColors(containerColor = SillColors.accent, contentColor = Color(0xFF0B1A3D)),
            ) { Text("Send") }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                TextButton(onClick = { send(false) }) { Text("Send without Return") }
                TextButton(onClick = { client.closePasswordSheet() }) { Text("Cancel") }
            }
        }
    }
}

private fun authenticate(
    activity: FragmentActivity, cipher: Cipher, title: String, subtitle: String,
    onOk: (Cipher) -> Unit, onFail: () -> Unit,
) {
    val prompt = BiometricPrompt(activity, ContextCompat.getMainExecutor(activity), object : BiometricPrompt.AuthenticationCallback() {
        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
            result.cryptoObject?.cipher?.let(onOk) ?: onFail()
        }
        override fun onAuthenticationError(errorCode: Int, errString: CharSequence) = onFail()
    })
    val info = BiometricPrompt.PromptInfo.Builder()
        .setTitle(title).setSubtitle(subtitle).setNegativeButtonText("Cancel")
        .setAllowedAuthenticators(androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_STRONG)
        .build()
    prompt.authenticate(info, BiometricPrompt.CryptoObject(cipher))
}

private tailrec fun Context.fragmentActivity(): FragmentActivity? = when (this) {
    is FragmentActivity -> this
    is ContextWrapper -> baseContext.fragmentActivity()
    else -> null
}
