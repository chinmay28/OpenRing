package io.github.chinmay28.openring

import android.content.Context
import androidx.core.content.edit
import io.github.chinmay28.openring.core.AppMode
import io.github.chinmay28.openring.core.Origin

/**
 * Where the app runs ([AppMode.Saved]), in the app's preferences. Apart from
 * the engine's data: switching modes touches neither the engine's files nor
 * the saved server, so either way back finds everything as it was.
 * An install from before server mode has none of these keys: the phone.
 */
object ModeStore {
    private const val PREFS = "openring"
    private const val ON_SERVER = "on_server"
    private const val ADDRESS = "server_address"
    private const val TOKEN = "server_token"

    fun read(context: Context): AppMode.Saved {
        val p = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        return AppMode.Saved(p.getBoolean(ON_SERVER, false), p.getString(ADDRESS, null), p.getString(TOKEN, null))
    }

    /** Remember [origin] and its token, and run on it. */
    fun useServer(context: Context, origin: Origin, token: String) = edit(context) {
        putString(ADDRESS, origin.base)
        putString(TOKEN, token)
        putBoolean(ON_SERVER, true)
    }

    /** Run on the saved server (true) or on the phone (false). */
    fun setOnServer(context: Context, onServer: Boolean) = edit(context) { putBoolean(ON_SERVER, onServer) }

    fun mode(context: Context): AppMode = read(context).mode

    private fun edit(context: Context, block: android.content.SharedPreferences.Editor.() -> Unit) =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit(action = block)
}
