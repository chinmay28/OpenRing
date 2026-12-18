package io.github.chinmay28.openring.core

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PagesTest {
    private val engine = Endpoint(41234, "s".repeat(64))

    @Test
    fun theEnginesOwnPagesStay() {
        assertTrue(Pages.isEngine("http://127.0.0.1:41234/", engine))
        assertTrue(Pages.isEngine("http://127.0.0.1:41234/night/1764630000?x=1#y", engine))
        assertTrue(Pages.isEngine("HTTP://127.0.0.1:41234/trends", engine))
    }

    @Test
    fun anythingElseIsNotTheEngine() {
        for (url in listOf(
            "http://127.0.0.1:41235/",          // another engine, or another app's port
            "http://localhost:41234/",           // another host name: another origin
            "https://127.0.0.1:41234/",
            "http://127.0.0.1/",
            "https://github.com/chinmay28/oura",
            "file:///data/data/x",
            "javascript:alert(1)",
            "about:blank",
            "not a url",
            "",
            null,
        )) {
            assertFalse(url.toString(), Pages.isEngine(url, engine))
        }
    }

    @Test
    fun onlyWebLinksGoToTheBrowser() {
        assertTrue(Pages.opensInBrowser("https://github.com/Th0rgal/open_oura"))
        assertTrue(Pages.opensInBrowser("http://example.org/"))
        assertFalse(Pages.opensInBrowser("intent://scan/#Intent;scheme=x;end"))
        assertFalse(Pages.opensInBrowser("file:///sdcard/x"))
        assertFalse(Pages.opensInBrowser("javascript:alert(1)"))
        assertFalse(Pages.opensInBrowser(null))
    }
}
