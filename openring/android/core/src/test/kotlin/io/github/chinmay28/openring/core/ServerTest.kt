package io.github.chinmay28.openring.core

import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ServerTest {
    @Test
    fun addressesAsTyped() {
        assertEquals(Origin("http", "nas.local", 8788), Origin.parse("nas.local"))
        assertEquals(Origin("http", "nas.local", 9000), Origin.parse(" nas.local:9000/ "))
        assertEquals(Origin("http", "192.168.1.20", 8788), Origin.parse("192.168.1.20"))
        assertEquals(Origin("https", "ring.example.org", 443), Origin.parse("https://Ring.Example.org"))
        assertEquals(Origin("http", "box", 80), Origin.parse("http://box"))
        assertEquals(Origin("http", "fd00::5", 8788), Origin.parse("[fd00::5]"))
        assertEquals("http://[fd00::5]:8788", Origin.parse("[fd00::5]")!!.base)
        for (bad in listOf("", "  ", "ftp://box", "http://me:pw@box", "box/path", "box?x=1", "box#y", "two words")) {
            assertNull(bad, Origin.parse(bad))
        }
    }

    @Test
    fun theTokenIsEncodedIntoTheLogin() {
        assertEquals("http://box:8788/_login?token=a%2Bb%26c", Origin.parse("box")!!.loginUrl("a+b&c"))
    }

    @Test
    fun onlyTheServersOwnPagesAreOnIt() {
        val o = Origin.parse("box:9000")!!
        assertTrue(o.contains("http://box:9000/night/1"))
        assertTrue(o.contains("HTTP://BOX:9000/"))
        assertFalse(o.contains("http://box:9001/"))
        assertFalse(o.contains("https://box:9000/"))
        assertFalse(o.contains("http://evil.example/?box:9000"))
        assertFalse(o.contains(null))
    }

    @Test
    fun theCheckTellsATokenFromAnUnreachableServer() {
        val server = MockWebServer().apply { start() }
        try {
            val o = Origin("http", server.hostName.lowercase(), server.port)
            server.enqueue(MockResponse().setResponseCode(303).setHeader("Location", "/"))
            assertEquals(ServerCheck.Result.Connected, ServerCheck.check(o, "tok"))
            assertEquals("/_login?token=tok", server.takeRequest().path)
            server.enqueue(MockResponse().setResponseCode(401))
            assertEquals(ServerCheck.Result.WrongToken, ServerCheck.check(o, "nope"))
            server.enqueue(MockResponse().setResponseCode(200))
            val other = ServerCheck.check(o, "tok")
            assertTrue(other is ServerCheck.Result.Unreachable && "200" in other.reason)
        } finally {
            server.shutdown()
        }
        val gone = ServerCheck.check(Origin("http", "127.0.0.1", 1), "tok", timeoutMillis = 1000)
        assertTrue(gone is ServerCheck.Result.Unreachable)
    }

    @Test
    fun theModeAndWhatSwitchingDoes() {
        val none = AppMode.Saved()
        assertEquals(AppMode.Phone, none.mode)
        assertEquals(AppMode.Switch.AskForServer, none.switch)

        val saved = AppMode.Saved(onServer = false, address = "box", token = "t")
        assertEquals(AppMode.Phone, saved.mode)
        assertEquals("a saved server is one tap away", AppMode.Switch.ToServer, saved.switch)

        val on = saved.copy(onServer = true)
        assertEquals(AppMode.Server(Origin("http", "box", 8788), "t"), on.mode)
        assertEquals(AppMode.Switch.ToPhone, on.switch)

        // A broken saved server never strands the app off the phone.
        val broken = AppMode.Saved(onServer = true, address = "box/path", token = "t")
        assertEquals(AppMode.Phone, broken.mode)
        assertEquals(AppMode.Phone, AppMode.Saved(onServer = true, address = "box", token = " ").mode)
    }
}
