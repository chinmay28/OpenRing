package io.github.chinmay28.openring

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.content.pm.ServiceInfo
import android.os.Build
import android.util.Log
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import io.github.chinmay28.openring.core.AppMode
import io.github.chinmay28.openring.core.SyncRunner
import io.github.chinmay28.openring.core.SyncSchedule
import java.util.concurrent.TimeUnit

/**
 * The background sync, on [SyncSchedule]'s plans (every few hours, and hourly
 * on the charger): start the engine if it isn't running, let the relay
 * attach, and run one sync to the end (or join the one already running). The drain
 * resumes at the stored cursor, so a sync the system kills loses nothing;
 * the next run picks it up.
 */
class SyncWorker(context: Context, params: WorkerParameters) : Worker(context, params) {

    override fun doWork(): Result {
        // On a server the phone keeps no ring of its own: nothing to sync.
        if (ModeStore.mode(applicationContext) is AppMode.Server) return Result.success()
        val host = EngineHost.get(applicationContext)
        return try {
            val client = host.client()
            val ring = RingStatus.parse(client.ring().orThrow().body)
            if (!ring.isSetUp) return Result.success() // nothing to sync yet
            // Keeps the process up while it talks to the ring. Android 14 refuses a
            // connectedDevice service without the Bluetooth grant; then the sync
            // still runs, only less protected from being killed.
            runCatching { setForegroundAsync(foregroundInfo()).get() }
                .onFailure { Log.w(TAG, "no foreground service for this sync", it) }
            if (!host.awaitRelay()) return Result.retry()
            when (val outcome = SyncRunner(client).run(SYNC_TIMEOUT_MS)) {
                is SyncRunner.Outcome.Succeeded -> {
                    // The sync brought the ring's battery with its events.
                    runCatching { BatteryNotifier.report(applicationContext, RingStatus.parse(client.ring().orThrow().body).batteryPercent) }
                        .onFailure { Log.w(TAG, "battery reading after sync", it) }
                    // The phone's steps, when shared (Health Connect may refuse a background read).
                    HealthSteps.push(applicationContext, client)
                    Result.success()
                }
                is SyncRunner.Outcome.Failed -> {
                    Log.w(TAG, "background sync failed: ${outcome.reason}")
                    Result.retry()
                }
                SyncRunner.Outcome.TimedOut -> Result.retry()
            }
        } catch (e: Exception) {
            Log.w(TAG, "background sync couldn't run", e)
            Result.retry()
        }
    }

    private fun foregroundInfo(): ForegroundInfo {
        val notification = Notification.Builder(applicationContext, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_notify_sync)
            .setContentTitle(applicationContext.getString(R.string.sync_notification))
            .setOngoing(true)
            .build()
        return if (Build.VERSION.SDK_INT >= 29) {
            ForegroundInfo(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } else {
            ForegroundInfo(NOTIFICATION_ID, notification)
        }
    }

    companion object {
        private const val TAG = "OpenRing"
        private const val CHANNEL = "sync"
        private const val NOTIFICATION_ID = 1
        private const val SYNC_TIMEOUT_MS = 8 * 60_000L

        fun createChannel(context: Context) {
            val channel = NotificationChannel(CHANNEL, context.getString(R.string.sync_channel), NotificationManager.IMPORTANCE_LOW)
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        }

        /** Every plan of [SyncSchedule]: idempotent, and KEEPs what is already scheduled. */
        fun schedule(context: Context) {
            val work = WorkManager.getInstance(context)
            for (plan in SyncSchedule.plans) {
                val constraints = Constraints.Builder()
                    .setRequiresCharging(plan.whileCharging)
                    .setRequiresBatteryNotLow(plan.batteryNotLow)
                    .build()
                val request = PeriodicWorkRequestBuilder<SyncWorker>(plan.everyMinutes, TimeUnit.MINUTES)
                    .setConstraints(constraints)
                    .build()
                work.enqueueUniquePeriodicWork(plan.name, ExistingPeriodicWorkPolicy.KEEP, request)
            }
        }
    }
}
