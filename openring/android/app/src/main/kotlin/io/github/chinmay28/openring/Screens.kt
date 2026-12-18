package io.github.chinmay28.openring

import android.app.Activity
import android.view.View
import android.widget.TextView
import io.github.chinmay28.openring.core.Endpoint
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/** What both screens share: the footer, and running engine calls off the main thread. */
internal object Screens {
    fun footer(activity: Activity) {
        val badge = activity.findViewById<View>(R.id.dev_badge)
        DevBadge.circle(badge)
        badge.setOnClickListener { DevBadge.flash(activity) }
        activity.findViewById<TextView>(R.id.version).text =
            activity.getString(R.string.version, "v${BuildConfig.VERSION_NAME}", BuildConfig.UPSTREAM_REV.take(7))
    }

    fun io(): ExecutorService = Executors.newSingleThreadExecutor { r -> Thread(r, "screen-io") }
}

/** Run [work] on [io], then [done] on the main thread with its result (or its failure). */
internal fun <T> Activity.background(io: ExecutorService, work: () -> T, done: (Result<T>) -> Unit) {
    io.execute {
        val result = runCatching(work)
        runOnUiThread { if (!isDestroyed) done(result) }
    }
}

/** The engine's endpoint, started if need be; for background threads. */
internal fun Activity.engine(): Endpoint = EngineHost.get(this).awaitReady()
