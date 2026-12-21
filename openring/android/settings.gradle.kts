// Maven Central answers shared addresses (CI runners) with 429, too many
// requests, for minutes at a time, which cost a release its APK. Its
// packages are asked of Google's mirror of it first; Maven Central itself
// stays, for anything the mirror doesn't have yet. (The address is written
// twice: `pluginManagement` is evaluated on its own and sees no value
// declared outside it.)
pluginManagement {
    repositories {
        google()
        maven("https://maven-central.storage-download.googleapis.com/maven2/") { name = "MavenCentralMirror" }
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        maven("https://maven-central.storage-download.googleapis.com/maven2/") { name = "MavenCentralMirror" }
        mavenCentral()
    }
}

rootProject.name = "OpenRing"
// :core is plain Kotlin (the relay, the launcher contract, the engine client;
// JVM-tested); :app is the Android shell around it and needs the Android SDK.
// -PcoreOnly leaves :app out, for a machine without one.
include(":core")
if (!providers.gradleProperty("coreOnly").isPresent) {
    include(":app")
}
