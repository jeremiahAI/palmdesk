package me.saffer.sill.android.protocol

/** A missing OS on a known host is the legacy Mac protocol; null before finding a host is unknown. */
object HostWords {
    fun effectiveOS(os: String?): String = os ?: "macos"

    fun kind(os: String?): String = when (os) {
        "macos" -> "Mac"
        "windows" -> "PC"
        else -> "computer"
    }

    fun displayName(name: String?, os: String?): String =
        name?.takeIf { it.isNotBlank() } ?: kind(os).replaceFirstChar { it.uppercaseChar() }

    fun the(name: String?, os: String?): String = name?.takeIf { it.isNotBlank() } ?: "the ${kind(os)}"
    fun subject(name: String?, os: String?): String = name?.takeIf { it.isNotBlank() } ?: "The ${kind(os)}"
    fun your(name: String?, os: String?): String = name?.takeIf { it.isNotBlank() } ?: "your ${kind(os)}"
    fun thisHost(name: String?, os: String?): String = name?.takeIf { it.isNotBlank() } ?: "this ${kind(os)}"
}
