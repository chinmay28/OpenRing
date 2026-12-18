package io.github.chinmay28.openring

import android.content.Context
import android.util.Log
import androidx.core.content.edit
import androidx.health.connect.client.HealthConnectClient
import androidx.health.connect.client.aggregate.AggregateMetric
import androidx.health.connect.client.permission.HealthPermission
import androidx.health.connect.client.records.ActiveCaloriesBurnedRecord
import androidx.health.connect.client.records.DistanceRecord
import androidx.health.connect.client.records.ExerciseSessionRecord
import androidx.health.connect.client.records.Record
import androidx.health.connect.client.records.StepsRecord
import androidx.health.connect.client.records.Vo2MaxRecord
import androidx.health.connect.client.records.WeightRecord
import androidx.health.connect.client.request.AggregateGroupByDurationRequest
import androidx.health.connect.client.request.ReadRecordsRequest
import androidx.health.connect.client.time.TimeRangeFilter
import io.github.chinmay28.openring.core.EngineClient
import io.github.chinmay28.openring.core.HealthBody
import io.github.chinmay28.openring.core.PhoneSteps
import kotlinx.coroutines.runBlocking
import java.time.Duration
import java.time.Instant
import kotlin.reflect.KClass

/**
 * Glue for Health Connect: whether the owner shares it, which kinds of data
 * it allows, and the reads sent to the engine ([PhoneSteps] for steps,
 * [HealthBody] for the rest). Off until turned on in Settings; an install
 * from before has no key: off. One that shared only steps keeps sharing
 * them, and is offered the rest in Settings: nothing is asked on update.
 */
object HealthSteps {
    private const val TAG = "OpenRing"
    private const val PREFS = "openring"
    private const val ENABLED = "phone_steps"
    private const val LAST_READ = "phone_steps_read_ms"

    /** One kind of data: the page's name for it, its record, where its last read ended. */
    enum class Kind(val key: String, val record: KClass<out Record>) {
        STEPS("steps", StepsRecord::class),
        WORKOUTS("workouts", ExerciseSessionRecord::class),
        WEIGHT("weight", WeightRecord::class),
        DISTANCE("distance", DistanceRecord::class),
        CALORIES("calories", ActiveCaloriesBurnedRecord::class),
        VO2MAX("vo2max", Vo2MaxRecord::class);

        val permission: String get() = HealthPermission.getReadPermission(record)
        val lastRead: String get() = if (this == STEPS) LAST_READ else "health_${key}_read_ms"
    }

    /** Everything Open Ring may ask for. */
    val PERMISSIONS: Set<String> = Kind.entries.map { it.permission }.toSet()

    fun available(context: Context): Boolean =
        HealthConnectClient.getSdkStatus(context) == HealthConnectClient.SDK_AVAILABLE

    fun enabled(context: Context): Boolean = prefs(context).getBoolean(ENABLED, false)

    /** What the page's bridge reports: `unavailable`, `off` or `on`. */
    fun state(context: Context): String = when {
        !available(context) -> "unavailable"
        enabled(context) -> "on"
        else -> "off"
    }

    /** Turn sharing on or off; off forgets where every read ended. */
    fun setEnabled(context: Context, on: Boolean) = prefs(context).edit {
        putBoolean(ENABLED, on)
        if (!on) Kind.entries.forEach { remove(it.lastRead) }
    }

    /** The kinds Health Connect allows now. Blocking. */
    fun allowed(context: Context): Set<Kind> {
        if (!available(context)) return emptySet()
        val granted = runBlocking { client(context).permissionController.getGrantedPermissions() }
        return Kind.entries.filter { it.permission in granted }.toSet()
    }

    /** `{"steps":true,"workouts":false,…}` for the page. Blocking. */
    fun accessJson(context: Context): String {
        val allowed = runCatching { allowed(context) }.getOrDefault(emptySet())
        return Kind.entries.joinToString(",", "{", "}") { "\"${it.key}\":${it in allowed}" }
    }

    /**
     * Read what's new of every allowed kind and send it. Blocking: call it
     * off the main thread. Does nothing when off or without Health Connect;
     * nothing allowed any more turns sharing off and forgets what was sent.
     * Health Connect may refuse a read from the background: then the next
     * time the app is open catches up. One kind failing doesn't stop the rest.
     */
    fun push(context: Context, engine: EngineClient) {
        if (!enabled(context) || !available(context)) return
        val allowed = try {
            allowed(context)
        } catch (e: Exception) {
            Log.w(TAG, "Health Connect permissions not read", e)
            return
        }
        if (allowed.isEmpty()) {
            stop(context, engine)
            return
        }
        for (kind in allowed) {
            try {
                read(context, engine, kind)
            } catch (e: Exception) {
                Log.w(TAG, "Health Connect ${kind.key} not read", e)
            }
        }
    }

    private fun read(context: Context, engine: EngineClient, kind: Kind) {
        val hc = client(context)
        val now = System.currentTimeMillis()
        val last = prefs(context).getLong(kind.lastRead, -1).takeIf { it >= 0 }
        val records = kind == Kind.WORKOUTS || kind == Kind.WEIGHT || kind == Kind.VO2MAX
        val window = if (kind == Kind.STEPS) PhoneSteps.window(now, last) else HealthBody.window(now, last, records)
        val range = TimeRangeFilter.between(Instant.ofEpochMilli(window.fromMs), Instant.ofEpochMilli(window.toMs))
        val body = runBlocking {
            when (kind) {
                Kind.STEPS -> PhoneSteps.body(
                    hourly(hc, range, StepsRecord.COUNT_TOTAL).map { (t, v) -> t to (v ?: 0L) },
                )
                Kind.DISTANCE -> HealthBody.hours(window, "distance",
                    hourly(hc, range, DistanceRecord.DISTANCE_TOTAL).map { (t, v) -> t to (v?.inMeters ?: 0.0) })
                Kind.CALORIES -> HealthBody.hours(window, "active_kcal",
                    hourly(hc, range, ActiveCaloriesBurnedRecord.ACTIVE_CALORIES_TOTAL)
                        .map { (t, v) -> t to (v?.inKilocalories ?: 0.0) })
                Kind.WORKOUTS -> HealthBody.workouts(window, all(hc, ExerciseSessionRecord::class, range).map {
                    HealthBody.Workout(it.startTime.toEpochMilli(), it.endTime.toEpochMilli(), it.exerciseType, it.title)
                })
                Kind.WEIGHT -> HealthBody.weights(window, all(hc, WeightRecord::class, range).map {
                    HealthBody.Weight(it.time.toEpochMilli(), it.weight.inKilograms)
                })
                Kind.VO2MAX -> HealthBody.vo2max(window, all(hc, Vo2MaxRecord::class, range).map {
                    HealthBody.Vo2Max(it.time.toEpochMilli(), it.vo2MillilitersPerMinuteKilogram)
                })
            }
        }
        val reply = if (kind == Kind.STEPS) engine.putPhoneSteps(body) else engine.putHealth(body)
        reply.orThrow()
        prefs(context).edit { putLong(kind.lastRead, window.toMs) }
    }

    /**
     * Hourly totals of one metric over [range], as (hour start ms, total).
     * One metric a request: one whose permission isn't granted fails it all.
     */
    private suspend fun <T : Any> hourly(
        hc: HealthConnectClient,
        range: TimeRangeFilter,
        metric: AggregateMetric<T>,
    ): List<Pair<Long, T?>> =
        hc.aggregateGroupByDuration(AggregateGroupByDurationRequest(setOf(metric), range, Duration.ofHours(1)))
            .map { it.startTime.toEpochMilli() to it.result[metric] }

    /** Every record of a type in [range], page by page. */
    private suspend fun <T : Record> all(hc: HealthConnectClient, type: KClass<T>, range: TimeRangeFilter): List<T> {
        val out = mutableListOf<T>()
        var token: String? = null
        do {
            val page = hc.readRecords(ReadRecordsRequest(type, range, pageToken = token))
            out += page.records
            token = page.pageToken
        } while (token != null)
        return out
    }

    /** Sharing turned off: forget it here and in the engine. Blocking. */
    fun stop(context: Context, engine: EngineClient) {
        setEnabled(context, false)
        runCatching { engine.deletePhoneSteps().orThrow() }
            .onFailure { Log.w(TAG, "phone steps not forgotten", it) }
        runCatching { engine.deleteHealth().orThrow() }
            .onFailure { Log.w(TAG, "Health Connect data not forgotten", it) }
    }

    private fun client(context: Context) = HealthConnectClient.getOrCreate(context)

    private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
}
