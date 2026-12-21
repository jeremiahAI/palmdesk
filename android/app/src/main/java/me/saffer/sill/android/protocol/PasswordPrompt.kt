package me.saffer.sill.android.protocol

fun SystemPrompt.line(mac: String): String = when (kind) {
    SystemPrompt.Kind.FIELD -> "Password field in ${app ?: mac}" + (site?.let { " · $it" } ?: "")
    SystemPrompt.Kind.TOUCH_ID -> "$mac wants Touch ID"
    SystemPrompt.Kind.PASSKEY -> "A passkey is needed on $mac"
    else -> if (lockScreen == true) "$mac is locked" else app?.let { "$it wants your Mac password" }
        ?: "$mac is asking for a password"
}

fun SystemPrompt.primary(saved: Boolean): String = when (kind) {
    SystemPrompt.Kind.TOUCH_ID -> "Use password"
    SystemPrompt.Kind.PASSKEY -> "OK"
    SystemPrompt.Kind.PASSWORD -> if (saved) if (lockScreen == true) "Unlock" else "Fill" else "Type"
    else -> "Type"
}

/** A password typed from the phone can answer it: the Mac's password or a password field. */
val SystemPrompt.takesPassword: Boolean get() = kind == SystemPrompt.Kind.PASSWORD || kind == SystemPrompt.Kind.FIELD

/** The phone may keep the password it types here: only the lock screen's, the Mac's login password. */
val SystemPrompt.savesPassword: Boolean get() = kind == SystemPrompt.Kind.PASSWORD && lockScreen == true

fun acceptedPrompt(original: SystemPrompt, current: SystemPrompt?, elapsed: Long, typed: Boolean): Boolean =
    typed && elapsed in 0..6000 && (current == null || !current.up || original.kind != current.kind)
