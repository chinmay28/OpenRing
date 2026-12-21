package io.github.chinmay28.openring.core

import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * The real engine (built for this host by `cargo build` in ../engine), driven
 * through the real [EngineProcess], [EngineClient] and [RelayLink], with a
 * fake GATT playing the same scripted Gen 3 ring as the engine's own tests
 * (`engine/src/fake.rs`'s `gen3_ring`). Skipped when there is no engine.
 */
class RealEngineTest {
    private val binary = File(System.getProperty("openring.engineBinary") ?: "")
    private val dataDir = Files.createTempDirectory("openring-engine").toFile()
    private val secondDir = Files.createTempDirectory("openring-engine-2").toFile()
    private var second: EngineProcess? = null
    private val executor = Executors.newSingleThreadScheduledExecutor()
    private val http = OkHttpClient()
    private var engine: EngineProcess? = null

    /** A ring that answers each write with canned notifications. */
    private class ScriptedGatt(private val script: Map<String, List<String>>) : RelayClient.Gatt {
        lateinit var link: RelayLink
        val connects = mutableListOf<String>()

        override fun connect(address: String) {
            connects += address
            link.post { onRingReady(address) }
        }

        override fun disconnect() = link.post { onRingLost() }

        override fun write(data: ByteArray) {
            val frames = script[data.hex()].orEmpty()
            link.post {
                onWriteDone(0)
                frames.forEach { onNotification(it.unhex()) }
            }
        }
    }

    @After
    fun tearDown() {
        engine?.stop()
        second?.stop()
        secondDir.deleteRecursively()
        executor.shutdownNow()
        http.dispatcher.executorService.shutdown()
        dataDir.deleteRecursively()
    }

    /** `openring serve` takes the app with the same `/_login` as the phone's engine. */
    @Test
    fun theServerCheckSpeaksTheEnginesLogin() {
        assumeTrue("no host engine at $binary (cargo build in ../engine)", binary.canExecute())
        val secret = Endpoint.newSecret()
        val cmd = EngineCommand(binary.path, dataDir.path, "UTC")
        val proc = EngineProcess.start(cmd.argv(), cmd.environment(secret)).also { engine = it }
        val origin = Origin("http", "127.0.0.1", proc.ready.port)
        assertEquals(ServerCheck.Result.Connected, ServerCheck.check(origin, secret))
        assertEquals(ServerCheck.Result.WrongToken, ServerCheck.check(origin, "not-the-token"))
    }

    @Test
    fun theShellRelaysASync() {
        assumeTrue("no host engine at $binary (cargo build in ../engine)", binary.canExecute())
        val secret = Endpoint.newSecret()
        val cmd = EngineCommand(binary.path, dataDir.path, "UTC")
        val proc = EngineProcess.start(cmd.argv(), cmd.environment(secret)).also { engine = it }
        assertEquals(Ready.API_LEVEL, proc.ready.api)
        val endpoint = Endpoint(proc.ready.port, secret, proc.ready.version)
        val client = EngineClient(endpoint)

        client.putRing("AA:BB:CC:DD:EE:FF").orThrow()
        client.putKey(KEY_HEX).orThrow()

        val gatt = ScriptedGatt(GEN3_RING)
        val link = RelayLink(gatt, http, executor).also { gatt.link = it }
        link.attach(endpoint)
        waitFor("the relay to attach") { link.attached }

        assertEquals(202, client.startSync().status)
        var status = ""
        waitFor("the sync to finish", seconds = 60) {
            status = client.syncStatus().orThrow().body
            !status.contains("\"running\"")
        }
        assertTrue(status, status.contains("\"state\":\"succeeded\""))
        assertTrue(status, status.contains("\"inserted\":2"))

        val ring = client.ring().orThrow().body
        assertTrue(ring, ring.contains("\"serial\":\"RNGTEST1\""))
        assertTrue(ring, ring.contains("\"percent\":72"))
        assertEquals(listOf("AA:BB:CC:DD:EE:FF"), gatt.connects)

        link.detach()

        // What it synced, exported, comes back in a new install, before any
        // ring is set up there (the first screen's restore).
        val exported = http.newCall(
            Request.Builder().url(endpoint.baseUrl + "/api/data/export")
                .header("Authorization", "Bearer $secret").post(ByteArray(0).toRequestBody()).build(),
        ).execute().use { it.body!!.string() }
        val name = Regex("\"name\":\"([^\"]+)\"").find(exported)!!.groupValues[1]
        val export = File(File(dataDir, Exports.DIR), name)
        assertTrue(name, Exports.isName(name) && export.isFile)

        val cmd2 = EngineCommand(binary.path, secondDir.path, "UTC")
        val proc2 = EngineProcess.start(cmd2.argv(), cmd2.environment(secret)).also { second = it }
        val fresh = EngineClient(Endpoint(proc2.ready.port, secret, proc2.ready.version))
        val refused = fresh.importData("not a database".byteInputStream())
        assertEquals(400, refused.status)
        assertTrue(refused.error, refused.error.startsWith("that file isn't an Open Ring database export"))
        assertEquals("""{"added":2,"events":2}""", export.inputStream().use { fresh.importData(it) }.orThrow().body)
        assertEquals("""{"added":0,"events":2}""", export.inputStream().use { fresh.importData(it) }.orThrow().body)
        val restored = fresh.ring().orThrow().body
        assertTrue(restored, restored.contains("\"serial\":\"RNGTEST1\""))
        assertTrue(restored, restored.contains("\"configured\":false"))
    }

    private fun waitFor(what: String, seconds: Long = 10, check: () -> Boolean) {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(seconds)
        while (!check()) {
            if (System.nanoTime() > deadline) throw AssertionError("timed out waiting for $what")
            Thread.sleep(50)
        }
    }

    companion object {
        /** engine/src/fake.rs's KEY_HEX and gen3_ring(): keep them the same. */
        const val KEY_HEX = "4431967d8bacc2659743142b68391d9a"
        val GEN3_RING = mapOf(
            "2f012b" to listOf("2f102c0e2d6a0a08c99b4365f458e6e97382"),
            "2f112da38a8772d3acb6db5c2b516dd56987c8" to listOf("2f022e00"),
            "1803080010" to listOf("190900524e475445535431"),
            "0803000000" to listOf("091202000003040301000105000cffeeddccbbaa"),
            "0c00" to listOf("0d03480000"),
            "280100" to listOf("290100"),
            "2f0c410000000000000000000010" to listOf("2f09430600aa430364bbcc2f0a42010000000000000000"),
            "2f0c4100c8000000000000000010" to listOf("2f0a430700aa4304c801bbcc2f0a42010000000000000000"),
            "2f0c41002c010000000000000010" to listOf("2f0a42000000000000000000"),
        )
    }
}
