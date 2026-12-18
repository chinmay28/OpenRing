package io.github.chinmay28.openring

import android.content.Context
import android.util.Log
import androidx.core.content.edit
import androidx.health.connect.client.HealthConnectClient
import androidx.health.connect.client.permission.HealthPermission
import androidx.health.connect.client.records.StepsRecord
import androidx.health.connect.client.request.AggregateGroupByDurationRequest
import androidx.health.connect.client.time.TimeRangeFilter
import io.github.chinmay28.openring.core.EngineClient
import io.github.chinmay28.openring.core.PhoneSteps
import kotlinx.coroutines.runBlocking
import java.time.Duration
import java.time.Instant

/**
 * Glue for [PhoneSteps]: whether the owner shares the phone's step count,
 * Health Connect's permission and hourly totals, and the send to the engine.
 * Off until turned on in Settings; an install from before has no key: off.
 */
object HealthSteps {
    private const val TAG = "OpenRing"
    private const val PREFS = "openring"
    private const val ENABLED = "phone_steps"
    private const val LAST_READ = "phone_steps_read_ms"

    val PERMISSIONS: Set<String> = setOf(HealthPermission.getReadPermission(StepsRecord::class))

    fun available(context: Context): Boolean =
        HealthConnectClient.getSdkStatus(context) == HealthConnectClient.SDK_AVAILABLE

    fun enabled(context: Context): Boolean = prefs(context).getBoolean(ENABLED, false)

    /** What the page's bridge reports: `unavailable`, `off` or `on`. */
    fun state(context: Context): String = when {
        !available(context) -> "unavailable"
        enabled(context) -> "on"
        else -> "off"
    }

    /** Turn sharing on or off; off forgets where the last read ended. */
    fun setEnabled(context: Context, on: Boolean) = prefs(context).edit {
        putBoolean(ENABLED, on)
        if (!on) remove(LAST_READ)
    }

    fun granted(context: Context): Boolean = runBlocking {
        client(context).permissionController.getGrantedPermissions().containsAll(PERMISSIONS)
    }

    /**
     * Read the hours since the last read and send them. Blocking: call it off
     * the main thread. Does nothing when off or without Health Connect; a
     * revoked permission turns sharing off and forgets what was sent.
     * Health Connect may refuse a read from the background: then the next
     * time the app is open catches up.
     */
    fun push(context: Context, engine: EngineClient) {
        if (!enabled(context) || !available(context)) return
        try {
            if (!granted(context)) {
                setEnabled(context, false)
                engine.deletePhoneSteps()
                return
            }
            val window = PhoneSteps.window(System.currentTimeMillis(), lastRead(context))
            val slices = runBlocking {
                client(context).aggregateGroupByDuration(
                    AggregateGroupByDurationRequest(
                        metrics = setOf(StepsRecord.COUNT_TOTAL),
                        timeRangeFilter = TimeRangeFilter.between(
                            Instant.ofEpochMilli(window.fromMs),
                            Instant.ofEpochMilli(window.toMs),
                        ),
                        timeRangeSlicer = Duration.ofHours(1),
                    ),
                )
            }
            val hours = slices.map { it.startTime.toEpochMilli() to (it.result[StepsRecord.COUNT_TOTAL] ?: 0L) }
            engine.putPhoneSteps(PhoneSteps.body(hours)).orThrow()
            prefs(context).edit { putLong(LAST_READ, window.toMs) }
        } catch (e: Exception) {
            Log.w(TAG, "phone steps not read", e)
        }
    }

    /** Sharing turned off: forget it here and in the engine. Blocking. */
    fun stop(context: Context, engine: EngineClient) {
        setEnabled(context, false)
        runCatching { engine.deletePhoneSteps().orThrow() }
            .onFailure { Log.w(TAG, "phone steps not forgotten", it) }
    }

    private fun lastRead(context: Context): Long? =
        prefs(context).getLong(LAST_READ, -1).takeIf { it >= 0 }

    private fun client(context: Context) = HealthConnectClient.getOrCreate(context)

    private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
}
