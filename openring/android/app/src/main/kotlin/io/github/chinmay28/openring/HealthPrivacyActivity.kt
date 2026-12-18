package io.github.chinmay28.openring

import android.os.Bundle
import android.widget.ScrollView
import android.widget.TextView
import androidx.activity.ComponentActivity

/**
 * What Open Ring does with Health Connect's steps, shown where Health
 * Connect asks for it (its permission screen links here). Health Connect
 * refuses to ask for a permission without one.
 */
class HealthPrivacyActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        title = getString(R.string.health_privacy_title)
        val pad = (24 * resources.displayMetrics.density).toInt()
        val text = TextView(this).apply {
            setText(R.string.health_privacy_text)
            setPadding(pad, pad, pad, pad)
            textSize = 16f
        }
        setContentView(ScrollView(this).apply { addView(text) })
    }
}
