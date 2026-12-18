package io.github.chinmay28.openring.core

import java.security.SecureRandom
import java.util.Base64

/**
 * The key that seals the ring's key at rest (`engine/src/seal.rs`): 32
 * random bytes, made once, kept wrapped by a [Wrapper] (the Android Keystore
 * in `:app`) in a [Store], and passed to the engine at every launch.
 */
object Seal {
    /** Somewhere to keep the wrapped seal (the app's preferences). */
    interface Store {
        fun read(): String?
        fun write(value: String)
    }

    /** Wraps and unwraps with a key that never leaves the device. */
    interface Wrapper {
        fun wrap(plain: ByteArray): ByteArray
        fun unwrap(wrapped: ByteArray): ByteArray
    }

    private const val BYTES = 32

    /**
     * The seal as 64 hex digits, made and stored on first use. `null` when the
     * wrapper can't work at all (no usable Keystore): the engine then keeps
     * the key as before, a private file.
     *
     * If the stored seal can't be unwrapped any more (the Keystore entry was
     * lost), a new one replaces it: the key sealed with the old one is lost
     * either way, and the engine reads it as no key, so the owner pairs or
     * imports again instead of being stuck.
     */
    fun obtain(store: Store, wrapper: Wrapper, random: (Int) -> ByteArray = ::secureBytes): String? {
        store.read()?.let { stored ->
            runCatching { wrapper.unwrap(Base64.getDecoder().decode(stored)) }
                .getOrNull()
                ?.takeIf { it.size == BYTES }
                ?.let { return hex(it) }
        }
        val seal = random(BYTES)
        val wrapped = runCatching { wrapper.wrap(seal) }.getOrNull() ?: return null
        store.write(Base64.getEncoder().encodeToString(wrapped))
        return hex(seal)
    }

    private fun secureBytes(n: Int) = ByteArray(n).also { SecureRandom().nextBytes(it) }

    private fun hex(b: ByteArray) = b.joinToString("") { "%02x".format(it) }
}
