plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

// The Rust engine (crate rust/crates/off42-mobile) is built by scripts/build-rust.sh into rust-out/:
//   rust-out/jniLibs/<abi>/liboff42_mobile.so   the app's native library
//   rust-out/kotlin/                            UniFFI Kotlin bindings (package cc.off42.mobile)
//   rust-out/host/                              a library for the JVM unit tests on the build machine
val rustOut = layout.projectDirectory.dir("rust-out")
val rustBindings = rustOut.dir("kotlin").dir("cc/off42/mobile").file("off42_mobile.kt").asFile
if (!rustBindings.exists()) {
    throw GradleException("Missing ${rustBindings.path}: run android/scripts/build-rust.sh first (see android/README.md).")
}

// Release signing comes from the environment (CI secrets); without it the release bundle is left unsigned.
// The apps that scan pages (ML Kit through Google Play services).
val scanningFlavors = listOf("office", "scn42")
// The file editors (no network, no permissions) and the communication apps (mail, calls, calendar, notes and the
// shared contacts, src/comm). The combined preview carries both.
val editorFlavors = listOf("doc42", "xls42", "ppt42", "pdf42", "img42", "scn42", "lbl42")
val commFlavors = listOf("office", "eml42", "com42", "cal42", "not42")
// The apps that check mail and refresh calendar subscriptions in the background (WorkManager, src/work).
val workFlavors = listOf("office", "eml42", "cal42")

val keystoreFile = System.getenv("ANDROID_KEYSTORE_FILE")?.takeIf { it.isNotBlank() && file(it).exists() }

android {
    namespace = "cc.off42.office"
    compileSdk = 37
    compileSdkMinor = 2

    defaultConfig {
        applicationId = "cc.off42.office"
        minSdk = 26
        targetSdk = 36
        versionCode = (System.getenv("OFF42_VERSION_CODE") ?: "1").toInt()
        versionName = "0.1.0"
        manifestPlaceholders["launcherLabel"] = "@string/app_name"
        manifestPlaceholders["launcherIcon"] = "@mipmap/ic_launcher"
        manifestPlaceholders["launcherRoundIcon"] = "@mipmap/ic_launcher_round"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        testInstrumentationRunnerArguments["useTestStorageService"] = "true"
        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64")
        }
    }

    flavorDimensions += "product"
    productFlavors {
        create("office") { dimension = "product" }
        for (product in editorFlavors + commFlavors.filter { it != "office" }) {
            create(product) {
                dimension = "product"
                applicationId = "cc.off42.$product"
                if (product == "com42") versionName = "1.1.1"
                manifestPlaceholders["launcherLabel"] = product.uppercase()
                manifestPlaceholders["launcherIcon"] = "@drawable/app_symbol"
                manifestPlaceholders["launcherRoundIcon"] = "@drawable/app_symbol"
            }
        }
    }

    signingConfigs {
        if (keystoreFile != null) {
            create("release") {
                storeFile = file(keystoreFile)
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            if (keystoreFile != null) {
                signingConfig = signingConfigs.getByName("release")
            }
        }
    }

    sourceSets {
        getByName("main") {
            kotlin.directories += rustOut.dir("kotlin").asFile.path
            jniLibs.directories += rustOut.dir("jniLibs").asFile.path
        }
        // SCN42's scanner and text recognition (Google Play services) exist only in the apps that scan; the
        // other apps get a stub and do not depend on Google Play services.
        for (flavor in listOf("office") + editorFlavors + commFlavors.filter { it != "office" }) {
            getByName(flavor) {
                kotlin.directories += if (flavor in scanningFlavors) "src/mlkit/java" else "src/plain/java"
                // Mail, calls, calendar, notes and contacts exist only in the communication apps; the editors get a
                // stub and stay free of their permissions and libraries.
                kotlin.directories += if (flavor in commFlavors) "src/comm/java" else "src/nocomm/java"
                if (flavor in commFlavors) {
                    kotlin.directories += if (flavor in workFlavors) "src/work/java" else "src/nowork/java"
                }
            }
            if (flavor in commFlavors) {
                val name = flavor.replaceFirstChar { it.uppercase() }
                getByName("test$name") { kotlin.directories += listOf("src/testComm/java", "src/fakesComm/java") }
                getByName("androidTest$name") {
                    kotlin.directories += listOf("src/androidTestComm/java", "src/fakesComm/java")
                    assets.directories += "src/androidTestComm/assets"
                }
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    lint {
        abortOnError = true
        checkDependencies = false
        // Version-freshness checks need the network and change from day to day; they are reviewed by hand.
        disable += listOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion", "OldTargetApi")
        // UniFFI's generated bindings are not ours to lint.
        ignoreTestSources = true
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
    }

    packaging {
        resources.excludes += "/META-INF/{AL2.0,LGPL2.1}"
    }
}

kotlin {
    jvmToolchain(17)
}

tasks.withType<Test>().configureEach {
    // The JVM unit tests call the engine through JNA with a library built for the build machine.
    systemProperty("jna.library.path", rustOut.dir("host").asFile.path)
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.compose.material3)
    implementation(libs.compose.material3.window.size)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.jna.aar) { artifact { type = "aar" } }
    // SCN42: Google's document scanner (edges, auto capture, cleanup) and on-device text recognition, both served
    // by Google Play services (approved 2026-12-08: "ML Kit on Android"). Only the apps that scan include them.
    for (flavor in scanningFlavors) {
        addProvider("${flavor}Implementation", libs.mlkit.document.scanner)
        addProvider("${flavor}Implementation", libs.mlkit.text.recognition)
    }
    // The communication apps: Custom Tabs for the Dannie ID sign-in; WorkManager for the mail check and calendar
    // subscriptions (it declares the wake-lock, boot and network-state permissions, so only those apps include it).
    for (flavor in commFlavors) {
        addProvider("${flavor}Implementation", libs.androidx.browser)
    }
    for (flavor in workFlavors) {
        addProvider("${flavor}Implementation", libs.androidx.work.runtime)
    }
    debugImplementation(libs.compose.ui.tooling)
    debugImplementation(libs.compose.ui.test.manifest)

    testImplementation(libs.junit)
    testImplementation(libs.jna.jar)
    testImplementation(libs.kotlinx.coroutines.test)

    androidTestImplementation(platform(libs.compose.bom))
    androidTestImplementation(libs.compose.ui.test.junit4)
    androidTestImplementation(libs.androidx.test.core)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.rules)
    androidTestImplementation(libs.androidx.test.junit)
    androidTestImplementation(libs.androidx.test.uiautomator)
    androidTestImplementation(libs.androidx.test.espresso.intents)
    androidTestUtil(libs.androidx.test.services)
}
