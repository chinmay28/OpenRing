package io.github.chinmay28.openring.core

import io.github.chinmay28.openring.core.EngineClient.Reply
import io.github.chinmay28.openring.core.SyncRunner.Outcome
import org.junit.Assert.assertEquals
import org.junit.Test

class SyncRunnerTest {
    private class Scripted(private val start: Reply, statuses: List<Reply>) : SyncRunner.Engine {
        private val statuses = ArrayDeque(statuses)
        var polls = 0
        override fun startSync() = start
        override fun syncStatus(): Reply {
            polls++
            return statuses.removeFirstOrNull() ?: Reply(200, RUNNING)
        }
    }

    private var clock = 0L
    private fun runner(engine: SyncRunner.Engine) =
        SyncRunner(engine, pollMillis = 1_000, sleep = { clock += it * 1_000_000 }, nanoTime = { clock })

    @Test
    fun waitsForTheSyncToSucceed() {
        val done = """{"state":"succeeded","progress":null,"error":null,"last_success":{"report":{"inserted":2}}}"""
        val engine = Scripted(Reply(202, RUNNING), listOf(Reply(200, RUNNING), Reply(200, RUNNING), Reply(200, done)))
        assertEquals(Outcome.Succeeded(done), runner(engine).run(60_000))
        assertEquals(3, engine.polls)
    }

    @Test
    fun joinsASyncAlreadyRunning() {
        val engine = Scripted(Reply(409, """{"error":"a sync is already running"}"""), listOf(Reply(200, """{"state":"succeeded"}""")))
        assertEquals(Outcome.Succeeded("""{"state":"succeeded"}"""), runner(engine).run(60_000))
    }

    @Test
    fun reportsTheEnginesReasonForAFailure() {
        val failed = """{"state":"failed","progress":null,"started_unix":1,"finished_unix":2,"error":"ring: timed out","last_success":null}"""
        assertEquals(Outcome.Failed("ring: timed out"), runner(Scripted(Reply(202, RUNNING), listOf(Reply(200, failed)))).run(60_000))
    }

    @Test
    fun aRefusedStartIsAFailure() {
        val engine = Scripted(Reply(400, """{"error":"no ring set up yet"}"""), emptyList())
        assertEquals(Outcome.Failed("no ring set up yet"), runner(engine).run(60_000))
        assertEquals(0, engine.polls)
    }

    @Test
    fun givesUpAtTheDeadline() {
        val engine = Scripted(Reply(202, RUNNING), emptyList())
        assertEquals(Outcome.TimedOut, runner(engine).run(5_000))
        assertEquals(6, engine.polls)
    }

    @Test
    fun anIdleEngineIsNotWaitedOn() {
        assertEquals(
            Outcome.Failed("the engine reports no sync"),
            runner(Scripted(Reply(202, RUNNING), listOf(Reply(200, """{"state":"idle"}""")))).run(60_000),
        )
    }

    companion object {
        const val RUNNING = """{"state":"running","progress":{"phase":"draining","events_synced":1,"bytes_left":9}}"""
    }
}
