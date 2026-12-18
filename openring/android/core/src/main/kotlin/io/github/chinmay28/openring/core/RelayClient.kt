package io.github.chinmay28.openring.core

import io.github.chinmay28.openring.core.RelayWire.FromShell
import io.github.chinmay28.openring.core.RelayWire.ToShell

/**
 * The shell's half of the BLE relay, as a plain state machine: what to do
 * with each message from the engine, and what to tell the engine about each
 * thing the ring does. It knows nothing of Android or sockets; `:app` feeds
 * it GATT callbacks and socket frames and carries out what it asks.
 *
 * Not thread-safe: the app calls it from one thread (its relay handler).
 *
 * Rules it keeps (the engine relies on them, see relay/mod.rs):
 * - hello first, in [RelayWire.VERSION];
 * - one GATT write at a time; a write that arrives while one is in flight
 *   waits its turn (the engine already serializes, this is a backstop);
 * - every write gets a result: the GATT status, or [STATUS_NOT_CONNECTED]
 *   if there is no ring to write to;
 * - the link state is reported whenever it changes, and a connect for the
 *   ring already connected is answered at once.
 */
class RelayClient(
    private val gatt: Gatt,
    private val toEngine: (ByteArray) -> Unit,
) {
    /** The ring's GATT connection, as the app implements it. */
    interface Gatt {
        /** Connect (bonding, discovering services and enabling notifications), then call [onRingReady]. */
        fun connect(address: String)

        /** Drop the connection; [onRingLost] follows (or not, if there was none). */
        fun disconnect()

        /** Write with response; [onWriteDone] follows. */
        fun write(data: ByteArray)
    }

    private var ready: String? = null
    private var connecting: String? = null
    private var inFlight: Long? = null
    private val queued = ArrayDeque<ToShell.Write>()

    val isRingConnected: Boolean get() = ready != null

    /** The socket is open: say hello. */
    fun start() = send(FromShell.Hello())

    /** One frame from the engine. Throws [RelayWire.WireException] if it is malformed: close the socket. */
    fun onEngineMessage(frame: ByteArray) {
        when (val msg = RelayWire.decodeToShell(frame)) {
            is ToShell.Connect -> when (msg.address) {
                ready -> send(FromShell.Link(true))
                connecting -> {} // already on its way
                else -> {
                    connecting = msg.address
                    gatt.connect(msg.address)
                }
            }
            ToShell.Disconnect -> {
                if (ready == null && connecting == null) {
                    send(FromShell.Link(false))
                } else {
                    gatt.disconnect()
                }
            }
            is ToShell.Write -> {
                when {
                    ready == null -> send(FromShell.WriteResult(msg.id, STATUS_NOT_CONNECTED))
                    inFlight != null -> queued.addLast(msg)
                    else -> issue(msg)
                }
            }
        }
    }

    /** The ring is connected and its notifications are on. */
    fun onRingReady(address: String) {
        connecting = null
        ready = address
        send(FromShell.Link(true))
    }

    /** The connection failed or dropped. Writes waiting for it fail. */
    fun onRingLost() {
        val hadSomething = ready != null || connecting != null
        ready = null
        connecting = null
        inFlight?.let { send(FromShell.WriteResult(it, STATUS_NOT_CONNECTED)) }
        inFlight = null
        while (queued.isNotEmpty()) send(FromShell.WriteResult(queued.removeFirst().id, STATUS_NOT_CONNECTED))
        if (hadSomething) send(FromShell.Link(false))
    }

    /** The write in flight finished with this GATT status. */
    fun onWriteDone(status: Int) {
        val id = inFlight ?: return
        inFlight = null
        send(FromShell.WriteResult(id, if (status in 0..0xfe) status else STATUS_FAILED))
        queued.removeFirstOrNull()?.let(::issue)
    }

    /** The ring sent a notification. */
    fun onNotification(data: ByteArray) = send(FromShell.Notify(data))

    /** The engine went away (socket closed): drop the ring, nobody is listening. */
    fun onEngineGone() {
        queued.clear()
        inFlight = null
        if (ready != null || connecting != null) gatt.disconnect()
        ready = null
        connecting = null
    }

    private fun issue(write: ToShell.Write) {
        inFlight = write.id
        gatt.write(write.data)
    }

    private fun send(msg: FromShell) = toEngine(msg.encode())

    companion object {
        /** A write with no ring to go to. */
        const val STATUS_NOT_CONNECTED = 0xff

        /** A GATT status that doesn't fit a byte (GATT_FAILURE is 257). */
        const val STATUS_FAILED = 0xff
    }
}
