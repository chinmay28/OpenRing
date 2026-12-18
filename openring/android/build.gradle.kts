// The Android shell around Open Ring's on-device engine (the Rust crate in
// ../engine). Build it with ../scripts/build-android.sh, which cross-compiles
// the engine into app/src/main/jniLibs first. See README.md.
plugins {
    id("com.android.application") version "8.11.1" apply false
    id("org.jetbrains.kotlin.android") version "2.2.0" apply false
    id("org.jetbrains.kotlin.jvm") version "2.2.0" apply false
}
