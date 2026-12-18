import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// :core is plain Kotlin: the relay state machine and its wire format, the
// launcher contract, the engine's HTTP client. No Android in it, so its tests
// run on any JVM (./gradlew --no-daemon -PcoreOnly :core:test).
plugins {
    id("org.jetbrains.kotlin.jvm")
}

java {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
}

kotlin {
    compilerOptions { jvmTarget.set(JvmTarget.JVM_17) }
}

dependencies {
    // The relay's WebSocket (Apache-2.0).
    api("com.squareup.okhttp3:okhttp:4.12.0")
    testImplementation("junit:junit:4.13.2")
    testImplementation("com.squareup.okhttp3:mockwebserver:4.12.0")
}

// RealEngineTest drives the host-built engine when one is there
// (cargo build in ../engine; the path can be overridden).
tasks.test {
    systemProperty(
        "openring.engineBinary",
        providers.gradleProperty("openring.engineBinary")
            .getOrElse(rootDir.resolve("../target/debug/openring-engine").canonicalPath),
    )
}
