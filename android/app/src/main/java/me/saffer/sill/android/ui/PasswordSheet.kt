package me.saffer.sill.android.ui

import android.content.Context
import android.content.ContextWrapper
import android.text.InputType
import android.view.autofill.AutofillManager
import android.text.method.PasswordTransformationMethod
import android.view.View
import android.view.ViewStructure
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
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Fingerprint
import androidx.compose.material.icons.filled.Password
import androidx.compose.material.icons.filled.Visibility
import androidx.compose.material.icons.filled.Key
import androidx.compose.material.icons.filled.VisibilityOff
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import me.saffer.sill.android.protocol.line
import me.saffer.sill.android.protocol.primary
import me.saffer.sill.android.protocol.savesPassword
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import me.saffer.sill.android.client.SavedSecrets
import me.saffer.sill.android.client.SillClient
import me.saffer.sill.android.protocol.SystemPrompt
import javax.crypto.Cipher

@Composable
fun SystemPromptBanner(client: SillClient, modifier: Modifier = Modifier) {
    val prompt = client.visiblePrompt ?: return
    val activity = LocalContext.current.fragmentActivity()
    val macID = client.pairedPasswordMacID
    val saved = prompt.kind == SystemPrompt.Kind.PASSWORD && activity != null &&
        client.savedSecrets.available() && client.hasSavedPassword(macID)
    Row(
        modifier.clip(RoundedCornerShape(24.dp)).background(SillColors.coal.copy(alpha = 0.94f))
            .padding(horizontal = 14.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Column(Modifier.weight(1f, fill = false)) {
            Text(prompt.line(client.macName), fontSize = 14.sp, color = SillColors.snow)
            if (saved) Text("Saved password ready", fontSize = 12.sp, color = SillColors.secondaryText)
        }
        Button(colors = ButtonDefaults.buttonColors(containerColor = SillColors.ash, contentColor = SillColors.snow), onClick = {
            when (prompt.kind) {
                SystemPrompt.Kind.TOUCH_ID -> client.usePassword()
                SystemPrompt.Kind.PASSKEY -> client.dismissPrompt()
                else -> if (saved) useSaved(client, activity!!, macID!!, prompt) else client.openPasswordSheet()
            }
        }) {
            if (saved) Icon(Icons.Filled.Fingerprint, null)
            Text(prompt.primary(saved))
        }
        if (saved) TextButton(onClick = { client.openPasswordSheet() }) { Text("Type") }
    }
}

private fun useSaved(client: SillClient, activity: FragmentActivity, macID: String, prompt: SystemPrompt) {
    if (client.pairedPasswordMacID != macID) return
    val generation = client.passwordSessionGeneration
    val secrets = client.savedSecrets
    val mac = client.macName
    when (val o = secrets.opener(macID)) {
        is SavedSecrets.Opener.Ready -> authenticate(activity, o.cipher, "Password for $mac", "Use your fingerprint to send the saved password",
            onOk = { c ->
                val chars = secrets.open(macID, c)
                if (chars == null) client.notice("The saved password couldn't be read.")
                else if (client.systemPrompt == prompt && client.pairedPasswordMacID == macID && client.passwordSessionGeneration == generation) {
                    if (client.sendSecret(chars, true, prompt)) client.watchSavedPassword(prompt)
                } else chars.fill('\u0000')
            }, onFail = {})
        SavedSecrets.Opener.Invalidated -> {
            client.savedSecretsChanged()
            client.notice("Fingerprints changed on this phone, so the saved password was removed. Type it again.")
            client.openPasswordSheet()
        }
        SavedSecrets.Opener.Missing -> { client.savedSecretsChanged(); client.notice("No password is saved for $mac.") }
    }
}

private class SitePasswordEdit(context: Context, private val site: String?) : EditText(context) {
    override fun onProvideAutofillStructure(structure: ViewStructure, flags: Int) {
        super.onProvideAutofillStructure(structure, flags)
        site?.let { structure.setWebDomain(it) }
    }
}

/**
 * The Password sheet: a password field password managers fill, Send (Return after it) or Send without
 * Return, and, with a strong biometric on this phone, saving it for this Mac or using the saved one.
 * The field's text is copied into a CharArray once, overwritten in the field, and wiped once sent.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PasswordSheet(client: SillClient) {
    val context = LocalContext.current
    val activity = remember(context) { context.fragmentActivity() }
    val macID = remember { client.currentMac?.macID }
    val generation = remember { client.passwordSessionGeneration }
    val paired = macID != null && client.pairedPasswordMacID == macID
    val secrets = client.savedSecrets
    val prompt = remember { client.systemPrompt }
    // Saved only from the lock screen: another sheet (a keychain, another user) may ask for a different password.
    val canSave = prompt?.savesPassword == true && remember { secrets.available() } && paired && activity != null
    val hasSaved = paired && client.hasSavedPassword(macID)
    var save by remember { mutableStateOf(!hasSaved) }
    var field by remember { mutableStateOf<EditText?>(null) }
    var sending by remember { mutableStateOf(false) }
    var shown by remember { mutableStateOf(false) }
    val mac = client.macName

    DisposableEffect(field) {
        val edit = field
        onDispose {
            edit?.text?.let { e -> e.replace(0, e.length, " ".repeat(e.length)); e.clear() }
        }
    }

    fun take(): CharArray? {
        val e = field?.text ?: return null
        val n = e.length
        if (n == 0) return null
        val chars = CharArray(n).also { android.text.TextUtils.getChars(e, 0, n, it, 0) }
        e.replace(0, n, " ".repeat(n))       // over the field's own characters, then gone
        e.clear()
        return chars
    }

    fun deliver(chars: CharArray, enter: Boolean): Boolean {
        if (client.systemPrompt != prompt || client.currentMac?.macID != macID || client.passwordSessionGeneration != generation) {
            chars.fill('\u0000')
            client.closePasswordSheet()
            return false
        }
        val sent = client.sendSecret(chars, enter, prompt)
        if (!sent) client.notice("$mac isn't taking passwords right now.")
        client.closePasswordSheet()
        return sent
    }

    fun send(enter: Boolean) {
        if (sending) return
        val chars = take() ?: return
        sending = true
        val sealer = if (save && canSave) secrets.sealer(macID!!) else null
        if (save && canSave && sealer == null) client.notice("The password couldn't be saved on this phone.")
        if (sealer == null) { deliver(chars, enter); return }
        authenticate(activity!!, sealer, "Save the password for $mac", "Use your fingerprint to keep it on this phone",
            onOk = { c ->
                val sealed = secrets.seal(c, chars)
                if (sealed == null) client.notice("The password couldn't be saved on this phone.")
                if (deliver(chars, enter) && sealed != null && prompt != null)
                    client.awaitPasswordAcceptance(macID!!, prompt, sealed)
            },
            onFail = { deliver(chars, enter) },
        )
    }

    // Opens all the way (no half-open step that leaves Send under the navigation bar), one surface.
    // Experimental (Settings): only a paired device, only a website's field, only with the setting on.
    val autofill = client.passwordAutofill && paired && prompt?.site != null
    ModalBottomSheet(
        onDismissRequest = { field?.text?.let { e -> e.replace(0, e.length, " ".repeat(e.length)); e.clear() }; client.closePasswordSheet() },
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = SillColors.surface,
    ) {
        Column(
            // Above the keyboard, and scrolls when the two do not fit, so the field stays in sight as it is typed in.
            Modifier.fillMaxWidth().imePadding().navigationBarsPadding().verticalScroll(rememberScrollState())
                .padding(start = 20.dp, end = 20.dp, bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(if (prompt?.kind == SystemPrompt.Kind.FIELD) "Password for ${prompt.site ?: prompt.app ?: mac}" else "Password for $mac", fontSize = 18.sp, fontWeight = FontWeight.SemiBold, color = SillColors.snow)
            if (client.isPasswordNotice) client.notice?.let { Text(it, color = SillColors.secondaryText, fontSize = 14.sp) }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                AndroidView(
                    factory = { ctx ->
                        SitePasswordEdit(ctx, prompt?.site?.takeIf { autofill }).apply {
                            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
                            if (autofill) {
                                setAutofillHints(View.AUTOFILL_HINT_PASSWORD)
                                importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_YES
                            } else importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
                            hint = "Password"
                            setSingleLine()
                            // setSingleLine swaps in its own transformation, which shows the text: mask it again.
                            transformationMethod = PasswordTransformationMethod.getInstance()
                            setTextColor(SillColors.snow.toArgb())
                            setHintTextColor(SillColors.smoke.toArgb())
                            imeOptions = EditorInfo.IME_ACTION_SEND
                            setOnEditorActionListener { _, action, _ -> if (action == EditorInfo.IME_ACTION_SEND) { send(true); true } else false }
                            field = this
                            // Focus once the sheet has settled: focused mid-slide, autofill never saw the field. Focus alone
                            // can bring the keyboard's account chips; asking autofill here also stacked its full-screen picker on the sheet.
                            postDelayed({
                                requestFocus()
                                ctx.getSystemService(InputMethodManager::class.java)?.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT)
                            }, 400)
                        }
                    },
                    update = { e ->
                        val want = if (shown) null else PasswordTransformationMethod.getInstance()
                        if (e.transformationMethod != want) { e.transformationMethod = want; e.setSelection(e.text.length) }
                    },
                    modifier = Modifier.weight(1f).height(56.dp),
                )
                // The keyboard's account chips come only sometimes, so a key that always asks the password manager.
                if (autofill) IconButton(onClick = {
                    field?.let { f -> f.requestFocus(); f.context.getSystemService(AutofillManager::class.java)?.requestAutofill(f) }
                }) { Icon(Icons.Filled.Key, "Fill from password manager", tint = SillColors.secondaryText) }
                IconButton(onClick = { shown = !shown }) {
                    Icon(if (shown) Icons.Filled.VisibilityOff else Icons.Filled.Visibility,
                        if (shown) "Hide password" else "Show password", tint = SillColors.secondaryText)
                }
            }
            if (canSave) Row(
                Modifier.fillMaxWidth().clickable { save = !save }, verticalAlignment = Alignment.CenterVertically,
            ) {
                Checkbox(save, { save = it }, colors = CheckboxDefaults.colors(checkedColor = SillColors.accent))
                Text(if (hasSaved) "Replace saved password" else "Save for fingerprint unlock", fontSize = 14.sp, color = SillColors.snow)
            }
            if (hasSaved) TextButton(onClick = {
                client.forgetSavedPassword(macID!!)
                save = false
            }, enabled = !sending) { Text("Forget saved password") }
            Button(
                onClick = { send(true) }, enabled = !sending, modifier = Modifier.fillMaxWidth(),
                colors = ButtonDefaults.buttonColors(containerColor = SillColors.ash, contentColor = SillColors.snow),
            ) { Text("Send") }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                TextButton(onClick = { send(false) }, enabled = !sending) { Text("Send without Return") }
                TextButton(onClick = { client.closePasswordSheet() }, enabled = !sending) { Text("Cancel") }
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
