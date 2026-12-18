import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// ABIs the Rust engine is built for (../scripts/build-android.sh): arm64-v8a
// is every current phone; x86_64 is emulators and ChromeOS.
val engineAbis = listOf("arm64-v8a", "x86_64")
val engineBinaries = engineAbis.map {
    layout.projectDirectory.file("src/main/jniLibs/$it/libopenring_engine.so").asFile
}

// Release signing comes from the environment (CI secrets); without it a
// release build is signed with the debug key.
val keystorePath: String? = System.getenv("OPENRING_KEYSTORE")

android {
    namespace = "io.github.chinmay28.openring"
    compileSdk = 36

    defaultConfig {
        applicationId = "io.github.chinmay28.openring"
        minSdk = 26
        targetSdk = 36
        // From ../scripts/version.mjs, passed in by build-android.sh: the
        // calendar version, its commit count (monotonic, as versionCode must
        // be) and the upstream open_oura commit it is built on.
        versionCode = (findProperty("openring.versionCode") as String?)?.toIntOrNull()?.coerceAtLeast(1) ?: 1
        versionName = (findProperty("openring.versionName") as String?) ?: "dev"
        buildConfigField("String", "UPSTREAM_REV", "\"${findProperty("openring.upstreamRev") ?: "unknown"}\"")
        ndk { abiFilters += engineAbis }
    }

    signingConfigs {
        if (keystorePath != null) {
            create("release") {
                storeFile = file(keystorePath)
                storePassword = System.getenv("OPENRING_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("OPENRING_KEY_ALIAS")
                keyPassword = System.getenv("OPENRING_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.getByName(if (keystorePath != null) "release" else "debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures { buildConfig = true }

    packaging {
        // The engine is an executable, not a library: Android only lets an app
        // exec files from its native library directory, and only extracts them
        // there when legacy packaging is on.
        jniLibs { useLegacyPackaging = true }
    }

    lint {
        // Lint can't see that the engine .so is an executable we exec.
        disable += "UnsafeDynamicallyLoadedCode"
    }
}

kotlin {
    compilerOptions { jvmTarget.set(JvmTarget.JVM_17) }
}

dependencies {
    implementation(project(":core"))
    implementation("androidx.core:core-ktx:1.16.0")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("androidx.work:work-runtime-ktx:2.10.2")
    // The phone's own step count, when the owner shares it (Apache-2.0).
    implementation("androidx.health.connect:connect-client:1.1.0")
    // Health Connect's client ships Guava (Apache-2.0); declared, so its
    // ListenableFuture (WorkManager's setForegroundAsync) is on the compile
    // classpath and the licence check lists it.
    implementation("com.google.guava:guava:31.1-android")

    testImplementation("junit:junit:4.13.2")
    // Android's org.json is a stub under JVM unit tests; the real one stands in.
    testImplementation("org.json:json:20250517")
}

val checkEngineBinaries by tasks.registering {
    description = "Fails early when the Rust engine hasn't been built into jniLibs."
    doLast {
        val missing = engineBinaries.filterNot { it.exists() }
        if (missing.isNotEmpty()) {
            throw GradleException(
                "Missing ${missing.joinToString()}: run ../scripts/build-android.sh, which cross-compiles the engine first.",
            )
        }
    }
}
tasks.named("preBuild") { dependsOn(checkEngineBinaries) }
