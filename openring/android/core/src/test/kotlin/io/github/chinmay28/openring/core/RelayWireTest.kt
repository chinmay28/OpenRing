package io.github.chinmay28.openring.core

import io.github.chinmay28.openring.core.RelayWire.FromShell
import io.github.chinmay28.openring.core.RelayWire.ToShell
import io.github.chinmay28.openring.core.RelayWire.WireException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

/** The same bytes `engine/src/relay/wire.rs` pins: change both together. */
class RelayWireTest {
    @Test
    fun shellMessagesHaveThePinnedBytes() {
        val cases = listOf(
            FromShell.Hello(1) to "0101",
            FromShell.Notify("2f022e00".unhex()) to "022f022e00",
            FromShell.Notify(ByteArray(0)) to "02",
            FromShell.WriteResult(0x01020304, 0) to "030102030400",
            FromShell.WriteResult(7, 0x85) to "030000000785",
            FromShell.Link(true) to "0401",
            FromShell.Link(false) to "0400",
        )
        for ((msg, bytes) in cases) {
            assertEquals("$msg", bytes, msg.encode().hex())
            assertEquals(msg, RelayWire.decodeFromShell(bytes.unhex()))
        }
    }

    @Test
    fun engineMessagesHaveThePinnedBytes() {
        val cases = listOf(
            ToShell.Write(1, "080300".unhex()) to "8100000001080300",
            ToShell.Connect("A0:B1") to "8241303a4231",
            ToShell.Disconnect to "83",
        )
        for ((msg, bytes) in cases) {
            assertEquals("$msg", bytes, RelayWire.encode(msg).hex())
            assertEquals(msg, RelayWire.decodeToShell(bytes.unhex()))
        }
    }

    @Test
    fun writeIdsUseAllThirtyTwoBits() {
        val msg = ToShell.Write(0xfffffffeL, byteArrayOf(1))
        assertEquals("81fffffffe01", RelayWire.encode(msg).hex())
        assertEquals(msg, RelayWire.decodeToShell("81fffffffe01".unhex()))
    }

    @Test
    fun malformedMessagesAreRefused() {
        for (bad in listOf("", "7f", "02", "810000", "8300", "82ff")) {
            assertThrows(bad, WireException::class.java) { RelayWire.decodeToShell(bad.unhex()) }
        }
        for (bad in listOf("", "83", "01", "03000001", "0402")) {
            assertThrows(bad, WireException::class.java) { RelayWire.decodeFromShell(bad.unhex()) }
        }
    }
}
