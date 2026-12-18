package io.github.chinmay28.openring.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The launcher contract, as `engine/src/launcher.rs` defines it. */
class EngineTest {
    @Test
    fun theCommandLineCarriesNoSecret() {
        val cmd = EngineCommand("/lib/libopenring_engine.so", "/data/engine", "Europe/Paris", "/cache")
        assertEquals(
            listOf("/lib/libopenring_engine.so", "--data", "/data/engine", "--host", "127.0.0.1", "--port", "0", "--tz", "Europe/Paris"),
            cmd.argv(),
        )
        assertEquals(
            mapOf("OPENRING_ENGINE_SECRET" to "s3cret", "TMPDIR" to "/cache", "SQLITE_TMPDIR" to "/cache"),
            cmd.environment("s3cret"),
        )
        assertEquals("ab".repeat(32), cmd.environment("s3cret", "ab".repeat(32))["OPENRING_ENGINE_SEAL"])
        assertFalse(EngineCommand("b", "d", "").argv().contains("--tz"))
    }

    @Test
    fun theReadyLineIsParsed() {
        assertEquals(
            Ready(41234, 1, "v2026.12.214"),
            Ready.parse("""OPENRING_ENGINE_READY {"port":41234,"api":1,"version":"v2026.12.214"}"""),
        )
        assertEquals(Ready(80, 2, ""), Ready.parse("""OPENRING_ENGINE_READY {"api":2,"port":80}"""))
    }

    @Test
    fun otherLinesAreNotReady() {
        for (line in listOf(
            "",
            "listening",
            """{"port":1,"api":1}""",
            """OPENRING_ENGINE_READY {"api":1}""",
            """OPENRING_ENGINE_READY {"port":0,"api":1}""",
            """OPENRING_ENGINE_READY {"port":70000,"api":1}""",
            """COUNTROSTER_ENGINE_READY {"port":1,"api":1}""",
        )) {
            assertNull(line, Ready.parse(line))
        }
    }

    @Test
    fun theEndpointNeverPrintsItsSecret() {
        val ep = Endpoint(1234, "topsecret")
        assertEquals("http://127.0.0.1:1234", ep.baseUrl)
        assertEquals("ws://127.0.0.1:1234/_engine/link", ep.relayUrl)
        assertTrue(ep.cookie.startsWith("openring_session=topsecret;"))
        assertFalse(ep.toString().contains("topsecret"))
    }

    @Test
    fun secretsAreLongAndFresh() {
        val a = Endpoint.newSecret()
        assertEquals(64, a.length)
        assertTrue(a.all { it in '0'..'9' || it in 'a'..'f' })
        assertNotEquals(a, Endpoint.newSecret())
    }
}
