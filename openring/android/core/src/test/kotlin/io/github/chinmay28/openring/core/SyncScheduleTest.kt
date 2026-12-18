package io.github.chinmay28.openring.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SyncScheduleTest {
    @Test
    fun theFirstReleasesScheduleIsKeptAsItWas() {
        // An update must not rename it: KEEP would leave the old one running.
        assertEquals(SyncPlan("ring-sync", 180, whileCharging = false, batteryNotLow = true), SyncSchedule.plans.first())
    }

    @Test
    fun onTheChargerItSyncsHourly() {
        val charging = SyncSchedule.plans.single { it.whileCharging }
        assertEquals(60L, charging.everyMinutes)
    }

    @Test
    fun namesAreUniqueAndPeriodsAreOnesWorkManagerAccepts() {
        val names = SyncSchedule.plans.map { it.name }
        assertEquals(names.size, names.toSet().size)
        assertTrue(SyncSchedule.plans.all { it.everyMinutes >= SyncSchedule.MIN_MINUTES })
    }
}
