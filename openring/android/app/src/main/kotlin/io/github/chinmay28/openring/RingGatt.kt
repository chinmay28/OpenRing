package io.github.chinmay28.openring

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCallback
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothGattDescriptor
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothProfile
import android.bluetooth.BluetoothStatusCodes
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.core.content.ContextCompat
import io.github.chinmay28.openring.core.RelayClient
import io.github.chinmay28.openring.core.RelayLink
import io.github.chinmay28.openring.core.Ring
import java.util.UUID

/**
 * The ring's GATT connection, as [RelayClient] asks for it: bond if the ring
 * isn't bonded, connect over LE, raise the MTU, find Oura's service, turn its
 * notifications on, then report ready. Writes go with response, one at a
 * time (the relay sends one at a time).
 *
 * Android delivers GATT callbacks on binder threads; every one of them is
 * posted to the relay's thread, which is also where [connect], [write] and
 * [disconnect] are called. So all state here is touched by that one thread.
 * A generation number drops callbacks from a connection already given up.
 */
@SuppressLint("MissingPermission") // checked in permitted(); a missing grant reads as a lost ring
class RingGatt(private val context: Context) : RelayClient.Gatt {
    lateinit var relay: RelayLink

    private val timer = Handler(Looper.getMainLooper())
    private var gatt: BluetoothGatt? = null
    private var write: BluetoothGattCharacteristic? = null
    private var address: String? = null
    private var ready = false
    private var generation = 0
    private var bondWatch: BroadcastReceiver? = null

    override fun connect(address: String) {
        teardown()
        this.address = address
        val gen = generation
        val device = runCatching {
            context.getSystemService(BluetoothManager::class.java)?.adapter?.getRemoteDevice(address)
        }.getOrNull()
        if (device == null || !permitted()) return lost("no Bluetooth, or no permission to use it")

        timer.postDelayed({ relay.post { if (gen == generation && !ready) lost("connecting timed out") } }, CONNECT_TIMEOUT_MS)
        if (device.bondState == BluetoothDevice.BOND_NONE) {
            // The ring encrypts its link: bond first, then connect.
            watchBond(device, gen)
            if (device.createBond()) return
            unwatchBond()
        }
        open(device, gen)
    }

    override fun disconnect() {
        teardown()
        relay.post { onRingLost() }
    }

    override fun write(data: ByteArray) {
        val g = gatt
        val c = write
        val ok = when {
            g == null || c == null -> false
            Build.VERSION.SDK_INT >= 33 ->
                g.writeCharacteristic(c, data, BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT) == BluetoothStatusCodes.SUCCESS
            else -> @Suppress("DEPRECATION") run {
                c.writeType = BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT
                c.value = data
                g.writeCharacteristic(c)
            }
        }
        if (!ok) relay.post { onWriteDone(RelayClient.STATUS_FAILED) }
    }

    private fun open(device: BluetoothDevice, gen: Int) {
        if (gen != generation) return
        gatt = device.connectGatt(context, false, Callback(gen), BluetoothDevice.TRANSPORT_LE)
            ?: return lost("connectGatt refused")
    }

    /** Give up on the connection and tell the relay. Relay thread only. */
    private fun lost(why: String) {
        Log.i(TAG, "ring lost: $why")
        teardown()
        relay.post { onRingLost() }
    }

    private fun teardown() {
        generation++
        unwatchBond()
        gatt?.let {
            runCatching { it.disconnect() }
            runCatching { it.close() }
        }
        gatt = null
        write = null
        ready = false
    }

    private fun permitted() = Build.VERSION.SDK_INT < 31 ||
        context.checkSelfPermission(Manifest.permission.BLUETOOTH_CONNECT) == PackageManager.PERMISSION_GRANTED

    private fun watchBond(device: BluetoothDevice, gen: Int) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(c: Context, intent: Intent) {
                val target = bondedDevice(intent) ?: return
                if (target.address != device.address) return
                val state = intent.getIntExtra(BluetoothDevice.EXTRA_BOND_STATE, BluetoothDevice.ERROR)
                relay.post {
                    if (gen != generation) return@post
                    when (state) {
                        BluetoothDevice.BOND_BONDED -> {
                            unwatchBond()
                            open(device, gen)
                        }
                        BluetoothDevice.BOND_NONE -> lost("bonding failed")
                    }
                }
            }
        }
        bondWatch = receiver
        ContextCompat.registerReceiver(
            context,
            receiver,
            IntentFilter(BluetoothDevice.ACTION_BOND_STATE_CHANGED),
            ContextCompat.RECEIVER_EXPORTED, // sent by the Bluetooth stack, another process
        )
    }

    private fun unwatchBond() {
        bondWatch?.let { runCatching { context.unregisterReceiver(it) } }
        bondWatch = null
    }

    private inner class Callback(private val gen: Int) : BluetoothGattCallback() {
        private fun current(block: RelayClient.() -> Unit) = relay.post { if (gen == generation) block() }

        override fun onConnectionStateChange(g: BluetoothGatt, status: Int, newState: Int) = current {
            if (status == BluetoothGatt.GATT_SUCCESS && newState == BluetoothProfile.STATE_CONNECTED) {
                if (!g.requestMtu(MTU)) g.discoverServices()
            } else if (newState == BluetoothProfile.STATE_DISCONNECTED || status != BluetoothGatt.GATT_SUCCESS) {
                lost("disconnected (status $status)")
            }
        }

        override fun onMtuChanged(g: BluetoothGatt, mtu: Int, status: Int) = current {
            if (!g.discoverServices()) lost("service discovery refused")
        }

        override fun onServicesDiscovered(g: BluetoothGatt, status: Int) = current {
            val service = g.getService(UUID.fromString(Ring.SERVICE))
            val w = service?.getCharacteristic(UUID.fromString(Ring.WRITE))
            val n = service?.getCharacteristic(UUID.fromString(Ring.NOTIFY))
            val cccd = n?.getDescriptor(UUID.fromString(Ring.CCCD))
            if (status != BluetoothGatt.GATT_SUCCESS || w == null || n == null || cccd == null) {
                return@current lost("not an Oura ring (no ring service)")
            }
            write = w
            g.setCharacteristicNotification(n, true)
            val value = BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
            val started = if (Build.VERSION.SDK_INT >= 33) {
                g.writeDescriptor(cccd, value) == BluetoothStatusCodes.SUCCESS
            } else {
                @Suppress("DEPRECATION")
                cccd.value = value
                @Suppress("DEPRECATION")
                g.writeDescriptor(cccd)
            }
            if (!started) lost("couldn't turn notifications on")
        }

        override fun onDescriptorWrite(g: BluetoothGatt, d: BluetoothGattDescriptor, status: Int) = current {
            if (status != BluetoothGatt.GATT_SUCCESS) return@current lost("notifications refused (status $status)")
            ready = true
            val a = address ?: return@current
            onRingReady(a)
        }

        override fun onCharacteristicWrite(g: BluetoothGatt, c: BluetoothGattCharacteristic, status: Int) =
            current { onWriteDone(status) }

        override fun onCharacteristicChanged(g: BluetoothGatt, c: BluetoothGattCharacteristic, value: ByteArray) {
            val copy = value.copyOf()
            current { onNotification(copy) }
        }

        @Deprecated("Android 12 and lower call this one")
        @Suppress("DEPRECATION")
        override fun onCharacteristicChanged(g: BluetoothGatt, c: BluetoothGattCharacteristic) {
            if (Build.VERSION.SDK_INT >= 33) return // the overload above has it
            val copy = c.value?.copyOf() ?: return
            current { onNotification(copy) }
        }
    }

    companion object {
        private const val TAG = "OpenRing"
        private const val MTU = 247
        private const val CONNECT_TIMEOUT_MS = 30_000L

        @Suppress("DEPRECATION")
        private fun bondedDevice(intent: Intent): BluetoothDevice? =
            if (Build.VERSION.SDK_INT >= 33) {
                intent.getParcelableExtra(BluetoothDevice.EXTRA_DEVICE, BluetoothDevice::class.java)
            } else {
                intent.getParcelableExtra(BluetoothDevice.EXTRA_DEVICE)
            }
    }
}
