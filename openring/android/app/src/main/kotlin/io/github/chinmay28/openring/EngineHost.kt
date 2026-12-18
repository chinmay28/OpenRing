package io.github.chinmay28.openring

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.util.Log
import io.github.chinmay28.openring.core.Endpoint
import io.github.chinmay28.openring.core.EngineClient
import io.github.chinmay28.openring.core.EngineCommand
import io.github.chinmay28.openring.core.EngineProcess
import io.github.chinmay28.openring.core.RelayLink
import okhttp3.OkHttpClient
import java.io.File
import java.util.TimeZone
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * Owns the engine process and the relay for the app's lifetime: starts the
 * engine on first use, restarts it when it died or the timezone changed, and
 * keeps the relay ([RelayLink] over [RingGatt]) attached to whichever engine
 * is current.
 *
 * Every start/stop runs on one background thread, so there is never more
 * than one engine and callers never block the main thread on it.
 */
class EngineHost private constructor(private val app: Context) {

    private val worker = Executors.newSingleThreadExecutor { r -> Thread(r, "engine-host") }
    private val main = Handler(Looper.getMainLooper())

    /** The relay's one thread: the state machine, the socket and every GATT callback. */
    private val relayThread = Executors.newSingleThreadScheduledExecutor { r -> Thread(r, "ring-relay") }
    private val gatt = RingGatt(app)
    val relay = RelayLink(gatt, OkHttpClient(), relayThread) { Log.i(TAG, it) }.also { gatt.relay = it }

    // Only touched on the worker thread.
    private var process: EngineProcess? = null
    private var endpoint: Endpoint? = null

    /** Make sure an engine runs; [onReady] / [onError] run on the main thread. */
    fun whenReady(onReady: (Endpoint) -> Unit, onError: (Throwable) -> Unit) {
        worker.execute {
            try {
                val ep = ensureRunning()
                main.post { onReady(ep) }
            } catch (t: Throwable) {
                Log.e(TAG, "engine failed to start", t)
                main.post { onError(t) }
            }
        }
    }

    /** Blocking, for background threads: a running engine. */
    fun awaitReady(timeoutSeconds: Long = 30): Endpoint =
        worker.submit<Endpoint> { ensureRunning() }.get(timeoutSeconds, TimeUnit.SECONDS)

    /** Blocking client for background threads. */
    fun client(): EngineClient = EngineClient(awaitReady())

    /** Blocking: wait until the relay is attached to the engine, so a sync has a ring to reach. */
    fun awaitRelay(timeoutMillis: Long = 10_000): Boolean {
        val deadline = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(timeoutMillis)
        while (!relay.attached) {
            if (System.nanoTime() > deadline) return false
            Thread.sleep(50)
        }
        return true
    }

    /** Replace a running engine (after a timezone change: its zone is fixed at launch). */
    fun restart() {
        worker.execute {
            if (process == null) return@execute
            stopLocked()
            runCatching { ensureRunning() }.onFailure { Log.e(TAG, "engine restart failed", it) }
        }
    }

    /** Stop the engine, if one runs (the app moved to a server); the next use starts one again. */
    fun stop() {
        worker.execute { stopLocked() }
    }

    private fun ensureRunning(): Endpoint {
        val current = endpoint
        if (current != null && process?.isAlive == true) return current
        stopLocked()

        val dataDir = File(app.filesDir, ENGINE_DIR).apply { mkdirs() }
        val command = EngineCommand(
            binary = File(app.applicationInfo.nativeLibraryDir, EngineCommand.BINARY_NAME).path,
            dataDir = dataDir.path,
            timezone = TimeZone.getDefault().id,
            tmpDir = app.cacheDir.path,
        )
        val secret = Endpoint.newSecret()
        // The ring's key is sealed with this; without a usable Keystore it stays
        // a private file, as before.
        val seal = runCatching { KeystoreSeal.obtain(app) }
            .onFailure { Log.w(TAG, "no seal for the ring's key", it) }
            .getOrNull()
        val started = EngineProcess.start(command.argv(), command.environment(secret, seal), workingDir = dataDir) { line ->
            Log.i(ENGINE_TAG, line)
        }
        val ep = Endpoint(started.ready.port, secret, started.ready.version)
        process = started
        endpoint = ep
        relay.attach(ep)
        Log.i(TAG, "engine up at $ep")
        return ep
    }

    private fun stopLocked() {
        if (process != null) relay.detach()
        process?.stop()
        process = null
        endpoint = null
    }

    companion object {
        private const val TAG = "OpenRing"
        private const val ENGINE_TAG = "OpenRingEngine"

        /** The engine's data: the database, ring.json and the ring's key (sealed). */
        const val ENGINE_DIR = "engine"

        @Volatile
        private var instance: EngineHost? = null

        fun get(context: Context): EngineHost =
            instance ?: synchronized(this) {
                instance ?: EngineHost(context.applicationContext).also { instance = it }
            }
    }
}
