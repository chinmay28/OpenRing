package io.github.chinmay28.openring.core

/**
 * The first screen's pages and the way between them: one thing to do on a
 * page, and a way back from each. It starts on its root (the welcome page,
 * or the server's when that is all that was asked for) and keeps the pages
 * walked through since, so "back" is always the page the owner came from.
 * Pure: the screen shows [page] and decides nothing.
 */
class SetupFlow private constructor(private val path: MutableList<Page>) {
    /** A page; [step] is its place among the [STEPS] of setting a ring up. */
    enum class Page(val step: Int? = null) {
        /** Where it starts: set a ring up, come back to an earlier install, or use a server. */
        Welcome,

        /** Pick the ring among those Android can see. */
        Find(1),

        /** Give the ring a key: pair it, or import its key file. */
        Key(2),

        /** A ring that won't pair: reset it. */
        Reset,

        /** Coming back: the data from an export, the ring from HomeAPI. */
        Restore,

        /** No ring on this phone: a server's pages. */
        Server,
        ;

        companion object {
            /** The page of that name, or null: what an intent or a saved state may hold. */
            fun named(name: String?): Page? = entries.firstOrNull { it.name == name }
        }
    }

    constructor(root: Page = Page.Welcome) : this(mutableListOf(root))

    /** The page to show. */
    val page: Page get() = path.last()

    /** Whether there is a page to go back to; without one, back leaves the screen. */
    val canGoBack: Boolean get() = path.size > 1

    /**
     * Go to [page]. A page already on the way here is gone back to, not
     * stacked again: finding another ring from the key page returns to the
     * key page once found, and back never shows a page twice.
     */
    fun open(page: Page): Page {
        val at = path.indexOf(page)
        if (at >= 0) {
            while (path.size > at + 1) path.removeAt(path.size - 1)
        } else {
            path.add(page)
        }
        return page
    }

    /** Start setting a ring up: its key, if a ring was found before; else find one. */
    fun setUp(ringFound: Boolean): Page = open(if (ringFound) Page.Key else Page.Find)

    /** The page before this one; at the root, stays (see [canGoBack]). */
    fun back(): Page {
        if (canGoBack) path.removeAt(path.size - 1)
        return page
    }

    /** Back to where it started: the ring is set up. */
    fun home(): Page = open(path.first())

    /** The way here, to keep across a rotation; read back by [restore]. */
    fun save(): String = path.joinToString(SEPARATOR) { it.name }

    companion object {
        /** How many numbered steps setting a ring up has. */
        const val STEPS = 2

        private const val SEPARATOR = ","

        /** The flow [save] wrote; anything else (nothing, another version's pages) starts at [root]. */
        fun restore(saved: String?, root: Page = Page.Welcome): SetupFlow {
            val pages = saved?.split(SEPARATOR)?.map { Page.named(it) }.orEmpty()
            val whole = pages.isNotEmpty() && pages.all { it != null } && pages.distinct().size == pages.size
            return if (whole) SetupFlow(pages.filterNotNull().toMutableList()) else SetupFlow(root)
        }
    }
}
