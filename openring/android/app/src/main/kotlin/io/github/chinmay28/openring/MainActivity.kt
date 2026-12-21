package io.github.chinmay28.openring

import android.annotation.SuppressLint
import android.app.DownloadManager
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.webkit.URLUtil
import android.widget.Toast
import androidx.core.net.toUri
import android.os.Bundle
import android.view.View
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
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
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.FileProvider
import androidx.health.connect.client.PermissionController
import io.github.chinmay28.openring.core.AppMode
import io.github.chinmay28.openring.core.Endpoint
import io.github.chinmay28.openring.core.EngineClient
import io.github.chinmay28.openring.core.Exports
import io.github.chinmay28.openring.core.Pages
import io.github.chinmay28.openring.core.SetupFlow

/**
 * The app's screens: the web client the engine serves, in a WebView that
 * carries the engine's cookie and shows nothing but the engine's pages
 * ([Pages]). Without a ring and key it hands over to the first screen.
 * On a server ([AppMode.Server]) it shows the server's own pages instead,
 * locked to its origin, and no engine runs on the phone.
 * The page reaches the shell through [Bridge], only for what a page cannot
 * do itself.
 */
class MainActivity : ComponentActivity() {
    private val io = Screens.io()
    private lateinit var web: WebView
    private lateinit var panel: View
    private lateinit var status: TextView
    private lateinit var retry: Button
    private lateinit var usePhone: Button

    /** The engine the page was loaded from; a restarted engine has a new port and secret. */
    private var loaded: Endpoint? = null

    /** The server the page was loaded from, when the app runs on one. */
    private var server: AppMode.Server? = null

    /** Health Connect's permission screen, for sharing the phone's steps. */
    private val askSteps = registerForActivityResult(PermissionController.createRequestPermissionResultContract()) { granted ->
        // Any kind allowed is enough to share it; the rest can be allowed later.
        if (granted.any { it in HealthSteps.PERMISSIONS }) {
            HealthSteps.setEnabled(this, true)
            pushSteps()
        }
        nativeChanged()
    }

    /** The export Android's "save to" screen is open for. */
    private var saving: String? = null

    /** Where on the phone an export goes: the owner picks, the shell copies it there. */
    private val saveAs = registerForActivityResult(ActivityResultContracts.CreateDocument(Exports.SAVE_MIME)) { to ->
        val file = saving?.let(::exportFile)
        saving = null
        if (to == null || file == null) return@registerForActivityResult
        background(io, {
            // "wt": a file picked to be replaced is cut to the new one's length.
            (contentResolver.openOutputStream(to, "wt") ?: error("nothing to write to")).use { out ->
                file.inputStream().use { it.copyTo(out) }
            }
        }) { r ->
            val said = r.fold(
                { getString(R.string.export_saved, file.name) },
                { getString(R.string.export_save_failed, it.message ?: it.javaClass.simpleName) },
            )
            Toast.makeText(this, said, Toast.LENGTH_LONG).show()
        }
    }

    /** The page's file field, waiting for the owner to pick a file. */
    private var picking: ValueCallback<Array<Uri>>? = null

    /** Android's file picker, for a page's file field (restoring from an export). */
    private val pick = registerForActivityResult(ActivityResultContracts.OpenDocument()) { picked ->
        picking?.onReceiveValue(picked?.let { arrayOf(it) })
        picking = null
    }

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        saving = savedInstanceState?.getString(SAVING)
        setContentView(R.layout.activity_main)
        web = findViewById(R.id.web)
        panel = findViewById(R.id.panel)
        status = findViewById(R.id.status)
        retry = findViewById(R.id.retry)
        retry.setOnClickListener { start() }
        usePhone = findViewById(R.id.use_phone)
        usePhone.setOnClickListener { toPhone() }

        web.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
        }
        web.webViewClient = Client()
        web.webChromeClient = Chrome()
        web.addJavascriptInterface(Bridge(), BRIDGE)
        // The engine's exports are saved or shared by the bridge; a server's
        // are downloads, carrying the page's cookie.
        web.setDownloadListener { url, _, disposition, mime, _ -> download(url, disposition, mime) }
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

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(SAVING, saving)
    }

    /** The engine's export called [name], if it is one and there. Nothing else leaves. */
    private fun exportFile(name: String): File? {
        if (!Exports.isName(name)) return null
        return File(File(File(filesDir, EngineHost.ENGINE_DIR), Exports.DIR), name).takeIf { it.isFile }
    }

    override fun onDestroy() {
        io.shutdown()
        web.destroy()
        super.onDestroy()
    }

    /** Show the pages of wherever the app runs now. */
    private fun start() {
        when (val mode = ModeStore.mode(this)) {
            is AppMode.Server -> startServer(mode)
            AppMode.Phone -> startPhone()
        }
    }

    /** A server's pages: its login sets the page's cookie. Nothing runs on the phone. */
    private fun startServer(mode: AppMode.Server) {
        loaded = null
        EngineHost.get(this).stop()
        if (mode == server) return
        busy(getString(R.string.server_connecting, mode.origin.base))
        server = mode
        web.clearHistory()
        web.loadUrl(mode.origin.loginUrl(mode.token))
    }

    /** Make sure an engine runs and the page is its; send a ring-less install to the first screen. */
    private fun startPhone() {
        server = null
        if (loaded == null) busy(getString(R.string.engine_starting))
        EngineHost.get(this).whenReady(onReady = { ep ->
            background(io, { RingStatus.parse(EngineClient(ep).ring().orThrow().body) }) { r ->
                r.onSuccess { ring ->
                    if (ring.isSetUp) {
                        BatteryNotifier.report(this, ring.batteryPercent)
                        pushSteps()
                    }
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

    /** Send the phone's new hours of steps to the engine, when shared. */
    private fun pushSteps() {
        if (!HealthSteps.enabled(this) || server != null) return
        background(io, { HealthSteps.push(this, EngineClient(engine())) }) { }
    }

    /** Tell the page something the shell holds changed (`NATIVE_EVENT` in `native.ts`). */
    private fun nativeChanged() {
        web.evaluateJavascript("window.dispatchEvent(new Event('openring-native'))", null)
    }

    /** Whether [url] is a page of wherever the app runs now. */
    private fun isOurs(url: String?): Boolean {
        server?.let { return it.origin.contains(url) }
        return loaded?.let { Pages.isEngine(url, it) } ?: false
    }

    /** Back to the phone: its engine, its ring (or the first screen, without one). */
    private fun toPhone() {
        ModeStore.setOnServer(this, false)
        server = null
        loaded = null
        start()
    }

    /** To the saved server. */
    private fun toServer() {
        ModeStore.setOnServer(this, true)
        start()
    }

    private fun download(url: String, disposition: String?, mime: String?) {
        val on = server ?: return
        if (!on.origin.contains(url)) return
        val name = URLUtil.guessFileName(url, disposition, mime)
        val request = DownloadManager.Request(url.toUri())
            .addRequestHeader("Cookie", CookieManager.getInstance().getCookie(url) ?: "")
            .setMimeType(mime)
            .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
            .apply {
                // Downloads/ needs no permission from Android 10; before, the app's own folder.
                if (Build.VERSION.SDK_INT >= 29) {
                    setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, name)
                } else {
                    setDestinationInExternalFilesDir(this@MainActivity, Environment.DIRECTORY_DOWNLOADS, name)
                }
            }
        getSystemService(DownloadManager::class.java)?.enqueue(request)
        Toast.makeText(this, getString(R.string.download_started, name), Toast.LENGTH_SHORT).show()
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
        usePhone.visibility = View.GONE
        status.text = message
        status.setTextColor(getColor(R.color.openring_muted))
    }

    private fun failed(t: Throwable) {
        val on = server
        loaded = null
        server = null
        web.visibility = View.INVISIBLE
        panel.visibility = View.VISIBLE
        findViewById<ProgressBar>(R.id.progress).visibility = View.GONE
        retry.visibility = View.VISIBLE
        usePhone.visibility = if (on != null) View.VISIBLE else View.GONE
        val reason = t.message ?: t.javaClass.simpleName
        status.text = if (on != null) {
            getString(R.string.server_failed, on.origin.base, reason)
        } else {
            getString(R.string.engine_failed, reason)
        }
        status.setTextColor(getColor(R.color.openring_danger))
    }

    private inner class Client : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val url = request.url.toString()
            if (isOurs(url)) return false
            if (Pages.opensInBrowser(url)) {
                runCatching { startActivity(Intent(Intent.ACTION_VIEW, url.toUri())) }
            }
            return true
        }

        override fun onPageFinished(view: WebView, url: String?) {
            if (isOurs(url)) {
                web.visibility = View.VISIBLE
                panel.visibility = View.GONE
            }
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            // The engine (or the server) went away under the page: start (or find) one again.
            if (request.isForMainFrame) failed(IllegalStateException(error.description.toString()))
        }
    }

    /** A file field in one of our pages opens Android's file picker; nothing else gets one. */
    private inner class Chrome : WebChromeClient() {
        override fun onShowFileChooser(view: WebView, callback: ValueCallback<Array<Uri>>, params: FileChooserParams): Boolean {
            if (!isOurs(view.url)) return false
            picking?.onReceiveValue(null)
            picking = callback
            return try {
                // Any type: phones disagree on what a `.sqlite` file is.
                pick.launch(arrayOf("*/*"))
                true
            } catch (_: ActivityNotFoundException) {
                picking = null
                false
            }
        }
    }

    /**
     * `window.OpenRingNative` in the page. Calls arrive on a WebView thread;
     * each is moved to the main thread and answered only while the WebView
     * shows one of the engine's pages, or the server's when on one.
     */
    private inner class Bridge {
        private fun onPage(action: () -> Unit) = runOnUiThread {
            if (isOurs(web.url)) action()
        }

        /** Where the app runs: "phone" or "server". Synchronous, and only that. */
        @JavascriptInterface
        fun appMode(): String = if (ModeStore.mode(this@MainActivity) is AppMode.Server) "server" else "phone"

        /** Switch between the phone and the server; with no server saved, ask for one. */
        @JavascriptInterface
        fun switchMode() = onPage {
            when (ModeStore.read(this@MainActivity).switch) {
                AppMode.Switch.ToPhone -> toPhone()
                AppMode.Switch.ToServer -> toServer()
                AppMode.Switch.AskForServer -> startActivity(
                    Intent(this@MainActivity, SetupActivity::class.java)
                        .putExtra(SetupActivity.EXTRA_PAGE, SetupFlow.Page.Server.name),
                )
            }
        }

        /** Set the ring up again: another ring, or a new key. */
        @JavascriptInterface
        fun openSetup() = onPage { startActivity(Intent(this@MainActivity, SetupActivity::class.java)) }

        /** The developer badge, full screen, as on the first screen. */
        @JavascriptInterface
        fun flashBadge() = onPage { DevBadge.flash(this@MainActivity) }

        /** Whether the phone's step count is shared: unavailable, off or on. Synchronous. */
        @JavascriptInterface
        fun phoneSteps(): String = HealthSteps.state(this@MainActivity)

        /** Share the phone's steps (Health Connect asks first) or stop and forget them. */
        @JavascriptInterface
        fun setPhoneSteps(on: Boolean) = onPage {
            val activity = this@MainActivity
            if (server != null || !HealthSteps.available(activity)) return@onPage
            if (!on) {
                background(io, { HealthSteps.stop(activity, EngineClient(engine())) }) { nativeChanged() }
                return@onPage
            }
            background(io, { HealthSteps.allowed(activity).isNotEmpty() }) { r ->
                if (r.getOrDefault(false)) {
                    HealthSteps.setEnabled(activity, true)
                    pushSteps()
                    nativeChanged()
                } else {
                    askSteps.launch(HealthSteps.PERMISSIONS)
                }
            }
        }

        /** Which kinds Health Connect allows, as JSON (`{"steps":true,…}`). */
        @JavascriptInterface
        fun healthAccess(): String = HealthSteps.accessJson(this@MainActivity)

        /** Ask Health Connect for every kind not allowed yet. */
        @JavascriptInterface
        fun askHealth() = onPage {
            if (server == null && HealthSteps.available(this@MainActivity)) askSteps.launch(HealthSteps.PERMISSIONS)
        }

        /** Hand an export of the database to the share sheet. Only an export. */
        @JavascriptInterface
        fun shareExport(name: String) = onPage {
            val file = exportFile(name) ?: return@onPage
            val uri = FileProvider.getUriForFile(this@MainActivity, "$packageName.exports", file)
            val send = Intent(Intent.ACTION_SEND)
                .setType(Exports.MIME)
                .putExtra(Intent.EXTRA_STREAM, uri)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            startActivity(Intent.createChooser(send, getString(R.string.share_export)))
        }

        /** Save an export of the database where the owner picks, on the phone. Only an export. */
        @JavascriptInterface
        fun saveExport(name: String) = onPage {
            if (server != null || exportFile(name) == null) return@onPage
            saving = name
            try {
                saveAs.launch(name)
            } catch (_: ActivityNotFoundException) {
                saving = null
                Toast.makeText(this@MainActivity, R.string.export_no_file_app, Toast.LENGTH_LONG).show()
            }
        }

    }

    private companion object {
        /** The bridge's name in the page; `web/src/native.ts` is its other half. */
        const val BRIDGE = "OpenRingNative"

        /** The export being saved, kept across a recreated activity. */
        const val SAVING = "saving"
    }
}
