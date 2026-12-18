package io.github.chinmay28.openring.core

/**
 * What the shell needs to know about the ring itself, all from upstream
 * (`oura-protocol`'s `OURA_SERVICE`/`OURA_WRITE`/`OURA_NOTIFY`, and the
 * company id `oura-link`'s scanner matches on).
 */
object Ring {
    const val SERVICE = "98ed0001-a541-11e4-b6a0-0002a5d5c51b"
    const val WRITE = "98ed0002-a541-11e4-b6a0-0002a5d5c51b"
    const val NOTIFY = "98ed0003-a541-11e4-b6a0-0002a5d5c51b"

    /** The Client Characteristic Configuration descriptor, to turn notifications on. */
    const val CCCD = "00002902-0000-1000-8000-00805f9b34fb"

    /** Manufacturer id in the ring's advertisements. */
    const val COMPANY_ID = 0x02B2

    /** Scan name filter, as `oura --name` defaults to. */
    const val NAME_PREFIX = "Oura"

    private val mac = Regex("^[0-9A-F]{2}(:[0-9A-F]{2}){5}$")

    /** A BLE address in Android's form (upper case, colons), or null. */
    fun address(text: String): String? = text.trim().uppercase().takeIf { mac.matches(it) }

    /**
     * The 16-byte auth key in a key file's text: hex, as `oura pair` writes
     * it, whitespace ignored. Null if it is not exactly that.
     */
    fun keyHex(text: String): String? {
        val hex = text.filterNot { it.isWhitespace() }.lowercase()
        return hex.takeIf { it.length == 32 && it.all { c -> c in '0'..'9' || c in 'a'..'f' } }
    }
}
