package io.github.chinmay28.openring.core

/**
 * The engine's database exports (`engine/src/export.rs`): the only files the
 * shell hands to the share sheet. Mirrors `export::is_name`, so nothing but an
 * export (no path, no other file of the data directory) ever leaves.
 */
object Exports {
    /** Where exports are, inside the engine's data directory. */
    const val DIR = "exports"

    /** What Android is told the file is. */
    const val MIME = "application/vnd.sqlite3"

    private val name = Regex("""openring-\d{4}-\d{2}-\d{2}\.sqlite""")

    fun isName(candidate: String): Boolean = name.matches(candidate)
}
