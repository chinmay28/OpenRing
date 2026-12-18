package io.github.chinmay28.openring.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SealTest {
    private class Memory : Seal.Store {
        var value: String? = null
        override fun read() = value
        override fun write(value: String) { this.value = value }
    }

    /**
     * Stands in for the Keystore: tags what it wraps with its device key and,
     * like AES-GCM, refuses to unwrap anything wrapped under another one.
     */
    private class Device(val id: Byte) : Seal.Wrapper {
        override fun wrap(plain: ByteArray) = byteArrayOf(id) + plain.map { (it.toInt() xor id.toInt()).toByte() }
        override fun unwrap(wrapped: ByteArray): ByteArray {
            check(wrapped[0] == id) { "wrapped under another key" }
            return wrapped.drop(1).map { (it.toInt() xor id.toInt()).toByte() }.toByteArray()
        }
    }

    private object NoKeystore : Seal.Wrapper {
        override fun wrap(plain: ByteArray): ByteArray = throw IllegalStateException("no keystore")
        override fun unwrap(wrapped: ByteArray): ByteArray = throw IllegalStateException("no keystore")
    }

    private var counter = 0
    private fun random(n: Int) = ByteArray(n) { (counter++).toByte() }

    @Test
    fun madeOnceThenTheSameAtEveryLaunch() {
        val store = Memory()
        val first = Seal.obtain(store, Device(5), ::random)!!
        assertEquals(64, first.length)
        assertEquals(first, Seal.obtain(store, Device(5), ::random))
        assertFalse("stored wrapped, not in the clear", store.value!!.contains(first))
    }

    @Test
    fun aLostKeystoreKeyGetsANewSealThatStays() {
        val store = Memory()
        val first = Seal.obtain(store, Device(5), ::random)!!
        // The Keystore entry is gone; a new one can't open the stored seal.
        val second = Seal.obtain(store, Device(6), ::random)!!
        assertNotEquals(first, second)
        assertEquals(second, Seal.obtain(store, Device(6), ::random))
    }

    @Test
    fun withoutAKeystoreTheKeyStaysAPrivateFile() {
        val store = Memory()
        assertNull(Seal.obtain(store, NoKeystore, ::random))
        assertNull(store.value)
    }
}
