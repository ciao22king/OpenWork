import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

val signingPropertiesFile = rootProject.file("signing/release.properties")
val signingProperties = Properties().apply {
    if (signingPropertiesFile.exists()) {
        signingPropertiesFile.inputStream().use { load(it) }
    }
}

// The F-Droid flavor is built without the repository release key: F-Droid
// signs the APK with its own key. GitHub release tasks keep the release key.
val buildingFdroid = gradle.startParameter.taskNames.any {
    it.contains("Fdroid", ignoreCase = true)
}

android {
    compileSdk = 37
    namespace = "dev.openwork.launcher"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "dev.openwork.launcher"
        minSdk = 24
        targetSdk = 37
        versionCode = 3
        versionName = "0.0.3"
    }
    signingConfigs {
        if (signingPropertiesFile.exists()) {
            create("release") {
                val store = signingProperties.getProperty("storeFile")
                storeFile = rootProject.file("signing/$store")
                storeType = signingProperties.getProperty("storeType", "PKCS12")
                storePassword = signingProperties.getProperty("storePassword")
                keyAlias = signingProperties.getProperty("keyAlias")
                keyPassword = signingProperties.getProperty("keyPassword")
            }
        }
    }
    productFlavors {
        create("fdroid") {
            dimension = "abi"
            ndk {
                abiFilters.addAll(
                    listOf("arm64-v8a", "armeabi-v7a", "x86", "x86_64")
                )
            }
        }
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            packaging {
                jniLibs.useLegacyPackaging = true
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            manifestPlaceholders["usesCleartextTraffic"] = "false"
            if (!buildingFdroid) {
                signingConfig = signingConfigs.findByName("release")
            }
            isDebuggable = false
            isJniDebuggable = false
            optimization {
                // Keep R8 off until a release APK is verified on a device.
                enable = false
            }
            packaging {
                // Extract the native libraries so libow.so and libow_translate.so
                // are real executable files in the native library folder.
                jniLibs.useLegacyPackaging = true
                jniLibs.keepDebugSymbols.add("**/libow.so")
                jniLibs.keepDebugSymbols.add("**/libow_translate.so")
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
