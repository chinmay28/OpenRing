package io.github.chinmay28.openring.core

import io.github.chinmay28.openring.core.PhoneSteps.HOUR_MS
import org.junit.Assert.assertEquals
import org.junit.Test

class PhoneStepsTest {
    private val now = 1_764_630_000_000L + 1_234 // not on the hour

    @Test fun the_first_read_goes_back_thirty_days_on_the_hour() {
        val w = PhoneSteps.window(now, null)
        assertEquals(now, w.toMs)
        assertEquals(0L, w.fromMs % HOUR_MS)
        assert(now - w.fromMs in 30 * 24 * HOUR_MS..30 * 24 * HOUR_MS + HOUR_MS)
    }

    @Test fun later_reads_go_back_over_the_last_hours_again() {
        val last = now - 10 * 60_000 // ten minutes ago
        val w = PhoneSteps.window(now, last)
        assertEquals(0L, w.fromMs % HOUR_MS)
        val back = last - PhoneSteps.OVERLAP_HOURS * HOUR_MS
        assert(w.fromMs in back - HOUR_MS..back) { "${w.fromMs} vs $back" }
    }

    @Test fun a_last_read_long_ago_or_in_the_future_is_bounded() {
        assertEquals(PhoneSteps.window(now, null), PhoneSteps.window(now, 0L))
        assert(PhoneSteps.window(now, now + 99 * HOUR_MS).fromMs <= now)
    }

    @Test fun the_body_is_the_engines_shape() {
        val h = 1_764_626_400_000L // on the hour
        assertEquals(
            "{\"hours\":[{\"start\":1764626400,\"steps\":120},{\"start\":1764630000,\"steps\":0}]}",
            PhoneSteps.body(listOf(h to 120L, h + HOUR_MS to 0L, h + 60_000 to 5L)),
        )
        assertEquals("{\"hours\":[]}", PhoneSteps.body(emptyList()))
        assertEquals(
            "{\"hours\":[{\"start\":1764626400,\"steps\":40000}]}",
            PhoneSteps.body(listOf(h to 99_999L)),
        )
    }
}
