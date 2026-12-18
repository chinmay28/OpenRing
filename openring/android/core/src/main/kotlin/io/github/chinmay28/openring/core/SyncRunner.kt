package io.github.chinmay28.openring.core

/**
 * One sync, start to finish, as background work needs it: start the
 * engine's sync (or join the one already running), then wait until it is no
 * longer running. The engine does the work; this only decides when it is
 * over and how it went.
 */
class SyncRunner(
    private val engine: Engine,
    private val pollMillis: Long = 1_000,
    private val sleep: (Long) -> Unit = Thread::sleep,
    private val nanoTime: () -> Long = System::nanoTime,
) {
    /** The two calls it makes; [EngineClient] is the real one. */
    interface Engine {
        /** 202 started, 409 already running. */
        fun startSync(): EngineClient.Reply
        fun syncStatus(): EngineClient.Reply
    }

    sealed interface Outcome {
        /** The sync succeeded; [status] is the engine's final status body. */
        data class Succeeded(val status: String) : Outcome

        /** It failed, with the engine's reason. Worth retrying later. */
        data class Failed(val reason: String) : Outcome

        /** Still running when time ran out. */
        data object TimedOut : Outcome
    }

    fun run(timeoutMillis: Long): Outcome {
        val start = engine.startSync()
        if (start.status != 202 && start.status != 409) return Outcome.Failed(start.error)
        val deadline = nanoTime() + timeoutMillis * 1_000_000
        while (true) {
            val status = engine.syncStatus()
            if (!status.ok) return Outcome.Failed(status.error)
            when (state(status.body)) {
                "running" -> {}
                "succeeded" -> return Outcome.Succeeded(status.body)
                "failed" -> return Outcome.Failed(errorOf(status.body) ?: "the sync failed")
                // Idle after a start means a sync came and went between our
                // calls without leaving a result: not something to wait on.
                else -> return Outcome.Failed("the engine reports no sync")
            }
            if (nanoTime() - deadline >= 0) return Outcome.TimedOut
            sleep(pollMillis)
        }
    }

    companion object {
        // The status object's own fields come first (serde keeps declaration
        // order), so the first "state" and "error" are the top-level ones.
        private val stateField = Regex("\"state\"\\s*:\\s*\"(\\w+)\"")
        private val errorField = Regex("\"error\"\\s*:\\s*\"((?:[^\"\\\\]|\\\\.)*)\"")

        fun state(body: String): String? = stateField.find(body)?.groupValues?.get(1)

        fun errorOf(body: String): String? = errorField.find(body)?.groupValues?.get(1)
    }
}
