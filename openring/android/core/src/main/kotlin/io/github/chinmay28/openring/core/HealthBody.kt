package io.github.chinmay28.openring.core

/**
 * What the shell sends to `PUT /_engine/health` (the engine's
 * `health::HealthUpdate`): everything Health Connect holds of one kind of
 * data between `from` and `to`. A kind the owner hasn't allowed is left out,
 * and the engine keeps what it had. `:app` reads Health Connect and passes
 * plain values here; this builds the JSON and names exercise types.
 */
object HealthBody {
    data class Workout(val startMs: Long, val endMs: Long, val exerciseType: Int, val title: String?)
    data class Weight(val timeMs: Long, val kg: Double)
    data class Vo2Max(val timeMs: Long, val value: Double)

    /** How far back a kind's first read goes: hourly totals as the phone's steps, records a year. */
    const val FIRST_DAYS_HOURLY = PhoneSteps.FIRST_DAYS
    const val FIRST_DAYS_RECORDS = 365L

    /** Records are read again this far back: a watch can sync a workout days late. */
    const val OVERLAP_HOURS_RECORDS = 7 * 24L

    /** The window for a kind's next read. */
    fun window(nowMs: Long, lastReadMs: Long?, records: Boolean): PhoneSteps.Window = if (records) {
        PhoneSteps.window(nowMs, lastReadMs, FIRST_DAYS_RECORDS, OVERLAP_HOURS_RECORDS)
    } else {
        PhoneSteps.window(nowMs, lastReadMs, FIRST_DAYS_HOURLY)
    }

    /**
     * Health Connect's `ExerciseSessionRecord.EXERCISE_TYPE_*` constants (stable,
     * from connect-client 1.1.0), as the engine's slugs. Unknown: `other_workout`.
     */
    val EXERCISE_TYPES: Map<Int, String> = mapOf(
        0 to "other_workout",
        2 to "badminton",
        4 to "baseball",
        5 to "basketball",
        8 to "biking",
        9 to "biking_stationary",
        10 to "boot_camp",
        11 to "boxing",
        13 to "calisthenics",
        14 to "cricket",
        16 to "dancing",
        25 to "elliptical",
        26 to "exercise_class",
        27 to "fencing",
        28 to "football_american",
        29 to "football_australian",
        31 to "frisbee_disc",
        32 to "golf",
        33 to "guided_breathing",
        34 to "gymnastics",
        35 to "handball",
        36 to "high_intensity_interval_training",
        37 to "hiking",
        38 to "ice_hockey",
        39 to "ice_skating",
        44 to "martial_arts",
        46 to "paddling",
        47 to "paragliding",
        48 to "pilates",
        50 to "racquetball",
        51 to "rock_climbing",
        52 to "roller_hockey",
        53 to "rowing",
        54 to "rowing_machine",
        55 to "rugby",
        56 to "running",
        57 to "running_treadmill",
        58 to "sailing",
        59 to "scuba_diving",
        60 to "skating",
        61 to "skiing",
        62 to "snowboarding",
        63 to "snowshoeing",
        64 to "soccer",
        65 to "softball",
        66 to "squash",
        68 to "stair_climbing",
        69 to "stair_climbing_machine",
        70 to "strength_training",
        71 to "stretching",
        72 to "surfing",
        73 to "swimming_open_water",
        74 to "swimming_pool",
        75 to "table_tennis",
        76 to "tennis",
        78 to "volleyball",
        79 to "walking",
        80 to "water_polo",
        81 to "weightlifting",
        82 to "wheelchair",
        83 to "yoga",
    )

    fun kind(exerciseType: Int): String = EXERCISE_TYPES[exerciseType] ?: "other_workout"

    fun workouts(window: PhoneSteps.Window, workouts: List<Workout>): String = update(window,
        "workouts", workouts.filter { it.endMs > it.startMs && it.startMs in window }.joinToString(",", "[", "]") { w ->
            "{\"start\":${w.startMs / 1000},\"end\":${w.endMs / 1000},\"kind\":\"${kind(w.exerciseType)}\"" +
                (w.title?.take(TITLE_MAX)?.let { ",\"title\":${EngineClient.json(it)}" } ?: "") + "}"
        })

    fun weights(window: PhoneSteps.Window, weights: List<Weight>): String = update(window,
        "weights", weights.filter { it.kg in 20.0..400.0 && it.timeMs in window }.joinToString(",", "[", "]") { w ->
            "{\"time\":${w.timeMs / 1000},\"kg\":${num(w.kg)}}"
        })

    /** VO2 max a watch or an app measured, ml/kg/min; what the engine refuses is left out. */
    fun vo2max(window: PhoneSteps.Window, readings: List<Vo2Max>): String = update(window,
        "vo2max", readings.filter { it.value in 10.0..100.0 && it.timeMs in window }.joinToString(",", "[", "]") { v ->
            "{\"time\":${v.timeMs / 1000},\"value\":${num(v.value)}}"
        })

    /** `key` is `distance` (metres) or `active_kcal`; hours as (start ms, value). */
    fun hours(window: PhoneSteps.Window, key: String, hours: List<Pair<Long, Double>>): String {
        require(key == "distance" || key == "active_kcal") { key }
        val max = if (key == "distance") 100_000.0 else 10_000.0
        return update(window, key, hours
            .filter { (start, _) -> Math.floorMod(start, PhoneSteps.HOUR_MS) == 0L }
            .joinToString(",", "[", "]") { (start, v) ->
                "{\"start\":${start / 1000},\"value\":${num(v.coerceIn(0.0, max))}}"
            })
    }

    /** Titles the engine keeps (it refuses longer). */
    const val TITLE_MAX = 100

    private fun update(window: PhoneSteps.Window, key: String, list: String): String {
        // The engine's span is [from, to): round `to` up so the last second is in it.
        val from = Math.floorDiv(window.fromMs, 1000)
        val to = Math.floorDiv(window.toMs + 999, 1000).coerceAtLeast(from + 1)
        return "{\"from\":$from,\"to\":$to,\"$key\":$list}"
    }

    /** A finite number as JSON: two decimals are plenty for kg, metres and kcal. */
    private fun num(v: Double): String =
        if (v.isFinite()) java.math.BigDecimal(v).setScale(2, java.math.RoundingMode.HALF_UP).stripTrailingZeros().toPlainString() else "0"
}
