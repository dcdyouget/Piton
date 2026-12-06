plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.compose.compiler)
}

val NDK_VERSION = "29.0.14206865"
val repoRoot = rootProject.projectDir.resolve("../..").canonicalFile
val coreOut = repoRoot.resolve("target/piton/android-core")
val iconsOut = layout.buildDirectory.dir("generated/piton-icons")
val skipCore = providers.gradleProperty("pitonSkipCore").isPresent

val workspaceVersion = Regex("(?m)^version = \"([^\"]+)\"")
    .find(repoRoot.resolve("Cargo.toml").readText())?.groupValues?.get(1) ?: "0.0.0"
val buildNumber = providers.gradleProperty("pitonVersionCode").orNull?.toInt() ?: 1

val releaseKeystore = System.getenv("PITON_ANDROID_KEYSTORE")?.takeIf { file(it).exists() }

val buildCore by tasks.registering(Exec::class) {
    description = "Builds crates/mobile for Android and generates Kotlin bindings."
    val ndk = System.getenv("ANDROID_NDK_HOME")
        ?: androidComponents.sdkComponents.sdkDirectory.get().dir("ndk/$NDK_VERSION").asFile.path
    val libs = coreOut.resolve("jniLibs")
    val skip = skipCore
    workingDir = repoRoot
    commandLine("bash", "scripts/android/build-core.sh", coreOut.path)
    environment("ANDROID_NDK_HOME", ndk)
    onlyIf { !skip || libs.walkTopDown().none { it.name == "libzeron_mobile.so" } }
}

val genIcons by tasks.registering(Exec::class) {
    description = "Rasterizes the shared transcript icons."
    val out = iconsOut.get().asFile
    inputs.dir(repoRoot.resolve("apps/ios/Zeron/Assets.xcassets"))
    inputs.dir(repoRoot.resolve("assets/icons"))
    inputs.dir(repoRoot.resolve("apps/android/icons"))
    inputs.file(repoRoot.resolve("scripts/android/svg2vd.py"))
    outputs.dir(out)
    commandLine("bash", repoRoot.resolve("scripts/android/gen-icons.sh").path, out.resolve("assets/icons").path, out.resolve("res").path)
}

android {
    namespace = "com.dcdyouget.piton"
    compileSdk = 37
    ndkVersion = NDK_VERSION

    defaultConfig {
        applicationId = "com.dcdyouget.piton"
        minSdk = 29
        targetSdk = 37
        versionCode = buildNumber
        versionName = workspaceVersion
        ndk { abiFilters += (System.getenv("PITON_ANDROID_ABIS") ?: "arm64-v8a").split(" ").filter { it.isNotBlank() } }
    }

    signingConfigs {
        if (releaseKeystore != null) {
            create("piton") {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("PITON_ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("PITON_ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("PITON_ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        debug { applicationIdSuffix = ".debug" }
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("piton")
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

    sourceSets["main"].apply {
        kotlin.directories.add(coreOut.resolve("kotlin").path)
        jniLibs.directories.add(coreOut.resolve("jniLibs").path)
        assets.directories.add(repoRoot.resolve("apps/ios/Zeron/Fonts").path)
        assets.directories.add(iconsOut.get().asFile.resolve("assets").path)
        res.directories.add(iconsOut.get().asFile.resolve("res").path)
    }

    packaging {
        jniLibs { useLegacyPackaging = true }
        dex { useLegacyPackaging = true }
    }
}

tasks.named("preBuild") { dependsOn(buildCore, genIcons) }

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.core.splashscreen)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.process)
    implementation(libs.androidx.navigation.compose)
    implementation(libs.androidx.browser)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.graphics)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.kotlinx.coroutines.android)
    implementation("${libs.jna.get()}@aar")
    implementation(libs.webrtc)
    implementation(libs.gson)
    debugImplementation(libs.compose.ui.tooling)
    testImplementation(libs.junit)
}

kotlin {
    compilerOptions {
        optIn.addAll(
            "androidx.compose.material3.ExperimentalMaterial3Api",
            "androidx.compose.material3.ExperimentalMaterial3ExpressiveApi",
        )
    }
}

// Release publishing requires an independent Piton key; never fall back to debug signing.
if (gradle.startParameter.taskNames.any { it.endsWith("Release") }
    && (releaseKeystore == null || listOf("PITON_ANDROID_KEYSTORE_PASSWORD", "PITON_ANDROID_KEY_ALIAS", "PITON_ANDROID_KEY_PASSWORD").any { System.getenv(it).isNullOrBlank() })) {
    throw GradleException("Piton release signing requires PITON_ANDROID_KEYSTORE and its password/alias variables")
}
