package io.github.chinmay28.openring

import android.annotation.SuppressLint
import android.content.Intent
import androidx.core.net.toUri
import android.os.Bundle
import android.view.View
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.ProgressBar
import android.widget.TextView
import java.io.File
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.core.content.FileProvider
import io.github.chinmay28.openring.core.Endpoint
import io.github.chinmay28.openring.core.EngineClient
import io.github.chinmay28.openring.core.Exports
import io.github.chinmay28.openring.core.Pages

/**
 * The app's screens: the web client the engine serves, in a WebView that
 * carries the engine's cookie and shows nothing but the engine's pages
 * ([Pages]). Without a ring and key it hands over to the first screen.
 * The page reaches the shell through [Bridge], only for what a page cannot
 * do itself.
 */
class MainActivity : ComponentActivity() {
    private val io = Screens.io()
    private lateinit var web: WebView
    private lateinit var panel: View
    private lateinit var status: TextView
    private lateinit var retry: Button

    /** The engine the page was loaded from; a restarted engine has a new port and secret. */
    private var loaded: Endpoint? = null

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)
        web = findViewById(R.id.web)
        panel = findViewById(R.id.panel)
        status = findViewById(R.id.status)
        retry = findViewById(R.id.retry)
        retry.setOnClickListener { start() }

        web.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
        }
        web.webViewClient = Client()
        web.addJavascriptInterface(Bridge(), BRIDGE)
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (web.canGoBack()) {
                    web.goBack()
                } else {
                    isEnabled = false
                    onBackPressedDispatcher.onBackPressed()
                    isEnabled = true
                }
            }
        })
    }

    override fun onResume() {
        super.onResume()
        start()
    }

    override fun onDestroy() {
        io.shutdown()
        web.destroy()
        super.onDestroy()
    }

    /** Make sure an engine runs and the page is its; send a ring-less install to the first screen. */
    private fun start() {
        if (loaded == null) busy(getString(R.string.engine_starting))
        EngineHost.get(this).whenReady(onReady = { ep ->
            background(io, { RingStatus.parse(EngineClient(ep).ring().orThrow().body) }) { r ->
                r.onSuccess { ring ->
                    if (!ring.isSetUp) {
                        startActivity(Intent(this, SetupActivity::class.java))
                        finish()
                    } else if (ep != loaded) {
                        load(ep)
                    }
                }.onFailure { failed(it) }
            }
        }, onError = ::failed)
    }

    private fun load(ep: Endpoint) {
        val cookies = CookieManager.getInstance()
        cookies.setCookie(ep.baseUrl, ep.cookie)
        cookies.flush()
        loaded = ep
        web.clearHistory()
        web.loadUrl(ep.baseUrl + "/")
    }

    private fun busy(message: String) {
        panel.visibility = View.VISIBLE
        findViewById<ProgressBar>(R.id.progress).visibility = View.VISIBLE
        retry.visibility = View.GONE
        status.text = message
        status.setTextColor(getColor(R.color.openring_muted))
    }

    private fun failed(t: Throwable) {
        loaded = null
        web.visibility = View.INVISIBLE
        panel.visibility = View.VISIBLE
        findViewById<ProgressBar>(R.id.progress).visibility = View.GONE
        retry.visibility = View.VISIBLE
        status.text = getString(R.string.engine_failed, t.message ?: t.javaClass.simpleName)
        status.setTextColor(getColor(R.color.openring_danger))
    }

    private inner class Client : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val url = request.url.toString()
            val engine = loaded ?: return true
            if (Pages.isEngine(url, engine)) return false
            if (Pages.opensInBrowser(url)) {
                runCatching { startActivity(Intent(Intent.ACTION_VIEW, url.toUri())) }
            }
            return true
        }

        override fun onPageFinished(view: WebView, url: String?) {
            if (loaded != null && Pages.isEngine(url, loaded!!)) {
                web.visibility = View.VISIBLE
                panel.visibility = View.GONE
            }
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            // The engine went away under the page: start (or find) one again.
            if (request.isForMainFrame) failed(IllegalStateException(error.description.toString()))
        }
    }

    /**
     * `window.OpenRingNative` in the page. Calls arrive on a WebView thread;
     * each is moved to the main thread and answered only while the WebView
     * shows one of the engine's pages.
     */
    private inner class Bridge {
        private fun onPage(action: () -> Unit) = runOnUiThread {
            val engine = loaded
            if (engine != null && Pages.isEngine(web.url, engine)) action()
        }

        /** Set the ring up again: another ring, or a new key. */
        @JavascriptInterface
        fun openSetup() = onPage { startActivity(Intent(this@MainActivity, SetupActivity::class.java)) }

        /** The developer badge, full screen, as on the first screen. */
        @JavascriptInterface
        fun flashBadge() = onPage { DevBadge.flash(this@MainActivity) }

        /** Hand an export of the database to the share sheet. Only an export. */
        @JavascriptInterface
        fun shareExport(name: String) = onPage {
            if (!Exports.isName(name)) return@onPage
            val file = File(File(File(filesDir, EngineHost.ENGINE_DIR), Exports.DIR), name)
            if (!file.isFile) return@onPage
            val uri = FileProvider.getUriForFile(this@MainActivity, "$packageName.exports", file)
            val send = Intent(Intent.ACTION_SEND)
                .setType(Exports.MIME)
                .putExtra(Intent.EXTRA_STREAM, uri)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            startActivity(Intent.createChooser(send, getString(R.string.share_export)))
        }

    }

    private companion object {
        /** The bridge's name in the page; `web/src/native.ts` is its other half. */
        const val BRIDGE = "OpenRingNative"
    }
}
