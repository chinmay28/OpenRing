package io.github.chinmay28.openring

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.bluetooth.BluetoothDevice
import android.bluetooth.le.ScanResult
import android.companion.AssociationInfo
import android.companion.AssociationRequest
import android.companion.BluetoothLeDeviceFilter
import android.companion.CompanionDeviceManager
import android.content.Intent
import android.content.IntentSender
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import io.github.chinmay28.openring.core.EngineClient
import io.github.chinmay28.openring.core.AppMode
import io.github.chinmay28.openring.core.Origin
import io.github.chinmay28.openring.core.ServerCheck
import io.github.chinmay28.openring.core.Ring
import org.json.JSONObject
import java.text.NumberFormat
import java.util.regex.Pattern

/**
 * The first screen: find the ring (Android's companion-device chooser, which
 * needs no location permission and lets the app reach the ring from the
 * background later), then give it a key — pair a factory-reset ring, or
 * import the key file `oura pair` wrote; or restore both from a HomeAPI
 * copy an earlier install made. Done once the engine has both.
 * A ring that was set up before only pairs once it is reset to factory
 * settings: the screen can tell it to over Bluetooth (asked twice), and
 * says how to reset it on its charger when its key is lost.
 * Coming back after a reset or a reinstall, the data itself is restored
 * here too, from an exported database: the engine merges it, with or
 * without a ring set up yet.
 * Or no ring on the phone at all: connect to a server (`openring serve`)
 * and show its pages ([AppMode.Server]).
 */
class SetupActivity : ComponentActivity() {
    private val io = Screens.io()
    private lateinit var find: Button
    private lateinit var pair: Button
    private lateinit var importKey: Button
    private lateinit var done: Button
    private lateinit var found: TextView
    private lateinit var status: TextView
    private lateinit var restoreData: Button
    private lateinit var resetRing: Button
    private lateinit var resetStatus: TextView
    private lateinit var dataStatus: TextView

    private val permissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { granted ->
        if (Build.VERSION.SDK_INT >= 31 && granted[Manifest.permission.BLUETOOTH_CONNECT] == false) {
            say(getString(R.string.setup_need_bluetooth), error = true)
        } else {
            associate()
        }
    }

    private val chooser = registerForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) { result ->
        val address = result.data?.let(::chosenAddress)
        if (result.resultCode == Activity.RESULT_OK && address != null) useRing(address)
    }

    private val keyFile = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) importKey(uri)
    }

    private val dataFile = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) restoreData(uri)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_setup)
        find = findViewById(R.id.find)
        pair = findViewById(R.id.pair)
        importKey = findViewById(R.id.import_key)
        done = findViewById(R.id.done)
        found = findViewById(R.id.found)
        status = findViewById(R.id.status)
        Screens.footer(this)

        find.setOnClickListener { permissions.launch(neededPermissions()) }
        pair.setOnClickListener { pairRing() }
        importKey.setOnClickListener { keyFile.launch(arrayOf("*/*")) }
        findViewById<Button>(R.id.restore).setOnClickListener { restore() }
        resetRing = findViewById(R.id.reset_ring)
        resetStatus = findViewById(R.id.reset_status)
        resetRing.setOnClickListener { confirmReset() }
        restoreData = findViewById(R.id.restore_data)
        dataStatus = findViewById(R.id.data_status)
        // Any type: phones disagree on what a `.sqlite` file is.
        restoreData.setOnClickListener { dataFile.launch(arrayOf("*/*")) }
        findViewById<Button>(R.id.connect).setOnClickListener { connect() }
        ModeStore.read(this).address?.let { findViewById<EditText>(R.id.server_address).setText(it) }
        done.setOnClickListener {
            startActivity(Intent(this, MainActivity::class.java))
            finish()
        }
        refresh()
    }

    override fun onDestroy() {
        io.shutdown()
        super.onDestroy()
    }

    /** Show what the engine already has: a ring, a key. */
    private fun refresh(): Unit = background(io, { RingStatus.parse(EngineClient(engine()).ring().orThrow().body) }) { r ->
        r.onSuccess { ring ->
            ring.address?.let { showRing(it) }
            setKeyButtons(enabled = ring.configured)
            done.isEnabled = ring.isSetUp
        }.onFailure { say(getString(R.string.engine_failed, it.message), error = true) }
    }

    private fun associate() {
        val cdm = getSystemService(CompanionDeviceManager::class.java)
            ?: return say(getString(R.string.setup_no_chooser), error = true)
        val filter = BluetoothLeDeviceFilter.Builder()
            .setNamePattern(Pattern.compile("^" + Pattern.quote(Ring.NAME_PREFIX) + ".*"))
            .build()
        val request = AssociationRequest.Builder().addDeviceFilter(filter).setSingleDevice(false).build()
        cdm.associate(
            request,
            object : CompanionDeviceManager.Callback() {
                @Deprecated("Android 12 and lower; on 13+ onAssociationPending calls it")
                override fun onDeviceFound(intentSender: IntentSender) {
                    chooser.launch(IntentSenderRequest.Builder(intentSender).build())
                }

                override fun onFailure(error: CharSequence?) = say(error?.toString() ?: "", error = true)
            },
            null,
        )
    }

    private fun useRing(address: String) {
        say(null)
        background(io, { EngineClient(engine()).putRing(address).orThrow() }) { r ->
            r.onSuccess {
                showRing(address)
                setKeyButtons(enabled = true)
            }.onFailure { say(it.message, error = true) }
        }
    }

    private fun pairRing() {
        say(getString(R.string.setup_working))
        setKeyButtons(enabled = false)
        background(io, {
            EngineHost.get(this).awaitRelay()
            EngineClient(engine()).pair().orThrow()
        }) { r ->
            setKeyButtons(enabled = true)
            r.onSuccess { reply ->
                val serial = runCatching { JSONObject(reply.body).getString("serial") }.getOrDefault("")
                say(getString(R.string.setup_paired, serial))
                done.isEnabled = true
            }.onFailure { say(it.message, error = true) }
        }
    }

    /** A reset can't be undone: ask before telling the ring. */
    private fun confirmReset() {
        AlertDialog.Builder(this)
            .setTitle(R.string.setup_reset_confirm_title)
            .setMessage(R.string.setup_reset_confirm)
            .setPositiveButton(R.string.setup_reset_confirm_yes) { _, _ -> resetRing() }
            .setNegativeButton(R.string.setup_reset_confirm_no, null)
            .show()
    }

    /** Tell the ring to reset, with its key if the engine has it, and say which it was. */
    private fun resetRing() {
        sayReset(getString(R.string.setup_reset_working))
        setKeyButtons(enabled = false)
        background(io, {
            EngineHost.get(this).awaitRelay()
            val reply = EngineClient(engine()).factoryReset().orThrow()
            JSONObject(reply.body).optBoolean("authenticated")
        }) { r ->
            setKeyButtons(enabled = true)
            r.onSuccess { authenticated ->
                sayReset(getString(if (authenticated) R.string.setup_reset_sent else R.string.setup_reset_sent_no_key))
            }.onFailure { sayReset(it.message, error = true) }
        }
    }

    private fun importKey(uri: Uri) {
        background(io, {
            val text = contentResolver.openInputStream(uri)?.use { input ->
                // A key file is 33 bytes; read no more than a little over that.
                input.bufferedReader().use { r -> CharArray(MAX_KEY_FILE).let { buf -> String(buf, 0, maxOf(0, r.read(buf))) } }
            } ?: ""
            val hex = Ring.keyHex(text) ?: return@background null
            EngineClient(engine()).putKey(hex).orThrow()
        }) { r ->
            r.onSuccess { reply ->
                if (reply == null) return@onSuccess say(getString(R.string.setup_bad_key), error = true)
                say(getString(R.string.setup_imported))
                done.isEnabled = true
            }.onFailure { say(it.message, error = true) }
        }
    }

    private fun restore() {
        val url = findViewById<EditText>(R.id.homeapi_url).text.toString().trim()
        if (url.isEmpty()) return
        say(getString(R.string.setup_working))
        background(io, {
            val reply = EngineClient(engine()).restoreFromHomeApi(url).orThrow()
            JSONObject(reply.body).optBoolean("key_restored")
        }) { r ->
            r.onSuccess { keyRestored ->
                say(getString(if (keyRestored) R.string.setup_restored else R.string.setup_restored_no_key))
                refresh()
            }.onFailure { say(it.message, error = true) }
        }
    }

    /** Send an exported database to the engine, which adds its records to its own. */
    private fun restoreData(uri: Uri) {
        sayData(getString(R.string.setup_data_working))
        restoreData.isEnabled = false
        background(io, {
            val export = contentResolver.openInputStream(uri) ?: return@background null
            export.use { EngineClient(engine()).importData(it) }
        }) { r ->
            restoreData.isEnabled = true
            r.onSuccess { reply ->
                when {
                    reply == null -> sayData(getString(R.string.setup_data_unreadable), error = true)
                    !reply.ok -> sayData(reply.error, error = true)
                    else -> {
                        val added = runCatching { JSONObject(reply.body).getLong("added") }.getOrDefault(0)
                        val count = NumberFormat.getIntegerInstance().format(added)
                        sayData(
                            when {
                                added == 0L -> getString(R.string.setup_data_nothing_new)
                                done.isEnabled -> getString(R.string.setup_data_restored_ready, count)
                                else -> getString(R.string.setup_data_restored, count)
                            },
                        )
                    }
                }
            }.onFailure { sayData(it.message, error = true) }
        }
    }

    /** Check the server and its token, then run on it: nothing is saved until it answers. */
    private fun connect() {
        val origin = Origin.parse(findViewById<EditText>(R.id.server_address).text.toString())
            ?: return say(getString(R.string.setup_server_bad_address), error = true)
        val token = findViewById<EditText>(R.id.server_token).text.toString().trim()
        if (token.isEmpty()) return
        say(getString(R.string.setup_server_checking))
        background(io, { ServerCheck.check(origin, token) }) { r ->
            when (val result = r.getOrElse { ServerCheck.Result.Unreachable(it.message ?: "") }) {
                ServerCheck.Result.Connected -> {
                    ModeStore.useServer(this, origin, token)
                    EngineHost.get(this).stop()
                    startActivity(
                        Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP),
                    )
                    finish()
                }
                ServerCheck.Result.WrongToken -> say(getString(R.string.setup_server_wrong_token), error = true)
                is ServerCheck.Result.Unreachable ->
                    say(getString(R.string.setup_server_unreachable, result.reason), error = true)
            }
        }
    }

    private fun showRing(address: String) {
        found.text = getString(R.string.setup_found, address)
        found.visibility = View.VISIBLE
    }

    /** What needs a ring to talk to: off until one is found, and while one of them runs. */
    private fun setKeyButtons(enabled: Boolean) {
        pair.isEnabled = enabled
        importKey.isEnabled = enabled
        resetRing.isEnabled = enabled
    }

    private fun say(message: String?, error: Boolean = false) {
        status.visibility = if (message.isNullOrBlank()) View.GONE else View.VISIBLE
        status.text = message
        status.setTextColor(getColor(if (error) R.color.openring_danger else R.color.openring_muted))
    }

    /** What became of a reset, said in its own card. */
    private fun sayReset(message: String?, error: Boolean = false) {
        resetStatus.visibility = if (message.isNullOrBlank()) View.GONE else View.VISIBLE
        resetStatus.text = message
        resetStatus.setTextColor(getColor(if (error) R.color.openring_danger else R.color.openring_muted))
    }

    /** What became of a restore, said in its own card: the page's status is a screen away. */
    private fun sayData(message: String?, error: Boolean = false) {
        dataStatus.visibility = if (message.isNullOrBlank()) View.GONE else View.VISIBLE
        dataStatus.text = message
        dataStatus.setTextColor(getColor(if (error) R.color.openring_danger else R.color.openring_muted))
    }

    private fun neededPermissions(): Array<String> = buildList {
        if (Build.VERSION.SDK_INT >= 31) add(Manifest.permission.BLUETOOTH_CONNECT)
        if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
    }.filter { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }.toTypedArray()

    companion object {
        private const val MAX_KEY_FILE = 4096

        /** The chosen ring's address: AssociationInfo on 13+, the device or scan result before. */
        @Suppress("DEPRECATION")
        fun chosenAddress(data: Intent): String? {
            if (Build.VERSION.SDK_INT >= 33) {
                data.getParcelableExtra(CompanionDeviceManager.EXTRA_ASSOCIATION, AssociationInfo::class.java)
                    ?.deviceMacAddress?.toString()?.let { return Ring.address(it) }
            }
            return when (val d = data.getParcelableExtra<android.os.Parcelable>(CompanionDeviceManager.EXTRA_DEVICE)) {
                is ScanResult -> Ring.address(d.device.address)
                is BluetoothDevice -> Ring.address(d.address)
                else -> null
            }
        }
    }
}
