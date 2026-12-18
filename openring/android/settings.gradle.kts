pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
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
