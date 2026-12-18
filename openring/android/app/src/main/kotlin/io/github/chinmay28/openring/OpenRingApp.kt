package io.github.chinmay28.openring

import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import androidx.core.content.ContextCompat
import io.github.chinmay28.openring.core.AppMode

class OpenRingApp : Application() {
    override fun onCreate() {
        super.onCreate()
        SyncWorker.createChannel(this)
        BatteryNotifier.createChannel(this)
        SyncWorker.schedule(this)
        // The engine's zone is fixed at launch: a new zone means a new engine.
        ContextCompat.registerReceiver(
            this,
            object : BroadcastReceiver() {
                override fun onReceive(context: Context, intent: Intent) {
                    if (ModeStore.mode(context) is AppMode.Phone) EngineHost.get(context).restart()
                }
            },
            IntentFilter(Intent.ACTION_TIMEZONE_CHANGED),
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
    }
}
