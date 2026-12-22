import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "moe.encore.tracker"
    compileSdk = 35
    buildToolsVersion = "35.0.0"
    sourceSets["main"].assets.srcDir(rootProject.file("../assets"))

    defaultConfig {
        applicationId = "moe.encore.tracker"
        minSdk = 26
        targetSdk = 35
        versionCode = 12
        versionName = "1.0.11"
    }

    // Release signing comes from android/keystore.properties (git-ignored; the keystore lives outside the repo).
    val keystore = rootProject.file("keystore.properties")
    signingConfigs {
        if (keystore.exists()) {
            val props = Properties().apply { keystore.inputStream().use { load(it) } }
            create("release") {
                storeFile = file(props.getProperty("storeFile"))
                storePassword = props.getProperty("storePassword")
                keyAlias = props.getProperty("keyAlias")
                keyPassword = props.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("release")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlin {
        compilerOptions {
            jvmTarget.set(JvmTarget.JVM_17)
        }
    }

    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }
}

val checkTrackerLibrary = tasks.register("checkTrackerLibrary") {
    val tracker = layout.projectDirectory.file("src/main/jniLibs/arm64-v8a/libtracker.so")
    doLast {
        if (!tracker.asFile.exists()) {
            logger.warn("Tracker native library is missing: ${tracker.asFile.absolutePath}; continuing without it.")
        }
    }
}

tasks.matching { it.name == "preBuild" }.configureEach {
    dependsOn(checkTrackerLibrary)
}
