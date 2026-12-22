plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "me.saffer.sill.android"
    compileSdk = 37

    defaultConfig {
        applicationId = "dev.palmdesk.android"
        // Android 10: TLS 1.3 and ALPN on SSLSocket (Conscrypt), which the doors require.
        minSdk = 29
        targetSdk = 36
        // CI passes the run number as SILL_VERSION_CODE so every release installs over the last.
        versionCode = System.getenv("SILL_VERSION_CODE")?.toIntOrNull() ?: 1
        // One version for every Sill app (docs/release-checklist.md): the Mac's floor reads it.
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    // Release signing: a keystore named by PALMDESK_ANDROID_RELEASE_KEYSTORE_FILE (with PALMDESK_ANDROID_RELEASE_KEYSTORE_PASSWORD,
    // PALMDESK_ANDROID_RELEASE_KEY_ALIAS and PALMDESK_ANDROID_RELEASE_KEY_PASSWORD), as the release workflow sets from the repository's
    // secrets. Without it, a local release build signs with the debug key.
    val releaseKeystore = System.getenv("PALMDESK_ANDROID_RELEASE_KEYSTORE_FILE")?.takeIf { it.isNotBlank() }?.let { file(it) }
    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                storeFile = releaseKeystore
                storePassword = System.getenv("PALMDESK_ANDROID_RELEASE_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("PALMDESK_ANDROID_RELEASE_KEY_ALIAS")
                keyPassword = System.getenv("PALMDESK_ANDROID_RELEASE_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        debug {
            // Instrumented tests install and remove their app: SILL_ID_SUFFIX=.checks keeps them off the one in use.
            System.getenv("SILL_ID_SUFFIX")?.takeIf { it.isNotBlank() }?.let { applicationIdSuffix = it }
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
        }
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    testOptions {
        unitTests.isReturnDefaultValues = true
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2026.09.00")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended:1.7.8")
    implementation("androidx.compose.ui:ui-tooling-preview")
    debugImplementation("androidx.compose.ui:ui-tooling")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.core:core-ktx:1.19.1")
    implementation("androidx.window:window:1.5.1")
    // A Mac's saved password: BiometricPrompt over a Keystore key (SavedSecrets), which needs a FragmentActivity.
    implementation("androidx.biometric:biometric:1.1.0")
    implementation("androidx.fragment:fragment-ktx:1.8.9")
    // The QR scanner: CameraX for the camera, ZXing's core reader for the code. No Google Play services.
    val camerax = "1.5.1"
    implementation("androidx.camera:camera-camera2:$camerax")
    implementation("androidx.camera:camera-lifecycle:$camerax")
    implementation("androidx.camera:camera-view:$camerax")
    implementation("com.google.zxing:core:3.5.3")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20260814")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
}
