package io.github.chinmay28.openring.core

import io.github.chinmay28.openring.core.RelayWire.FromShell
import io.github.chinmay28.openring.core.RelayWire.ToShell
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RelayClientTest {
    private class RecordingGatt : RelayClient.Gatt {
        val calls = mutableListOf<String>()
        override fun connect(address: String) { calls += "connect $address" }
        override fun disconnect() { calls += "disconnect" }
        override fun write(data: ByteArray) { calls += "write ${data.hex()}" }
    }

    private val gatt = RecordingGatt()
    private val sent = mutableListOf<FromShell>()
    private val relay = RelayClient(gatt) { sent += RelayWire.decodeFromShell(it) }

    private fun engine(msg: ToShell) = relay.onEngineMessage(RelayWire.encode(msg))

    private fun connected(address: String = "AA:BB") {
        engine(ToShell.Connect(address))
        relay.onRingReady(address)
        sent.clear()
        gatt.calls.clear()
    }

    @Test
    fun saysHelloFirst() {
        relay.start()
        assertEquals(listOf(FromShell.Hello(RelayWire.VERSION)), sent)
    }

    @Test
    fun connectsOnceAndReportsTheLink() {
        engine(ToShell.Connect("AA:BB"))
        engine(ToShell.Connect("AA:BB")) // already on its way
        assertEquals(listOf("connect AA:BB"), gatt.calls)
        assertTrue(sent.isEmpty())

        relay.onRingReady("AA:BB")
        assertTrue(relay.isRingConnected)
        assertEquals(listOf(FromShell.Link(true)), sent)

        engine(ToShell.Connect("AA:BB")) // already connected: answered at once
        assertEquals(listOf("connect AA:BB"), gatt.calls)
        assertEquals(listOf(FromShell.Link(true), FromShell.Link(true)), sent)
    }

    @Test
    fun aWriteWithNoRingFailsAtOnce() {
        engine(ToShell.Write(9, byteArrayOf(1)))
        assertEquals(listOf(FromShell.WriteResult(9, RelayClient.STATUS_NOT_CONNECTED)), sent)
        assertTrue(gatt.calls.isEmpty())
    }

    @Test
    fun oneWriteInFlightTheRestWaitTheirTurn() {
        connected()
        engine(ToShell.Write(1, byteArrayOf(1)))
        engine(ToShell.Write(2, byteArrayOf(2)))
        assertEquals(listOf("write 01"), gatt.calls)

        relay.onWriteDone(0)
        assertEquals(listOf("write 01", "write 02"), gatt.calls)
        relay.onWriteDone(257) // GATT_FAILURE doesn't fit a byte
        assertEquals(
            listOf(FromShell.WriteResult(1, 0), FromShell.WriteResult(2, RelayClient.STATUS_FAILED)),
            sent,
        )
        relay.onWriteDone(0) // nothing in flight: ignored
        assertEquals(2, sent.size)
    }

    @Test
    fun losingTheRingFailsEveryPendingWrite() {
        connected()
        engine(ToShell.Write(1, byteArrayOf(1)))
        engine(ToShell.Write(2, byteArrayOf(2)))
        relay.onRingLost()
        assertFalse(relay.isRingConnected)
        assertEquals(
            listOf(
                FromShell.WriteResult(1, RelayClient.STATUS_NOT_CONNECTED),
                FromShell.WriteResult(2, RelayClient.STATUS_NOT_CONNECTED),
                FromShell.Link(false),
            ),
            sent,
        )
    }

    @Test
    fun disconnectWithNothingConnectedIsAnsweredAtOnce() {
        engine(ToShell.Disconnect)
        assertEquals(listOf(FromShell.Link(false)), sent)
        assertTrue(gatt.calls.isEmpty())
    }

    @Test
    fun disconnectDropsTheRing() {
        connected()
        engine(ToShell.Disconnect)
        assertEquals(listOf("disconnect"), gatt.calls)
        relay.onRingLost()
        assertEquals(listOf(FromShell.Link(false)), sent)
    }

    @Test
    fun notificationsPassThroughUntouched() {
        relay.onNotification("2f022e00".unhex())
        assertEquals(listOf(FromShell.Notify("2f022e00".unhex())), sent)
    }

    @Test
    fun whenTheEngineGoesTheRingIsDropped() {
        connected()
        engine(ToShell.Write(1, byteArrayOf(1)))
        relay.onEngineGone()
        assertEquals(listOf("write 01", "disconnect"), gatt.calls)
        assertFalse(relay.isRingConnected)
        relay.onWriteDone(0) // the late callback is forgotten
        assertTrue(sent.isEmpty())
    }
}
