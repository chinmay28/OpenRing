package io.github.chinmay28.openring

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.content.edit
import io.github.chinmay28.openring.core.BatteryAlerts

/**
 * Glue for [BatteryAlerts]: the last alerted threshold in the app's
 * preferences, and a notification on the "Ring battery" channel. Fed the
 * ring's battery after every sync (the reading comes with the sync's events).
 * An install from before this has no key: nothing alerted yet.
 */
object BatteryNotifier {
    private const val PREFS = "openring"
    private const val ALERTED = "battery_alerted"
    private const val CHANNEL = "battery"
    private const val NOTIFICATION_ID = 2

    fun createChannel(context: Context) {
        val channel = NotificationChannel(
            CHANNEL,
            context.getString(R.string.battery_channel),
            NotificationManager.IMPORTANCE_DEFAULT,
        )
        context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    }

    /** Synchronized: the worker and the activity may both report a reading. */
    @Synchronized
    fun report(context: Context, percent: Int?) {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val before = BatteryAlerts.State(prefs.getInt(ALERTED, 0).takeIf { it > 0 })
        val decision = BatteryAlerts.decide(percent, before)
        if (decision.state != before) prefs.edit { putInt(ALERTED, decision.state.alerted ?: 0) }
        val threshold = decision.notify ?: return
        val manager = context.getSystemService(NotificationManager::class.java)
        if (!manager.areNotificationsEnabled()) return
        val open = PendingIntent.getActivity(
            context, 0,
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = Notification.Builder(context, CHANNEL)
            .setSmallIcon(android.R.drawable.ic_lock_idle_low_battery)
            .setContentTitle(context.getString(R.string.battery_low_title, percent ?: threshold))
            .setContentText(context.getString(if (threshold <= 5) R.string.battery_low_critical else R.string.battery_low_text))
            .setContentIntent(open)
            .setAutoCancel(true)
            .build()
        manager.notify(NOTIFICATION_ID, notification)
    }
}
