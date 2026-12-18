package io.github.chinmay28.openring.core

import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException

class EngineClientTest {
    private val server = MockWebServer().apply { start() }
    private val client = EngineClient(Endpoint(server.port, "the-secret"))

    @After
    fun stop() = server.shutdown()

    @Test
    fun everyCallCarriesTheBearerSecret() {
        server.enqueue(MockResponse().setResponseCode(204))
        assertTrue(client.putKey("00ff").ok)
        val req = server.takeRequest()
        assertEquals("PUT", req.method)
        assertEquals("/_engine/key", req.path)
        assertEquals("Bearer the-secret", req.getHeader("Authorization"))
        assertEquals("""{"key":"00ff"}""", req.body.readUtf8())
    }

    @Test
    fun errorsCarryTheEnginesMessage() {
        server.enqueue(MockResponse().setResponseCode(409).setBody("""{"error":"a \"sync\" is running"}"""))
        val reply = client.startSync()
        assertFalse(reply.ok)
        assertEquals("a \"sync\" is running", reply.error)
        val e = assertThrows(IOException::class.java) { reply.orThrow() }
        assertEquals("engine answered 409: a \"sync\" is running", e.message)
    }

    @Test
    fun stringsAreEscaped() {
        assertEquals("\"a\\\"b\\\\c\\u000a\"", EngineClient.json("a\"b\\c\n"))
    }
}
