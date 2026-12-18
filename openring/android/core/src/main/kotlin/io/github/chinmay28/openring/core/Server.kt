package io.github.chinmay28.openring.core

import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.net.URLEncoder

/** Where a server is: scheme, host and port, nothing else. */
data class Origin(val scheme: String, val host: String, val port: Int) {
    /** `http://host:port`, IPv6 hosts bracketed. */
    val base: String
        get() = "$scheme://${if (':' in host) "[$host]" else host}:$port"

    /** The server's way in: sets the page's cookie, then its pages. */
    fun loginUrl(token: String): String = "$base/_login?token=${URLEncoder.encode(token, "UTF-8")}"

    /** Whether [url] is on this origin (the WebView keeps only those). */
    fun contains(url: String?): Boolean = ofUrl(url) == this

    companion object {
        /** `openring serve`'s port, assumed when an address names none. */
        const val DEFAULT_PORT = 8788

        /**
         * What the owner typed: `host`, `host:port`, `http(s)://host[:port]`,
         * with an optional trailing slash. A bare host means http on
         * [DEFAULT_PORT]; a scheme with no port, that scheme's own. Paths,
         * queries and passwords are refused: the token is asked for apart.
         */
        fun parse(text: String): Origin? {
            val t = text.trim().removeSuffix("/")
            if (t.isEmpty() || t.any { it.isWhitespace() }) return null
            val hasScheme = "://" in t
            val uri = runCatching { URI(if (hasScheme) t else "http://$t") }.getOrNull() ?: return null
            if (uri.rawUserInfo != null || uri.rawQuery != null || uri.rawFragment != null) return null
            if (!uri.rawPath.isNullOrEmpty()) return null
            val origin = ofUri(uri) ?: return null
            return if (uri.port == -1 && !hasScheme) origin.copy(port = DEFAULT_PORT) else origin
        }

        /** The origin of any URL, or null. */
        fun ofUrl(url: String?): Origin? = url?.let { runCatching { URI(it) }.getOrNull() }?.let(::ofUri)

        private fun ofUri(uri: URI): Origin? {
            val scheme = uri.scheme?.lowercase() ?: return null
            if (scheme != "http" && scheme != "https") return null
            val host = uri.host?.lowercase()?.removeSurrounding("[", "]")?.takeIf { it.isNotEmpty() } ?: return null
            val port = if (uri.port != -1) uri.port else if (scheme == "https") 443 else 80
            return Origin(scheme, host, port)
        }
    }
}

/** Does an address and token reach an Open Ring server that accepts the token? */
object ServerCheck {
    sealed interface Result {
        data object Connected : Result
        data object WrongToken : Result
        data class Unreachable(val reason: String) : Result
    }

    fun check(origin: Origin, token: String, timeoutMillis: Int = 8_000): Result = try {
        val conn = URI(origin.loginUrl(token)).toURL().openConnection() as HttpURLConnection
        conn.instanceFollowRedirects = false
        conn.connectTimeout = timeoutMillis
        conn.readTimeout = timeoutMillis
        try {
            when (val code = conn.responseCode) {
                // `/_login` accepts the token with a redirect into the pages.
                303 -> Result.Connected
                401 -> Result.WrongToken
                else -> Result.Unreachable("answered $code: is it an Open Ring server?")
            }
        } finally {
            conn.disconnect()
        }
    } catch (e: IOException) {
        Result.Unreachable(e.message ?: e.javaClass.simpleName)
    }
}

/**
 * Where the app runs: the engine on this phone, or a server's pages (the
 * phone a thin client). Switching moves no data: the phone's engine data
 * stays where it is, and the server address is remembered for next time.
 */
sealed interface AppMode {
    data object Phone : AppMode
    data class Server(val origin: Origin, val token: String) : AppMode

    /** What is saved (the app's preferences). */
    data class Saved(val onServer: Boolean = false, val address: String? = null, val token: String? = null) {
        /** The saved server, if it is a usable one. */
        val server: Server?
            get() {
                val origin = address?.let(Origin::parse) ?: return null
                val t = token?.takeIf { it.isNotBlank() } ?: return null
                return Server(origin, t)
            }

        /** The mode to run in. A server that can't be used means the phone. */
        val mode: AppMode get() = if (onServer) server ?: Phone else Phone

        /** What "switch" does from here. */
        val switch: Switch
            get() = when {
                mode is Server -> Switch.ToPhone
                server != null -> Switch.ToServer
                else -> Switch.AskForServer
            }
    }

    enum class Switch { ToPhone, ToServer, AskForServer }
}
