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
import android.widget.ScrollView
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import io.github.chinmay28.openring.core.EngineClient
import io.github.chinmay28.openring.core.AppMode
import io.github.chinmay28.openring.core.Origin
import io.github.chinmay28.openring.core.ServerCheck
import io.github.chinmay28.openring.core.Ring
import io.github.chinmay28.openring.core.SetupFlow
import io.github.chinmay28.openring.core.SetupFlow.Page
import org.json.JSONObject
import java.text.NumberFormat
import java.util.regex.Pattern

/**
 * The first screen. It opens on a welcome page with three ways in: set a
 * ring up, restore from a backup, or use a server. Each leads to pages with
 * one thing to do ([SetupFlow] says which page, and the way back).
 *
 * Setting a ring up is two steps: find it (Android's companion-device
 * chooser, which needs no location permission and lets the app reach the
 * ring from the background later), then give it a key — pair a new or
 * factory-reset ring, or import the key file `oura pair` wrote. A ring that
 * was set up before only pairs once it is reset: a page off the key's can
 * tell it to over Bluetooth (asked twice), and says how to reset it on its
 * charger when its key is lost.
 * Restoring brings back the data from an exported database (the engine
 * merges it, with or without a ring set up yet) and the ring from a HomeAPI
 * copy an earlier install made.
 * Or no ring on the phone at all: connect to a server (`openring serve`)
 * and show its pages ([AppMode.Server]).
 * Once the engine has a ring and its key the welcome page is the way into
 * the app.
 */
class SetupActivity : ComponentActivity() {
    private val io = Screens.io()
    private lateinit var flow: SetupFlow
    private lateinit var pages: Map<Page, View>
    private lateinit var find: Button
    private lateinit var pair: Button
    private lateinit var importKey: Button
    private lateinit var done: Button
    private lateinit var found: TextView
    private lateinit var restoreData: Button
    private lateinit var resetRing: Button

    /** What the engine has: the ring's address, and whether it has its key too. */
    private var ringAddress: String? = null
    private var setUp = false

    private val goBack = object : OnBackPressedCallback(false) {
        override fun handleOnBackPressed() = show(flow.back())
    }

    private val permissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { granted ->
        if (Build.VERSION.SDK_INT >= 31 && granted[Manifest.permission.BLUETOOTH_CONNECT] == false) {
            say(R.id.find_status, getString(R.string.setup_need_bluetooth), error = true)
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
        val root = Page.named(intent.getStringExtra(EXTRA_PAGE)) ?: Page.Welcome
        flow = SetupFlow.restore(savedInstanceState?.getString(STATE_FLOW), root)
        pages = mapOf(
            Page.Welcome to findViewById(R.id.page_welcome),
            Page.Find to findViewById(R.id.page_find),
            Page.Key to findViewById(R.id.page_key),
            Page.Reset to findViewById(R.id.page_reset),
            Page.Restore to findViewById(R.id.page_restore),
            Page.Server to findViewById(R.id.page_server),
        )
        find = findViewById(R.id.find)
        pair = findViewById(R.id.pair)
        importKey = findViewById(R.id.import_key)
        done = findViewById(R.id.done)
        found = findViewById(R.id.found)
        resetRing = findViewById(R.id.reset_ring)
        restoreData = findViewById(R.id.restore_data)
        Screens.footer(this)

        // The ways between the pages.
        onBackPressedDispatcher.addCallback(this, goBack)
        findViewById<View>(R.id.back).setOnClickListener { if (flow.canGoBack) show(flow.back()) else finish() }
        val start = View.OnClickListener { show(flow.setUp(ringFound = ringAddress != null)) }
        findViewById<Button>(R.id.start).setOnClickListener(start)
        findViewById<Button>(R.id.start_again).setOnClickListener(start)
        findViewById<Button>(R.id.coming_back).setOnClickListener { show(flow.open(Page.Restore)) }
        findViewById<Button>(R.id.use_server).setOnClickListener { show(flow.open(Page.Server)) }
        findViewById<Button>(R.id.find_another).setOnClickListener { show(flow.open(Page.Find)) }
        findViewById<Button>(R.id.wont_pair).setOnClickListener { show(flow.open(Page.Reset)) }
        done.setOnClickListener {
            startActivity(Intent(this, MainActivity::class.java))
            finish()
        }

        // What each page does.
        find.setOnClickListener { permissions.launch(neededPermissions()) }
        pair.setOnClickListener { pairRing() }
        importKey.setOnClickListener { keyFile.launch(arrayOf("*/*")) }
        resetRing.setOnClickListener { confirmReset() }
        // Any type: phones disagree on what a `.sqlite` file is.
        restoreData.setOnClickListener { dataFile.launch(arrayOf("*/*")) }
        findViewById<Button>(R.id.restore).setOnClickListener { restore() }
        findViewById<Button>(R.id.connect).setOnClickListener { connect() }
        ModeStore.read(this).address?.let { findViewById<EditText>(R.id.server_address).setText(it) }

        show(flow.page)
        refresh()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(STATE_FLOW, flow.save())
    }

    override fun onDestroy() {
        io.shutdown()
        super.onDestroy()
    }

    /** Show [page] alone, from its top, with the way back and its step above it. */
    private fun show(page: Page) {
        for ((p, view) in pages) view.visibility = if (p == page) View.VISIBLE else View.GONE
        findViewById<View>(R.id.header).visibility = if (page == Page.Welcome) View.GONE else View.VISIBLE
        findViewById<TextView>(R.id.step).text =
            page.step?.let { getString(R.string.setup_step, it, SetupFlow.STEPS) } ?: ""
        goBack.isEnabled = flow.canGoBack
        findViewById<ScrollView>(R.id.scroll).scrollTo(0, 0)
        if (page == Page.Welcome) showWelcome()
    }

    /** The welcome page: an invitation until a ring is set up, the way into the app after. */
    private fun showWelcome() {
        findViewById<TextView>(R.id.welcome_title).setText(if (setUp) R.string.setup_ready_title else R.string.app_name)
        findViewById<TextView>(R.id.welcome_body).text =
            if (setUp) getString(R.string.setup_ready_body, ringAddress ?: "") else getString(R.string.tagline)
        done.visibility = if (setUp) View.VISIBLE else View.GONE
        findViewById<View>(R.id.start).visibility = if (setUp) View.GONE else View.VISIBLE
        findViewById<View>(R.id.start_again).visibility = if (setUp) View.VISIBLE else View.GONE
    }

    /** Take in what the engine has: a ring, its key. */
    private fun know(ring: RingStatus) {
        ringAddress = ring.address ?: ringAddress
        setUp = ring.isSetUp
        ringAddress?.let { found.text = getString(R.string.setup_found, it) }
        setKeyButtons(enabled = ring.configured)
        if (flow.page == Page.Welcome) showWelcome()
    }

    /** Ask the engine what it has, then go on with [then]; a failure is said in [status]. */
    private fun refresh(status: Int = R.id.welcome_status, then: () -> Unit = {}): Unit =
        background(io, { RingStatus.parse(EngineClient(engine()).ring().orThrow().body) }) { r ->
            r.onSuccess { ring ->
                know(ring)
                then()
            }.onFailure { say(status, getString(R.string.engine_failed, it.message), error = true) }
        }

    /** The ring has its key: back to the welcome page, now the way into the app, saying [message]. */
    private fun ready(message: String) {
        setUp = true
        say(R.id.welcome_status, message)
        show(flow.home())
    }

    private fun associate() {
        val cdm = getSystemService(CompanionDeviceManager::class.java)
            ?: return say(R.id.find_status, getString(R.string.setup_no_chooser), error = true)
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

                override fun onFailure(error: CharSequence?) = say(R.id.find_status, error?.toString(), error = true)
            },
            null,
        )
    }

    /** The ring was picked: tell the engine, then on to its key. */
    private fun useRing(address: String) {
        say(R.id.find_status, null)
        background(io, { EngineClient(engine()).putRing(address).orThrow() }) { r ->
            r.onSuccess {
                ringAddress = address
                found.text = getString(R.string.setup_found, address)
                setKeyButtons(enabled = true)
                say(R.id.key_status, null)
                show(flow.open(Page.Key))
            }.onFailure { say(R.id.find_status, it.message, error = true) }
        }
    }

    private fun pairRing() {
        say(R.id.key_status, getString(R.string.setup_working))
        setKeyButtons(enabled = false)
        background(io, {
            EngineHost.get(this).awaitRelay()
            EngineClient(engine()).pair().orThrow()
        }) { r ->
            setKeyButtons(enabled = true)
            r.onSuccess { reply ->
                val serial = runCatching { JSONObject(reply.body).getString("serial") }.getOrDefault("")
                say(R.id.key_status, null)
                ready(getString(R.string.setup_paired, serial))
            }.onFailure { say(R.id.key_status, it.message, error = true) }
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
        say(R.id.reset_status, getString(R.string.setup_reset_working))
        setKeyButtons(enabled = false)
        background(io, {
            EngineHost.get(this).awaitRelay()
            val reply = EngineClient(engine()).factoryReset().orThrow()
            JSONObject(reply.body).optBoolean("authenticated")
        }) { r ->
            setKeyButtons(enabled = true)
            r.onSuccess { authenticated ->
                say(
                    R.id.reset_status,
                    getString(if (authenticated) R.string.setup_reset_sent else R.string.setup_reset_sent_no_key),
                )
            }.onFailure { say(R.id.reset_status, it.message, error = true) }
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
                if (reply == null) return@onSuccess say(R.id.key_status, getString(R.string.setup_bad_key), error = true)
                say(R.id.key_status, null)
                ready(getString(R.string.setup_imported))
            }.onFailure { say(R.id.key_status, it.message, error = true) }
        }
    }

    /** The ring's setup from a HomeAPI copy: with its key the ring is ready, without it the key is still to give. */
    private fun restore() {
        val url = findViewById<EditText>(R.id.homeapi_url).text.toString().trim()
        if (url.isEmpty()) return
        say(R.id.homeapi_status, getString(R.string.setup_homeapi_working))
        background(io, {
            val reply = EngineClient(engine()).restoreFromHomeApi(url).orThrow()
            JSONObject(reply.body).optBoolean("key_restored")
        }) { r ->
            r.onSuccess { keyRestored ->
                val message = getString(if (keyRestored) R.string.setup_restored else R.string.setup_restored_no_key)
                say(R.id.homeapi_status, message)
                refresh(R.id.homeapi_status) { if (setUp) ready(message) }
            }.onFailure { say(R.id.homeapi_status, it.message, error = true) }
        }
    }

    /** Send an exported database to the engine, which adds its records to its own. */
    private fun restoreData(uri: Uri) {
        say(R.id.data_status, getString(R.string.setup_data_working))
        restoreData.isEnabled = false
        background(io, {
            val export = contentResolver.openInputStream(uri) ?: return@background null
            export.use { EngineClient(engine()).importData(it) }
        }) { r ->
            restoreData.isEnabled = true
            r.onSuccess { reply ->
                when {
                    reply == null -> say(R.id.data_status, getString(R.string.setup_data_unreadable), error = true)
                    !reply.ok -> say(R.id.data_status, reply.error, error = true)
                    else -> {
                        val added = runCatching { JSONObject(reply.body).getLong("added") }.getOrDefault(0)
                        val count = NumberFormat.getIntegerInstance().format(added)
                        say(R.id.data_status, 
                            when {
                                added == 0L -> getString(R.string.setup_data_nothing_new)
                                setUp -> getString(R.string.setup_data_restored_ready, count)
                                else -> getString(R.string.setup_data_restored, count)
                            },
                        )
                    }
                }
            }.onFailure { say(R.id.data_status, it.message, error = true) }
        }
    }

    /** Check the server and its token, then run on it: nothing is saved until it answers. */
    private fun connect() {
        val origin = Origin.parse(findViewById<EditText>(R.id.server_address).text.toString())
            ?: return say(R.id.server_status, getString(R.string.setup_server_bad_address), error = true)
        val token = findViewById<EditText>(R.id.server_token).text.toString().trim()
        if (token.isEmpty()) return
        say(R.id.server_status, getString(R.string.setup_server_checking))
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
                ServerCheck.Result.WrongToken ->
                    say(R.id.server_status, getString(R.string.setup_server_wrong_token), error = true)
                is ServerCheck.Result.Unreachable ->
                    say(R.id.server_status, getString(R.string.setup_server_unreachable, result.reason), error = true)
            }
        }
    }

    /** What needs a ring to talk to: off until one is found, and while one of them runs. */
    private fun setKeyButtons(enabled: Boolean) {
        pair.isEnabled = enabled
        importKey.isEnabled = enabled
        resetRing.isEnabled = enabled
    }

    /** What became of something, said on its own page, in the [status] under it; nothing hides it. */
    private fun say(status: Int, message: String?, error: Boolean = false) {
        val view = findViewById<TextView>(status)
        view.visibility = if (message.isNullOrBlank()) View.GONE else View.VISIBLE
        view.text = message
        view.setTextColor(getColor(if (error) R.color.openring_danger else R.color.openring_muted))
    }

    private fun neededPermissions(): Array<String> = buildList {
        if (Build.VERSION.SDK_INT >= 31) add(Manifest.permission.BLUETOOTH_CONNECT)
        if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
    }.filter { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }.toTypedArray()

    companion object {
        /** An intent's extra naming the [Page] to open on (and leave from): "use a server" from Settings. */
        const val EXTRA_PAGE = "page"

        private const val STATE_FLOW = "flow"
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
