package me.saffer.sill.android.client

import android.content.Context
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.biometric.BiometricManager
import java.nio.ByteBuffer
import java.nio.CharBuffer
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * One Mac's password kept on this phone, per Mac (its macID, the pairing's identity): AES-GCM under an
 * AndroidKeyStore key that opens only for a strong biometric each time and dies when a fingerprint is
 * added. Only the ciphertext and its IV are stored. The ciphers it hands out go to BiometricPrompt's
 * CryptoObject; `seal` and `open` take them back once the person has authenticated.
 */
class SavedSecrets(context: Context) {
    private val app = context.applicationContext
    private val prefs = app.getSharedPreferences("palmdesk-secrets", Context.MODE_PRIVATE)
    private val keyStore: KeyStore by lazy { KeyStore.getInstance(STORE).apply { load(null) } }

    /** Whether this phone has a strong biometric enrolled: without one, nothing is offered. */
    fun available(): Boolean =
        BiometricManager.from(app).canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG) == BiometricManager.BIOMETRIC_SUCCESS

    fun has(macID: String): Boolean = prefs.contains(macID)

    fun forget(macID: String) {
        prefs.edit().remove(macID).apply()
        runCatching { keyStore.deleteEntry(alias(macID)) }
    }

    /** A cipher to seal a new password with, under the per-Mac key. Null if the Keystore refuses. */
    fun sealer(macID: String): Cipher? {
        fun make(): Cipher {
            val spec = KeyGenParameterSpec.Builder(alias(macID), KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .setUserAuthenticationRequired(true)
                .setInvalidatedByBiometricEnrollment(true)
                .apply { if (Build.VERSION.SDK_INT >= 30) setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG) }
                .build()
            val key = (keyStore.getKey(alias(macID), null) as? SecretKey)
                ?: KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE).apply { init(spec) }.generateKey()
            return Cipher.getInstance(TRANSFORM).apply { init(Cipher.ENCRYPT_MODE, key) }
        }
        return try {
            make()
        } catch (e: KeyPermanentlyInvalidatedException) {
            forget(macID)
            runCatching { make() }.getOrNull()
        } catch (e: Exception) {
            null
        }
    }

    sealed class Opener {
        data class Ready(val cipher: Cipher) : Opener()
        /** A fingerprint was added or removed since: the key is gone, and the saved password with it. */
        data object Invalidated : Opener()
        data object Missing : Opener()
    }

    /** A cipher to open the saved password with. */
    fun opener(macID: String): Opener {
        val (iv, _) = stored(macID) ?: return Opener.Missing
        val key = runCatching { keyStore.getKey(alias(macID), null) as? SecretKey }.getOrNull() ?: run { forget(macID); return Opener.Missing }
        return try {
            Opener.Ready(Cipher.getInstance(TRANSFORM).apply { init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, iv)) })
        } catch (e: KeyPermanentlyInvalidatedException) {
            forget(macID); Opener.Invalidated
        } catch (e: Exception) {
            Opener.Missing
        }
    }

    /** Seals `secret` with an authenticated cipher from `sealer`. The caller still wipes `secret`. */
    fun seal(cipher: Cipher, secret: CharArray): String? {
        val plain = utf8(secret)
        return try {
            val sealed = cipher.doFinal(plain)
            b64(cipher.iv) + ":" + b64(sealed)
        } catch (e: Exception) {
            null
        } finally {
            plain.fill(0)
        }
    }

    fun commit(macID: String, sealed: String) { prefs.edit().putString(macID, sealed).apply() }

    /** The saved password, opened with an authenticated cipher from `opener`; the caller wipes it. */
    fun open(macID: String, cipher: Cipher): CharArray? {
        val (_, sealed) = stored(macID) ?: return null
        val plain = runCatching { cipher.doFinal(sealed) }.getOrNull() ?: return null
        return try {
            val chars = Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(plain))
            val out = CharArray(chars.remaining()).also { chars.get(it) }
            if (chars.hasArray()) chars.array().fill('\u0000')
            out
        } catch (e: Exception) {
            null
        } finally {
            plain.fill(0)
        }
    }

    private fun stored(macID: String): Pair<ByteArray, ByteArray>? {
        val s = prefs.getString(macID, null) ?: return null
        val parts = s.split(":")
        if (parts.size != 2) return null
        return runCatching { Base64.decode(parts[0], Base64.NO_WRAP) to Base64.decode(parts[1], Base64.NO_WRAP) }.getOrNull()
    }

    private fun utf8(secret: CharArray): ByteArray {
        val buf = Charsets.UTF_8.newEncoder().encode(CharBuffer.wrap(secret))
        val out = ByteArray(buf.remaining()).also { buf.get(it) }
        if (buf.hasArray()) buf.array().fill(0)
        return out
    }

    private fun b64(b: ByteArray) = Base64.encodeToString(b, Base64.NO_WRAP)
    private fun alias(macID: String) = "palmdesk.secret.$macID"

    private companion object {
        const val STORE = "AndroidKeyStore"
        const val TRANSFORM = "AES/GCM/NoPadding"
    }
}
