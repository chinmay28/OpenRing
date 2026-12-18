package io.github.chinmay28.openring.core

import java.net.URI

/**
 * What the WebView shows: the engine's own pages and nothing else. A link
 * anywhere else opens in the browser, and the native bridge answers only a
 * page the engine served, so nothing loaded from elsewhere can reach it.
 */
object Pages {
    /** Whether [url] is one of [engine]'s pages: same scheme, host and port. */
    fun isEngine(url: String?, engine: Endpoint): Boolean {
        val u = parse(url) ?: return false
        val e = parse(engine.baseUrl) ?: return false
        return u.scheme.equals(e.scheme, ignoreCase = true) &&
            u.host.equals(e.host, ignoreCase = true) &&
            port(u) == port(e)
    }

    /** Whether a link to [url] should leave the app for the browser (only web links do; others are dropped). */
    fun opensInBrowser(url: String?): Boolean {
        val scheme = parse(url)?.scheme?.lowercase() ?: return false
        return scheme == "https" || scheme == "http"
    }

    private fun parse(url: String?): URI? =
        url?.let { runCatching { URI(it) }.getOrNull() }?.takeIf { it.scheme != null && it.host != null }

    private fun port(u: URI): Int = when {
        u.port != -1 -> u.port
        u.scheme.equals("https", ignoreCase = true) -> 443
        else -> 80
    }
}
