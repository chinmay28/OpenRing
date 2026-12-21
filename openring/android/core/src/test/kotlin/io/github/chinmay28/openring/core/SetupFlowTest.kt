package io.github.chinmay28.openring.core

import io.github.chinmay28.openring.core.SetupFlow.Page
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SetupFlowTest {
    @Test
    fun startsOnTheWelcomePageWithNowhereToGoBackTo() {
        val flow = SetupFlow()
        assertEquals(Page.Welcome, flow.page)
        assertFalse(flow.canGoBack)
        assertEquals(Page.Welcome, flow.back())
    }

    @Test
    fun settingARingUpIsFindThenKey() {
        val flow = SetupFlow()
        assertEquals(Page.Find, flow.setUp(ringFound = false))
        assertEquals(Page.Key, flow.open(Page.Key))
        assertEquals(Page.Find, flow.back())
        assertEquals(Page.Welcome, flow.back())
        assertFalse(flow.canGoBack)
    }

    @Test
    fun aRingFoundBeforeGoesStraightToItsKey() {
        val flow = SetupFlow()
        assertEquals(Page.Key, flow.setUp(ringFound = true))
        assertEquals(Page.Welcome, flow.back())
    }

    /** Key → Find (another ring) → found: the key page again, and back skips the detour. */
    @Test
    fun findingAnotherRingReturnsToTheKeyPage() {
        val flow = SetupFlow()
        flow.setUp(ringFound = true)
        assertEquals(Page.Find, flow.open(Page.Find))
        assertEquals(Page.Key, flow.open(Page.Key))
        assertEquals(Page.Welcome, flow.back())
    }

    @Test
    fun aResetIsADetourFromTheKeyPage() {
        val flow = SetupFlow()
        flow.setUp(ringFound = false)
        flow.open(Page.Key)
        assertEquals(Page.Reset, flow.open(Page.Reset))
        assertTrue(flow.canGoBack)
        assertEquals(Page.Key, flow.back())
    }

    @Test
    fun homeIsWhereItStartedFromAnywhere() {
        val flow = SetupFlow()
        flow.setUp(ringFound = false)
        flow.open(Page.Key)
        flow.open(Page.Reset)
        assertEquals(Page.Welcome, flow.home())
        assertFalse(flow.canGoBack)

        val server = SetupFlow(Page.Server)
        assertEquals(Page.Server, server.home())
        assertFalse(server.canGoBack)
    }

    @Test
    fun onlyFindingAndTheKeyAreNumberedSteps() {
        assertEquals(1, Page.Find.step)
        assertEquals(2, Page.Key.step)
        assertEquals(SetupFlow.STEPS, Page.entries.mapNotNull { it.step }.max())
        for (page in listOf(Page.Welcome, Page.Reset, Page.Restore, Page.Server)) assertNull(page.name, page.step)
    }

    @Test
    fun theWayHereSurvivesARotation() {
        val flow = SetupFlow()
        flow.setUp(ringFound = false)
        flow.open(Page.Key)
        flow.open(Page.Reset)

        val again = SetupFlow.restore(flow.save())
        assertEquals(Page.Reset, again.page)
        assertEquals(Page.Key, again.back())
        assertEquals(Page.Find, again.back())
        assertEquals(Page.Welcome, again.back())
        assertFalse(again.canGoBack)
    }

    @Test
    fun aSavedWayThatCannotBeReadStartsOver() {
        for (bad in listOf(null, "", "Welcome,Nowhere", "Welcome,,Key", "Find,Find")) {
            val flow = SetupFlow.restore(bad, root = Page.Server)
            assertEquals(bad, Page.Server, flow.page)
            assertFalse(bad, flow.canGoBack)
        }
    }

    @Test
    fun aPageIsNamedByAnIntent() {
        assertEquals(Page.Server, Page.named("Server"))
        assertNull(Page.named("server"))
        assertNull(Page.named(null))
    }
}
