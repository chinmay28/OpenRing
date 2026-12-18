package io.github.chinmay28.openring.core

import io.github.chinmay28.openring.core.PhoneSteps.HOUR_MS
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class HealthBodyTest {
    private val h = 1_764_626_400_000L // on the hour
    private val window = PhoneSteps.Window(h, h + 2 * HOUR_MS + 500)

    @Test fun exercise_types_are_health_connects_constants() {
        assertEquals("running", HealthBody.kind(56))
        assertEquals("strength_training", HealthBody.kind(70))
        assertEquals("weightlifting", HealthBody.kind(81))
        assertEquals("high_intensity_interval_training", HealthBody.kind(36))
        assertEquals("other_workout", HealthBody.kind(0))
        assertEquals("other_workout", HealthBody.kind(9999))
        assertTrue(HealthBody.EXERCISE_TYPES.values.all { it.matches(Regex("[a-z_]{1,40}")) })
    }

    @Test fun workouts_in_the_window_with_titles_escaped() {
        val body = HealthBody.workouts(window, listOf(
            HealthBody.Workout(h, h + 1_800_000, 70, "Legs \"heavy\""),
            HealthBody.Workout(h + 60_000, h + 60_000, 56, null), // no length: dropped
            HealthBody.Workout(h - HOUR_MS, h + 60_000, 56, null), // started before: not this read's
            HealthBody.Workout(h + HOUR_MS, h + HOUR_MS + 600_000, 79, "x".repeat(150)),
        ))
        assertEquals(
            "{\"from\":1764626400,\"to\":1764633601,\"workouts\":[" +
                "{\"start\":1764626400,\"end\":1764628200,\"kind\":\"strength_training\",\"title\":\"Legs \\\"heavy\\\"\"}," +
                "{\"start\":1764630000,\"end\":1764630600,\"kind\":\"walking\",\"title\":\"${"x".repeat(100)}\"}]}",
            body,
        )
    }

    @Test fun weights_and_hours() {
        assertEquals(
            "{\"from\":1764626400,\"to\":1764633601,\"weights\":[{\"time\":1764626460,\"kg\":72.46}]}",
            HealthBody.weights(window, listOf(
                HealthBody.Weight(h + 60_000, 72.4567),
                HealthBody.Weight(h + 60_000, 2.0),
            )),
        )
        assertEquals(
            "{\"from\":1764626400,\"to\":1764633601,\"distance\":[{\"start\":1764626400,\"value\":1234.5},{\"start\":1764630000,\"value\":0}]}",
            HealthBody.hours(window, "distance", listOf(h to 1234.5, h + HOUR_MS to -3.0, h + 1 to 9.0)),
        )
        assertEquals(
            "{\"from\":1764626400,\"to\":1764633601,\"vo2max\":[{\"time\":1764626460,\"value\":46.25}]}",
            HealthBody.vo2max(window, listOf(
                HealthBody.Vo2Max(h + 60_000, 46.249),
                HealthBody.Vo2Max(h + 60_000, 400.0),
                HealthBody.Vo2Max(h - 60_000, 40.0),
            )),
        )
        assertEquals(
            "{\"from\":1764626400,\"to\":1764633601,\"active_kcal\":[]}",
            HealthBody.hours(window, "active_kcal", emptyList()),
        )
    }

    @Test fun records_go_back_further_than_hours() {
        val now = h + 30 * 24 * HOUR_MS
        val hourly = HealthBody.window(now, now - HOUR_MS, records = false)
        val records = HealthBody.window(now, now - HOUR_MS, records = true)
        assertTrue(records.fromMs < hourly.fromMs)
        assertTrue(now - records.fromMs >= 7 * 24 * HOUR_MS)
        assertTrue(now - HealthBody.window(now, null, records = true).fromMs >= 365 * 24 * HOUR_MS)
    }
}
