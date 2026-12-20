package io.github.chinmay28.openring.core

import java.security.SecureRandom

/**
 * How to launch the engine: the Kotlin half of the launcher contract in
 * `openring/engine/src/launcher.rs`. Keep the two in step.
 */
data class EngineCommand(
    /** The engine executable (libopenring_engine.so in nativeLibraryDir). */
    val binary: String,
    /** The database, ring.json and ring.key. */
    val dataDir: String,
    /** IANA zone id; bionic's localtime honours TZ, and the ring is told its offset. */
    val timezone: String,
    /** Scratch space (the app's cache dir) for SQLite's temporary files. */
    val tmpDir: String? = null,
) {
    fun argv(): List<String> = buildList {
        add(binary)
        add("--data"); add(dataDir)
        add("--host"); add("127.0.0.1")
        add("--port"); add("0")
        if (timezone.isNotBlank()) {
            add("--tz"); add(timezone)
        }
    }

    /**
     * The secret, and the [Seal] for the ring's key when there is one, travel
     * in the environment, never on the command line.
     */
    fun environment(secret: String, seal: String? = null): Map<String, String> = buildMap {
        put(SECRET_ENV, secret)
        seal?.let { put(SEAL_ENV, it) }
        tmpDir?.let {
            put("TMPDIR", it)
            put("SQLITE_TMPDIR", it)
        }
    }

    companion object {
        const val SECRET_ENV = "OPENRING_ENGINE_SECRET"
        const val SEAL_ENV = "OPENRING_ENGINE_SEAL"
        const val BINARY_NAME = "libopenring_engine.so"
    }
}

/** The engine's one stdout line saying it listens: `OPENRING_ENGINE_READY {"port":…,"api":…,"version":"…"}`. */
data class Ready(val port: Int, val api: Int, val version: String) {
    companion object {
        const val PREFIX = "OPENRING_ENGINE_READY "

        /** The engine API this shell is built against (`version::API_LEVEL`): change both together. */
        const val API_LEVEL = 12
        private val port = Regex("\"port\"\\s*:\\s*(\\d{1,5})")
        private val api = Regex("\"api\"\\s*:\\s*(\\d+)")
        private val version = Regex("\"version\"\\s*:\\s*\"([^\"\\\\]*)\"")

        /** The ready line's contents, or null for any other line. */
        fun parse(line: String): Ready? {
            if (!line.startsWith(PREFIX)) return null
            val p = port.find(line)?.groupValues?.get(1)?.toIntOrNull()?.takeIf { it in 1..65535 } ?: return null
            val a = api.find(line)?.groupValues?.get(1)?.toIntOrNull() ?: return null
            return Ready(p, a, version.find(line)?.groupValues?.get(1) ?: "")
        }
    }
}

/** A running engine: where it listens and the secret it admits. */
data class Endpoint(val port: Int, val secret: String, val version: String = "") {
    val baseUrl: String get() = "http://127.0.0.1:$port"
    val relayUrl: String get() = "ws://127.0.0.1:$port/_engine/link"

    /** The cookie a WebView carries: the engine's gate admits it to its pages and /api, never /_engine. */
    val cookie: String get() = "$SESSION_COOKIE=$secret; Path=/; HttpOnly; SameSite=Strict"

    override fun toString() = "Endpoint($baseUrl)" // never log the secret

    companion object {
        const val SESSION_COOKIE = "openring_session"

        /** A per-launch secret: 64 hex digits (the gate wants at least 32). */
        fun newSecret(): String {
            val buf = ByteArray(32)
            SecureRandom().nextBytes(buf)
            return buf.hex()
        }
    }
}
