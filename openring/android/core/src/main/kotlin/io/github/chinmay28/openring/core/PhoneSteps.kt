package io.github.chinmay28.openring.core

/**
 * The phone's own step count, read hour by hour from Health Connect and
 * sent to the engine (`PUT /_engine/phone-steps`), where it is one of the
 * estimates Activity averages. Which hours to read, and the body to send:
 * `:app` only asks Health Connect and passes the answer through.
 */
object PhoneSteps {
    const val HOUR_MS = 3_600_000L

    /** How far back the first read goes. */
    const val FIRST_DAYS = 30L

    /** Hours read again each time: a running hour's count grows, and a watch syncs late. */
    const val OVERLAP_HOURS = 3L

    data class Window(val fromMs: Long, val toMs: Long) {
        /** Whether [t] is in `[fromMs, toMs]`: what a read of this window keeps. */
        operator fun contains(t: Long): Boolean = t in fromMs..toMs
    }

    /**
     * From [OVERLAP_HOURS] before the last read's end (or [FIRST_DAYS] back on
     * the first), on the hour, to now. Never longer than the first read.
     */
    fun window(
        nowMs: Long,
        lastReadMs: Long?,
        firstDays: Long = FIRST_DAYS,
        overlapHours: Long = OVERLAP_HOURS,
    ): Window {
        val earliest = nowMs - firstDays * 24 * HOUR_MS
        val from = (lastReadMs?.let { it - overlapHours * HOUR_MS } ?: earliest)
            .coerceIn(earliest, nowMs)
        return Window(from - Math.floorMod(from, HOUR_MS), nowMs)
    }

    /**
     * `{"hours":[{"start":<unix s>,"steps":<n>},…]}` from Health Connect's
     * hourly totals (start in ms). A slice not on the hour is dropped; an hour
     * with no record is sent as 0, which the engine reads as "no count".
     */
    fun body(hours: List<Pair<Long, Long>>): String = hours
        .filter { (start, _) -> Math.floorMod(start, HOUR_MS) == 0L }
        .joinToString(",", "{\"hours\":[", "]}") { (start, steps) ->
            "{\"start\":${start / 1000},\"steps\":${steps.coerceIn(0, MAX_PER_HOUR)}}"
        }

    /** The engine refuses more (`steps::PHONE_MAX_PER_HOUR`). */
    const val MAX_PER_HOUR = 40_000L
}
