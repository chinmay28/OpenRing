package io.github.chinmay28.openring.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ExportsTest {
    @Test
    fun onlyAnExportNamePasses() {
        assertTrue(Exports.isName("openring-2026-12-18.sqlite"))
        for (bad in listOf(
            "../openring-2026-12-18.sqlite",
            "openring-2026-12-18.sqlite/x",
            "openring.sqlite",
            "ring.key",
            "openring-2026-1-18.sqlite",
            "openring-2026-12-18.db",
            "",
        )) assertFalse(bad, Exports.isName(bad))
    }

    /** Android appends a type's own extension to a name that lacks it; this type has none. */
    @Test
    fun aSavedExportKeepsItsName() {
        assertEquals("application/octet-stream", Exports.SAVE_MIME)
    }
}
