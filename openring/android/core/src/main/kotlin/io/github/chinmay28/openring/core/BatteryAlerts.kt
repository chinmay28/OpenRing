package io.github.chinmay28.openring.core

/**
 * When to tell the owner the ring's battery is low: once at 20 %, once at
 * 10 % and once at 5 %, as the battery falls past each. A reading that jumps
 * past several (a ring left a day unsynced) alerts once, for the lowest.
 *
 * The state is the lowest threshold already alerted ([State.alerted]); it is
 * kept by `:app` between readings. Charging re-arms a threshold once the
 * battery is [REARM] points above it, so a reading that wobbles around a
 * threshold (10, 11, 10) doesn't alert twice.
 */
object BatteryAlerts {
    /** Highest first. */
    val THRESHOLDS = listOf(20, 10, 5)

    /** Points above a threshold before charging re-arms it. */
    const val REARM = 3

    data class State(val alerted: Int? = null)

    data class Decision(
        /** The threshold to alert for now, or null. */
        val notify: Int?,
        val state: State,
    )

    fun decide(percent: Int?, state: State): Decision {
        if (percent == null || percent < 0 || percent > 100) return Decision(null, state)
        // Rising: re-arm the thresholds the battery is now well above.
        val stillAlerted = THRESHOLDS.filter { it >= percent - REARM }.minOrNull()
        var alerted = state.alerted
        if (alerted != null && (stillAlerted == null || stillAlerted > alerted)) alerted = stillAlerted
        // Falling: the lowest threshold reached that hasn't been alerted yet.
        val due = THRESHOLDS.filter { percent <= it }.minOrNull()
        return if (due != null && (alerted == null || due < alerted)) {
            Decision(due, State(due))
        } else {
            Decision(null, State(alerted))
        }
    }
}
