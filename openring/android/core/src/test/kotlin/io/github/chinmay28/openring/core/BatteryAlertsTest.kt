package io.github.chinmay28.openring.core

import io.github.chinmay28.openring.core.BatteryAlerts.State
import org.junit.Test
import org.junit.Assert.assertEquals

class BatteryAlertsTest {
    /** Feeds [readings] in order from a fresh state; the alerts that fire. */
    private fun alerts(vararg readings: Int?): List<Int> {
        var state = State()
        val fired = mutableListOf<Int>()
        for (r in readings) {
            val d = BatteryAlerts.decide(r, state)
            d.notify?.let(fired::add)
            state = d.state
        }
        return fired
    }

    @Test fun nothing_above_twenty() = assertEquals(emptyList<Int>(), alerts(100, 60, 21))

    @Test fun each_threshold_once_as_it_falls() =
        assertEquals(listOf(20, 10, 5), alerts(40, 20, 19, 15, 10, 9, 6, 5, 4, 1, 0))

    @Test fun a_jump_past_several_alerts_once_for_the_lowest() {
        assertEquals(listOf(10), alerts(50, 8))
        assertEquals(listOf(10, 5), alerts(50, 8, 3))
        assertEquals(listOf(5), alerts(30, 2))
    }

    @Test fun a_wobble_around_a_threshold_alerts_once() =
        assertEquals(listOf(20, 10), alerts(21, 20, 21, 20, 19, 22, 18, 10, 11, 12, 10))

    @Test fun charging_rearms_thresholds_well_above() {
        // Down to 5, charged to 14: 10 and 5 re-armed, 20 not (14 is still under it).
        assertEquals(listOf(20, 10, 5, 10, 5), alerts(25, 19, 9, 5, 14, 10, 4))
        // Charged full: all three again.
        assertEquals(listOf(5, 20, 10, 5), alerts(4, 100, 20, 10, 5))
    }

    @Test fun the_state_after_a_charge_is_clean() =
        assertEquals(State(null), BatteryAlerts.decide(80, State(5)).state)

    @Test fun no_reading_changes_nothing() {
        assertEquals(BatteryAlerts.Decision(null, State(10)), BatteryAlerts.decide(null, State(10)))
        assertEquals(BatteryAlerts.Decision(null, State(10)), BatteryAlerts.decide(101, State(10)))
        assertEquals(BatteryAlerts.Decision(null, State(10)), BatteryAlerts.decide(-1, State(10)))
    }
}
