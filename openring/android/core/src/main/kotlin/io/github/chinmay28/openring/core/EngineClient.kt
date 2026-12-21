package io.github.chinmay28.openring.core

import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URI

/**
 * The shell's own calls to the engine, with the bearer secret. Bodies come
 * back as text: `:app` reads them with Android's org.json, and :core stays
 * free of a JSON library.
 */
class EngineClient(private val endpoint: Endpoint) : SyncRunner.Engine {

    /** One answer: the status and the body. */
    data class Reply(val status: Int, val body: String) {
        val ok: Boolean get() = status in 200..299

        /** The engine's `{"error": "…"}` message, or the body. */
        val error: String get() = errorField.find(body)?.groupValues?.get(1)?.unescape() ?: body

        fun orThrow(): Reply = if (ok) this else throw IOException("engine answered $status: $error")
    }

    fun health(): Reply = request("GET", "/api/health")
    fun ring(): Reply = request("GET", "/api/ring")
    override fun syncStatus(): Reply = request("GET", "/api/ring/sync")

    /** 202 started, 409 already running. */
    override fun startSync(): Reply = request("POST", "/api/ring/sync")

    fun putRing(address: String, name: String? = null): Reply = request(
        "PUT",
        "/_engine/ring",
        "{\"address\":${json(address)},\"name\":${name?.let(::json) ?: "null"}}",
    )

    fun putKey(hex: String): Reply = request("PUT", "/_engine/key", "{\"key\":${json(hex)}}")

    fun deleteKey(): Reply = request("DELETE", "/_engine/key")

    /** Install a key on the factory-reset ring: 200, 400 no ring, 409 busy, 502 the ring refused. */
    fun pair(): Reply = request("POST", "/_engine/pair", readTimeoutMillis = 120_000)

    /**
     * Tell the configured ring to reset to factory settings, so that it can be
     * paired: 200 `{"authenticated": …}` (false when the engine has no key for
     * it, and a ring that still has one may not have listened), 400 no ring,
     * 409 busy, 502 it couldn't be reached. Only after the owner confirmed.
     */
    fun factoryReset(): Reply = request("POST", "/_engine/factory-reset", readTimeoutMillis = 60_000)

    /**
     * Set the ring up from what a HomeAPI holds (its address and name, its key
     * if one was copied), and keep copying there: 200 `{"key_restored": …}`,
     * 404 it holds no Open Ring setup, 502 it can't be reached.
     */
    fun restoreFromHomeApi(url: String, category: String? = null): Reply = request(
        "POST",
        "/_engine/restore",
        "{\"url\":${json(url)}" + (category?.let { ",\"category\":${json(it)}" } ?: "") + "}",
        readTimeoutMillis = 60_000,
    )

    /** The phone's hours of steps, a [PhoneSteps.body]: 204, 400 for an hour that isn't one. */
    fun putPhoneSteps(body: String): Reply = request("PUT", "/_engine/phone-steps", body)

    /** One kind of Health Connect's data for a span, a [HealthBody]: 204, 400 if wrong. */
    fun putHealth(body: String): Reply = request("PUT", "/_engine/health", body)

    /** Forget what Health Connect sent beyond steps (sharing turned off): 204. */
    fun deleteHealth(): Reply = request("DELETE", "/_engine/health")

    /** Forget the phone's steps (sharing turned off): 204. */
    fun deletePhoneSteps(): Reply = request("DELETE", "/_engine/phone-steps")

    /**
     * Add the records of an exported database to the engine's (the first
     * screen's restore; the page does the same from Settings). The file is
     * sent as it is read, never held whole: 200 `{"added": …, "events": …}`,
     * 400 it isn't an export, 409 the ring is busy. The engine answers once
     * it has merged it, which takes a while for years of records.
     */
    fun importData(export: InputStream): Reply = request(
        "POST",
        "/api/data/import",
        readTimeoutMillis = 600_000,
        upload = export,
    )

    private fun request(
        method: String,
        path: String,
        body: String? = null,
        readTimeoutMillis: Int = 30_000,
        upload: InputStream? = null,
    ): Reply {
        val conn = URI(endpoint.baseUrl + path).toURL().openConnection() as HttpURLConnection
        try {
            conn.requestMethod = method
            conn.connectTimeout = 5_000
            conn.readTimeout = readTimeoutMillis
            conn.setRequestProperty("Authorization", "Bearer ${endpoint.secret}")
            if (upload != null) {
                conn.doOutput = true
                conn.setRequestProperty("Content-Type", "application/octet-stream")
                // Chunked: the connection doesn't buffer a file it can't see the end of.
                conn.setChunkedStreamingMode(UPLOAD_CHUNK)
                conn.outputStream.use { upload.copyTo(it, UPLOAD_CHUNK) }
            } else if (body != null) {
                conn.doOutput = true
                conn.setRequestProperty("Content-Type", "application/json")
                conn.outputStream.use { it.write(body.toByteArray()) }
            }
            val status = conn.responseCode
            val stream = if (status >= 400) conn.errorStream else conn.inputStream
            return Reply(status, stream?.bufferedReader()?.use { it.readText() } ?: "")
        } finally {
            conn.disconnect()
        }
    }

    companion object {
        private const val UPLOAD_CHUNK = 64 * 1024

        private val errorField = Regex("\"error\"\\s*:\\s*\"((?:[^\"\\\\]|\\\\.)*)\"")

        private fun String.unescape() = replace("\\\"", "\"").replace("\\\\", "\\")

        fun json(s: String): String = buildString {
            append('"')
            for (c in s) {
                when {
                    c == '"' -> append("\\\"")
                    c == '\\' -> append("\\\\")
                    c < ' ' -> append("\\u%04x".format(c.code))
                    else -> append(c)
                }
            }
            append('"')
        }
    }
}
