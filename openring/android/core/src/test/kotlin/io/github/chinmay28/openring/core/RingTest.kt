package io.github.chinmay28.openring.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class RingTest {
    @Test
    fun addressesAreNormalized() {
        assertEquals("A0:B1:C2:D3:E4:F5", Ring.address(" a0:b1:c2:d3:e4:f5\n"))
        for (bad in listOf("", "A0:B1", "A0-B1-C2-D3-E4-F5", "G0:B1:C2:D3:E4:F5", "A0:B1:C2:D3:E4:F5:00")) {
            assertNull(bad, Ring.address(bad))
        }
    }

    @Test
    fun keyFilesAreHex() {
        val key = "4431967d8bacc2659743142b68391d9a"
        assertEquals(key, Ring.keyHex(key))
        assertEquals(key, Ring.keyHex("4431 967D 8BAC C265\n9743 142B 6839 1D9A\n"))
        for (bad in listOf("", key.dropLast(2), key + "00", key.replaceFirst('4', 'g'))) {
            assertNull(bad, Ring.keyHex(bad))
        }
    }
}
