package io.github.chinmay28.openring

import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.format.DateUtils
import android.view.LayoutInflater
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import androidx.activity.ComponentActivity
import io.github.chinmay28.openring.core.EngineClient

/**
 * The ring screen: what the engine knows about the ring, and Sync now.
 * Phase 3 puts the web dashboard here, in a WebView; this stays the shell's
 * view of the ring until then. Without a ring and key, it hands over to the
 * first screen.
 */
class MainActivity : ComponentActivity() {
    private val io = Screens.io()
    private val main = Handler(Looper.getMainLooper())
    private lateinit var facts: LinearLayout
    private lateinit var status: TextView
    private lateinit var sync: Button
    private var resumed = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)
        facts = findViewById(R.id.facts)
        status = findViewById(R.id.status)
        sync = findViewById(R.id.sync)
        Screens.footer(this)
        sync.setOnClickListener { startSync() }
        findViewById<Button>(R.id.setup).setOnClickListener { startActivity(Intent(this, SetupActivity::class.java)) }
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        refresh()
    }

    override fun onPause() {
        resumed = false
        main.removeCallbacksAndMessages(null)
        super.onPause()
    }

    override fun onDestroy() {
        io.shutdown()
        super.onDestroy()
    }

    private fun refresh(): Unit = background(io, { RingStatus.parse(EngineClient(engine()).ring().orThrow().body) }) { r ->
        r.onSuccess(::show).onFailure {
            say(getString(R.string.engine_failed, it.message), error = true)
            sync.text = getString(R.string.retry)
            sync.isEnabled = true
            sync.setOnClickListener { refresh() }
        }
    }

    private fun startSync() {
        sync.isEnabled = false
        background(io, {
            EngineHost.get(this).awaitRelay()
            EngineClient(engine()).startSync()
        }) { refresh() }
    }

    private fun show(ring: RingStatus) {
        if (!ring.isSetUp) {
            startActivity(Intent(this, SetupActivity::class.java))
            finish()
            return
        }
        val unknown = getString(R.string.ring_unknown)
        facts.removeAllViews()
        fact(R.string.ring_serial, ring.serial ?: unknown)
        fact(R.string.ring_firmware, ring.firmware ?: unknown)
        fact(R.string.ring_battery, ring.batteryPercent?.let { "$it%" } ?: unknown)
        fact(
            R.string.ring_last_sync,
            ring.lastSyncUnix?.let { DateUtils.getRelativeTimeSpanString(it * 1000).toString() } ?: getString(R.string.ring_never),
        )
        fact(R.string.ring_events, "%,d".format(ring.events))

        val s = ring.sync
        sync.text = getString(R.string.sync_now)
        sync.setOnClickListener { startSync() }
        sync.isEnabled = !s.running
        when {
            s.running -> {
                say(getString(R.string.sync_running, listOfNotNull(s.phase, s.eventsSynced?.toString()).joinToString(" · ")))
                if (resumed) main.postDelayed({ refresh() }, POLL_MS)
            }
            s.state == "failed" -> say(getString(R.string.sync_failed, s.error ?: ""), error = true)
            s.state == "succeeded" && s.lastInserted != null -> say(getString(R.string.sync_done, s.lastInserted))
            else -> say(null)
        }
    }

    private fun fact(label: Int, value: String) {
        val row = LayoutInflater.from(this).inflate(R.layout.fact, facts, false)
        row.findViewById<TextView>(R.id.label).setText(label)
        row.findViewById<TextView>(R.id.value).text = value
        facts.addView(row)
    }

    private fun say(message: String?, error: Boolean = false) {
        status.visibility = if (message.isNullOrBlank()) View.GONE else View.VISIBLE
        status.text = message
        status.setTextColor(getColor(if (error) R.color.openring_danger else R.color.openring_muted))
    }

    companion object {
        private const val POLL_MS = 1_000L
    }
}
