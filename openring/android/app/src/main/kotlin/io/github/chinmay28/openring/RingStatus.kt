package io.github.chinmay28.openring

import org.json.JSONObject

/** What `/api/ring` says, as the ring screen shows it. */
data class RingStatus(
    val configured: Boolean,
    val hasKey: Boolean,
    val address: String?,
    val serial: String?,
    val firmware: String?,
    val batteryPercent: Int?,
    /** The ring's own record of the last sync, seconds since the epoch. */
    val lastSyncUnix: Long?,
    val events: Int,
    val sync: Sync,
) {
    /** Ready to sync: a ring and its key. Otherwise the first screen. */
    val isSetUp: Boolean get() = configured && hasKey

    data class Sync(
        /** idle, running, succeeded or failed. */
        val state: String,
        /** While running: connecting, authenticating, preparing, draining, finishing. */
        val phase: String?,
        val eventsSynced: Int?,
        val error: String?,
        val lastInserted: Int?,
    ) {
        val running: Boolean get() = state == "running"

        companion object {
            fun parse(o: JSONObject): Sync {
                val progress = o.optJSONObject("progress")
                return Sync(
                    state = o.optString("state", "idle"),
                    phase = progress?.optStringOrNull("phase"),
                    eventsSynced = progress?.optIntOrNull("events_synced"),
                    error = o.optStringOrNull("error"),
                    lastInserted = o.optJSONObject("last_success")?.optJSONObject("report")?.optIntOrNull("inserted"),
                )
            }
        }
    }

    companion object {
        fun parse(body: String): RingStatus {
            val o = JSONObject(body)
            val device = o.optJSONObject("device")
            return RingStatus(
                configured = o.optBoolean("configured"),
                hasKey = o.optBoolean("has_key"),
                address = o.optStringOrNull("address"),
                serial = device?.optStringOrNull("serial"),
                firmware = device?.optStringOrNull("firmware"),
                batteryPercent = o.optJSONObject("battery")?.optIntOrNull("percent"),
                lastSyncUnix = device?.optLongOrNull("last_sync_unix")?.takeIf { it > 0 },
                events = o.optJSONObject("events")?.optInt("total") ?: 0,
                sync = o.optJSONObject("sync")?.let(Sync::parse) ?: Sync("idle", null, null, null, null),
            )
        }
    }
}

private fun JSONObject.optStringOrNull(k: String): String? = if (has(k) && !isNull(k)) getString(k) else null
private fun JSONObject.optIntOrNull(k: String): Int? = if (has(k) && !isNull(k)) getInt(k) else null
private fun JSONObject.optLongOrNull(k: String): Long? = if (has(k) && !isNull(k)) getLong(k) else null
