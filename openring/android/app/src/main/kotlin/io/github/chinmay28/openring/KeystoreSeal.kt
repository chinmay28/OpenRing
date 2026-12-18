package io.github.chinmay28.openring

import android.annotation.SuppressLint
import android.content.Context
import androidx.core.content.edit
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import io.github.chinmay28.openring.core.Seal
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The Android half of [Seal]: an AES-256-GCM key in the Android Keystore
 * (never readable by the app itself) wraps the seal, which is kept in the
 * app's preferences. `iv (12) || ciphertext || tag`.
 */
object KeystoreSeal {
    private const val ALIAS = "openring-seal"
    private const val PREFS = "openring"
    private const val PREF_SEAL = "seal"
    private const val IV = 12

    /** The seal for this launch, or `null` without a usable Keystore. */
    fun obtain(context: Context): String? {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val store = object : Seal.Store {
            override fun read(): String? = prefs.getString(PREF_SEAL, null)
            // Synchronously: the seal must be on disk before the engine seals
            // the ring's key with it, or a crash right after would lose the key.
            @SuppressLint("ApplySharedPref")
            override fun write(value: String) {
                prefs.edit(commit = true) { putString(PREF_SEAL, value) }
            }
        }
        return Seal.obtain(store, Wrapper)
    }

    private object Wrapper : Seal.Wrapper {
        override fun wrap(plain: ByteArray): ByteArray {
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, key(create = true))
            return cipher.iv + cipher.doFinal(plain)
        }

        override fun unwrap(wrapped: ByteArray): ByteArray {
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, key(create = false), GCMParameterSpec(128, wrapped, 0, IV))
            return cipher.doFinal(wrapped, IV, wrapped.size - IV)
        }

        private fun key(create: Boolean): SecretKey {
            val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
            (ks.getKey(ALIAS, null) as? SecretKey)?.let { return it }
            check(create) { "no Keystore key" }
            val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            gen.init(
                KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build(),
            )
            return gen.generateKey()
        }
    }
}
