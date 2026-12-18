package io.github.chinmay28.openring

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The shapes engine/tests/api.rs pins for /api/ring. */
class RingStatusTest {
    @Test
    fun aNewEngineHasNoRing() {
        val s = RingStatus.parse(
            """{"configured":false,"has_key":false,"address":null,"link":{"kind":"relay","shell":false},
               "device":null,"battery":null,"events":{"total":0,"decoded":0},
               "sync":{"state":"idle","progress":null,"started_unix":null,"finished_unix":null,"error":null,"last_success":null}}""",
        )
        assertFalse(s.isSetUp)
        assertNull(s.serial)
        assertNull(s.batteryPercent)
        assertEquals(RingStatus.Sync("idle", null, null, null, null), s.sync)
    }

    @Test
    fun aSyncedRing() {
        val s = RingStatus.parse(
            """{"configured":true,"has_key":true,"address":"AA:BB","link":{"kind":"relay","shell":true,"ring":"disconnected"},
               "device":{"serial":"RNGTEST1","hardware_id":"x","firmware":"3.4.3","api_version":"1","last_sync_unix":1766000000,"cursor":3},
               "battery":{"percent":72,"captured_unix":1766000000},"events":{"total":2,"decoded":2},
               "sync":{"state":"succeeded","progress":null,"started_unix":1,"finished_unix":2,"error":null,
                       "last_success":{"finished_unix":2,"report":{"serial":"RNGTEST1","events_synced":2,"inserted":2,"next_cursor":3,"battery_percent":72}}}}""",
        )
        assertTrue(s.isSetUp)
        assertEquals("RNGTEST1", s.serial)
        assertEquals("3.4.3", s.firmware)
        assertEquals(72, s.batteryPercent)
        assertEquals(1766000000L, s.lastSyncUnix)
        assertEquals(2, s.events)
        assertEquals(2, s.sync.lastInserted)
    }

    @Test
    fun aRunningSyncSaysWhereItIs() {
        val sync = RingStatus.Sync.parse(
            org.json.JSONObject("""{"state":"running","progress":{"phase":"draining","events_synced":40,"bytes_left":100},"error":null,"last_success":null}"""),
        )
        assertTrue(sync.running)
        assertEquals("draining", sync.phase)
        assertEquals(40, sync.eventsSynced)
    }
}
