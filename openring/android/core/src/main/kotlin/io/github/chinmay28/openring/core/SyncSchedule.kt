package io.github.chinmay28.openring.core

/**
 * When the background sync runs: what `SyncWorker` hands WorkManager. A plain
 * list so the rules are tested here; `:app` only translates it.
 *
 * The names are a contract across app updates: WorkManager keeps a schedule
 * by its unique name with the KEEP policy, so renaming one would leave the old
 * schedule running beside a new one. Add plans; never rename or drop a name
 * (a retired plan is cancelled by name instead).
 */
data class SyncPlan(
    /** WorkManager's unique work name. */
    val name: String,
    val everyMinutes: Long,
    /** Only while the phone is charging. */
    val whileCharging: Boolean,
    /** Not while the battery is low. */
    val batteryNotLow: Boolean,
)

object SyncSchedule {
    /** WorkManager's shortest period. */
    const val MIN_MINUTES = 15L

    val plans: List<SyncPlan> = listOf(
        // The everyday schedule (the first, unchanged since the first release).
        SyncPlan("ring-sync", everyMinutes = 180, whileCharging = false, batteryNotLow = true),
        // On the charger, usually overnight beside the bed: hourly, so the
        // morning's night is there when the app opens.
        SyncPlan("ring-sync-charging", everyMinutes = 60, whileCharging = true, batteryNotLow = false),
    )
}
