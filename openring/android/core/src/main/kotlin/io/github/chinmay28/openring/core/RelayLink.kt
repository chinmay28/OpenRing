package io.github.chinmay28.openring.core

import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import okio.ByteString.Companion.toByteString
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit

/**
 * Keeps the shell attached to the engine's relay: one WebSocket to
 * `/_engine/link` for the current engine, reopened (with backoff) if it
 * drops while that engine lives, replaced when a new engine starts.
 *
 * Everything (the [RelayClient], the socket, GATT callbacks via [post]) runs
 * on [executor], which must be single-threaded: that is what makes the
 * state machine safe without locks.
 */
class RelayLink(
    gatt: RelayClient.Gatt,
    private val http: OkHttpClient,
    private val executor: ScheduledExecutorService,
    private val log: (String) -> Unit = {},
) {
    private val client = RelayClient(gatt) { frame -> socket?.send(frame.toByteString()) }
    private var endpoint: Endpoint? = null
    private var socket: WebSocket? = null
    private var generation = 0
    private var backoffMillis = MIN_BACKOFF

    @Volatile
    var attached: Boolean = false
        private set

    /** Attach to [endpoint], replacing any earlier engine. */
    fun attach(endpoint: Endpoint) = executor.execute {
        this.endpoint = endpoint
        backoffMillis = MIN_BACKOFF
        reopen()
    }

    /** Detach for good (the engine is stopping). */
    fun detach() = executor.execute {
        endpoint = null
        closeSocket()
    }

    /** Run [block] on the relay's thread: how GATT callbacks reach the state machine. */
    fun post(block: RelayClient.() -> Unit) = executor.execute { client.block() }

    private fun reopen() {
        closeSocket()
        val ep = endpoint ?: return
        val gen = ++generation
        val request = Request.Builder()
            .url(ep.relayUrl)
            .header("Authorization", "Bearer ${ep.secret}")
            .build()
        socket = http.newWebSocket(request, Listener(gen))
    }

    private fun closeSocket() {
        generation++
        socket?.close(NORMAL_CLOSURE, null)
        socket = null
        attached = false
        client.onEngineGone()
    }

    private inner class Listener(private val gen: Int) : WebSocketListener() {
        private fun current(block: () -> Unit) = executor.execute { if (gen == generation) block() }

        override fun onOpen(webSocket: WebSocket, response: Response) = current {
            attached = true
            backoffMillis = MIN_BACKOFF
            client.start()
            log("relay attached")
        }

        override fun onMessage(webSocket: WebSocket, bytes: ByteString) = current {
            try {
                client.onEngineMessage(bytes.toByteArray())
            } catch (e: RelayWire.WireException) {
                log("relay: ${e.message}; closing")
                webSocket.close(PROTOCOL_ERROR, e.message)
            }
        }

        override fun onMessage(webSocket: WebSocket, text: String) = current {
            webSocket.close(PROTOCOL_ERROR, "the relay speaks binary")
        }

        override fun onClosing(webSocket: WebSocket, code: Int, reason: String) = lost("closed ($code $reason)")

        override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) = lost("failed (${t.message})")

        private fun lost(why: String) = current {
            log("relay $why")
            socket = null
            attached = false
            client.onEngineGone()
            if (endpoint != null) {
                val delay = backoffMillis
                backoffMillis = (backoffMillis * 2).coerceAtMost(MAX_BACKOFF)
                val gen = ++generation
                executor.schedule({ if (gen == generation) reopen() }, delay, TimeUnit.MILLISECONDS)
            }
        }
    }

    companion object {
        private const val NORMAL_CLOSURE = 1000
        private const val PROTOCOL_ERROR = 1002
        const val MIN_BACKOFF = 500L
        const val MAX_BACKOFF = 30_000L
    }
}
