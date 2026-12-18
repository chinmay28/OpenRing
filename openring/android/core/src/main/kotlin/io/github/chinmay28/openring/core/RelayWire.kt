package io.github.chinmay28.openring.core

/**
 * The relay's wire format, the Kotlin half of `openring/engine/src/relay/wire.rs`:
 * one message per WebSocket binary frame, a one-byte type then its body,
 * integers big-endian. Change both together and bump [VERSION]; both test
 * suites pin the same bytes.
 *
 * | type | direction | body |
 * |------|-----------|------|
 * | 0x01 | shell → engine | `u8 version` (hello, first) |
 * | 0x02 | shell → engine | one GATT notification, as received |
 * | 0x03 | shell → engine | `u32 id`, `u8 status` (a write finished; 0 = success) |
 * | 0x04 | shell → engine | `u8 state` (ring link up 1 / down 0) |
 * | 0x81 | engine → shell | `u32 id`, bytes (write these, with response) |
 * | 0x82 | engine → shell | UTF-8 address (connect) |
 * | 0x83 | engine → shell | (disconnect) |
 */
object RelayWire {
    const val VERSION: Int = 1

    /** A message from the shell to the engine. */
    sealed interface FromShell {
        data class Hello(val version: Int = VERSION) : FromShell
        class Notify(val data: ByteArray) : FromShell {
            override fun equals(other: Any?) = other is Notify && other.data.contentEquals(data)
            override fun hashCode() = data.contentHashCode()
            override fun toString() = "Notify(${data.hex()})"
        }
        data class WriteResult(val id: Long, val status: Int) : FromShell
        data class Link(val connected: Boolean) : FromShell

        fun encode(): ByteArray = when (this) {
            is Hello -> byteArrayOf(0x01, version.toByte())
            is Notify -> byteArrayOf(0x02) + data
            is WriteResult -> byteArrayOf(0x03) + id.u32() + byteArrayOf(status.coerceIn(0, 0xff).toByte())
            is Link -> byteArrayOf(0x04, if (connected) 1 else 0)
        }
    }

    /** A message from the engine to the shell. */
    sealed interface ToShell {
        class Write(val id: Long, val data: ByteArray) : ToShell {
            override fun equals(other: Any?) = other is Write && other.id == id && other.data.contentEquals(data)
            override fun hashCode() = 31 * id.hashCode() + data.contentHashCode()
            override fun toString() = "Write($id, ${data.hex()})"
        }
        data class Connect(val address: String) : ToShell
        data object Disconnect : ToShell
    }

    class WireException(message: String) : Exception(message)

    /** Decode an engine message; throws [WireException] on anything malformed. */
    fun decodeToShell(msg: ByteArray): ToShell {
        if (msg.isEmpty()) throw WireException("empty relay message")
        val body = msg.copyOfRange(1, msg.size)
        return when (val kind = msg[0].toInt() and 0xff) {
            0x81 -> {
                if (body.size < 4) throw WireException("write is ${body.size} bytes, want at least 4")
                ToShell.Write(body.u32(), body.copyOfRange(4, body.size))
            }
            0x82 -> ToShell.Connect(
                runCatching { Charsets.UTF_8.newDecoder().decode(java.nio.ByteBuffer.wrap(body)).toString() }
                    .getOrElse { throw WireException("connect address is not UTF-8") },
            )
            0x83 -> if (body.isEmpty()) ToShell.Disconnect else throw WireException("disconnect has a body")
            else -> throw WireException("unknown relay message type 0x%02x".format(kind))
        }
    }

    /** Encode an engine message (tests and fakes play the engine with this). */
    fun encode(msg: ToShell): ByteArray = when (msg) {
        is ToShell.Write -> byteArrayOf(0x81.toByte()) + msg.id.u32() + msg.data
        is ToShell.Connect -> byteArrayOf(0x82.toByte()) + msg.address.toByteArray(Charsets.UTF_8)
        ToShell.Disconnect -> byteArrayOf(0x83.toByte())
    }

    /** Decode a shell message (for fakes playing the engine). */
    fun decodeFromShell(msg: ByteArray): FromShell {
        if (msg.isEmpty()) throw WireException("empty relay message")
        val body = msg.copyOfRange(1, msg.size)
        return when (val kind = msg[0].toInt() and 0xff) {
            0x01 -> if (body.size == 1) FromShell.Hello(body[0].toInt() and 0xff) else throw WireException("bad hello")
            0x02 -> FromShell.Notify(body)
            0x03 -> if (body.size == 5) FromShell.WriteResult(body.u32(), body[4].toInt() and 0xff) else throw WireException("bad write result")
            0x04 -> when {
                body.size != 1 -> throw WireException("bad link state")
                body[0].toInt() == 0 -> FromShell.Link(false)
                body[0].toInt() == 1 -> FromShell.Link(true)
                else -> throw WireException("unknown link state ${body[0]}")
            }
            else -> throw WireException("unknown relay message type 0x%02x".format(kind))
        }
    }

    private fun Long.u32(): ByteArray = byteArrayOf(
        (this ushr 24).toByte(), (this ushr 16).toByte(), (this ushr 8).toByte(), this.toByte(),
    )

    private fun ByteArray.u32(): Long =
        ((this[0].toLong() and 0xff) shl 24) or ((this[1].toLong() and 0xff) shl 16) or
            ((this[2].toLong() and 0xff) shl 8) or (this[3].toLong() and 0xff)
}

internal fun ByteArray.hex(): String = joinToString("") { "%02x".format(it) }

internal fun String.unhex(): ByteArray = chunked(2).map { it.toInt(16).toByte() }.toByteArray()
