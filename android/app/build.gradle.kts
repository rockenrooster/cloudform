import java.util.Properties
import javax.inject.Inject
import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.jetbrains.kotlin.gradle.tasks.KotlinJvmCompile

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.baselineprofile)
    alias(libs.plugins.screenshot)
}

val minSdkVersion = 30
val repoDir = rootProject.layout.projectDirectory.dir("..")
val skipRust = providers.gradleProperty("skipRust").isPresent

// versionName = workspace version in the root Cargo.toml (or -PcfVersion=x.y.z; releases use major.minor.<build>);
// versionCode = major*1000000 + minor*10000 + patch, the same as `cf-cli release` writes into the manifest.
val cfVersion: String = providers.gradleProperty("cfVersion").orNull
    ?: Regex("""(?ms)^\[workspace\.package].*?^version\s*=\s*"([^"]+)"""")
        .find(providers.fileContents(repoDir.file("Cargo.toml")).asText.get())?.groupValues?.get(1)
    ?: throw GradleException("No [workspace.package] version in Cargo.toml")
val cfVersionCode: Int = cfVersion.substringBefore('-').split('.').map(String::toInt)
    .let {
        require(it.size == 3 && it[1] < 100 && it[2] < 10000) { "cfVersion must be x.y.z (y < 100, z < 10000), got $cfVersion" }
        it[0] * 1_000_000 + it[1] * 10_000 + it[2]
    }

// Release signing: keystore.properties (gitignored) or CLOUDFORM_* environment variables; otherwise the debug key.
val keystoreProps = rootProject.file("keystore.properties").takeIf { it.isFile }
    ?.let { f -> Properties().apply { f.inputStream().use(::load) } }
fun signingValue(key: String, env: String): String? = keystoreProps?.getProperty(key) ?: providers.environmentVariable(env).orNull

android {
    namespace = "io.github.rockenrooster.cloudform"
    // Previews of the shared pieces double as screenshot tests (src/screenshotTest).
    experimentalProperties["android.experimental.enableScreenshotTest"] = true
    compileSdk = 37
    ndkVersion = "29.0.14206865"

    defaultConfig {
        applicationId = "io.github.rockenrooster.cloudform"
        minSdk = minSdkVersion
        targetSdk = 36
        versionCode = cfVersionCode
        versionName = cfVersion
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    val storePath = signingValue("storeFile", "CLOUDFORM_KEYSTORE_PATH")
    val release = storePath?.let {
        signingConfigs.create("release") {
            storeFile = rootProject.file(it)
            storePassword = signingValue("storePassword", "CLOUDFORM_KEYSTORE_PASSWORD")
            keyAlias = signingValue("keyAlias", "CLOUDFORM_KEY_ALIAS")
            keyPassword = signingValue("keyPassword", "CLOUDFORM_KEY_PASSWORD")
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = release ?: signingConfigs.getByName("debug")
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

    packaging {
        resources { excludes += "/META-INF/{AL2.0,LGPL2.1}" }
    }
}

tasks.withType<KotlinJvmCompile>().configureEach {
    compilerOptions.jvmTarget.set(JvmTarget.JVM_17)
}

composeCompiler {
    // The UniFFI records are never mutated after crossing the FFI; treat them as stable so grids skip recomposition.
    stabilityConfigurationFiles.add(layout.projectDirectory.file("compose-stability.conf"))
}

// ---------------------------------------------------------------------------
// Rust core: cargo-ndk builds libcf_ffi.so into src/main/jniLibs, UniFFI generates the Kotlin bindings.
// `-PskipRust` skips both (uses the jniLibs and bindings from an earlier build).
// ---------------------------------------------------------------------------

abstract class CargoTask @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:Internal abstract val repo: DirectoryProperty
    @get:Input abstract val commands: ListProperty<List<String>>
    @get:Input abstract val env: MapProperty<String, String>
    @get:Optional @get:OutputDirectory abstract val outputDir: DirectoryProperty

    init {
        outputs.upToDateWhen { false } // cargo does its own incremental check
    }

    @TaskAction
    fun run() {
        outputDir.orNull?.asFile?.let { it.deleteRecursively(); it.mkdirs() }
        for (cmd in commands.get()) {
            exec.exec {
                workingDir = repo.get().asFile
                environment(env.get())
                commandLine(cmd)
            }
        }
    }
}

val ndkHome: Provider<String> = providers.environmentVariable("ANDROID_NDK_HOME")
    .orElse(androidComponents.sdkComponents.ndkDirectory.map { it.asFile.absolutePath })

// Where cargo builds: beside the sources, or where CARGO_TARGET_DIR says. The phone's library has a folder of
// its own in there: with other settings than the PC's build, each would have the other build it all again.
val rustTarget: Provider<String> = providers.environmentVariable("CARGO_TARGET_DIR")
    .orElse(repoDir.dir("target").asFile.absolutePath)

val rustAndroid = tasks.register<CargoTask>("rustAndroid") {
    description = "Builds libcf_ffi.so for arm64-v8a and x86_64 with cargo-ndk."
    enabled = !skipRust
    repo.set(repoDir)
    env.put("ANDROID_NDK_HOME", ndkHome)
    env.put("CARGO_TARGET_DIR", rustTarget.map { "$it/android" })
    commands.add(
        listOf(
            "cargo", "ndk", "-t", "arm64-v8a", "-t", "x86_64", "--platform", "$minSdkVersion",
            "-o", "android/app/src/main/jniLibs", "build", "-p", "cf-ffi", "--release",
        ),
    )
}

val hostLib = System.getProperty("os.name").lowercase().let {
    when {
        it.contains("windows") -> "cf_ffi.dll"
        it.contains("mac") -> "libcf_ffi.dylib"
        else -> "libcf_ffi.so"
    }
}
val bindingsDir = layout.buildDirectory.dir("generated/uniffi")

val uniffiBindings = tasks.register<CargoTask>("uniffiBindings") {
    description = "Generates the Kotlin bindings from an unstripped host build of cf-ffi."
    enabled = !skipRust
    repo.set(repoDir)
    outputDir.set(bindingsDir)
    env.put("CARGO_TARGET_DIR", rustTarget)
    commands.add(listOf("cargo", "build", "-p", "cf-ffi"))
    val config = layout.projectDirectory.file("uniffi.toml").asFile.absolutePath
    val lib = hostLib // the configuration cache can't store a step that reaches back into this script
    commands.add(
        bindingsDir.zip(rustTarget) { out, target ->
            listOf(
                "cargo", "run", "-p", "cf-ffi", "--features", "cli", "--bin", "uniffi-bindgen", "--",
                "generate", "--library", "$target/debug/$lib", "--language", "kotlin",
                "--out-dir", out.asFile.absolutePath, "--no-format", "--config", config,
            )
        },
    )
}

if (skipRust && !bindingsDir.get().asFile.resolve("io").isDirectory) {
    throw GradleException("-PskipRust needs bindings from an earlier build in ${bindingsDir.get().asFile}; build once without it.")
}

androidComponents {
    onVariants { variant ->
        variant.sources.kotlin?.addGeneratedSourceDirectory(uniffiBindings, CargoTask::outputDir)
    }
}

tasks.named("preBuild") { dependsOn(rustAndroid) }

// Must match the rustls-platform-verifier-android crate the Rust core was built with.
val rustlsVerifierVersion: String = rootDir.resolve("../Cargo.lock").readLines().let { lines ->
    val i = lines.indexOfFirst { it.trim() == "name = \"rustls-platform-verifier-android\"" }
    require(i >= 0) { "rustls-platform-verifier-android not found in Cargo.lock" }
    lines[i + 1].substringAfter('"').substringBefore('"')
}

dependencies {
    implementation("org.rustls:rustls-platform-verifier:$rustlsVerifierVersion")
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.compose.icons)
    implementation(libs.compose.ui.tooling.preview)
    debugImplementation(libs.compose.ui.tooling)
    screenshotTestImplementation(libs.screenshot.validation.api)
    screenshotTestImplementation(libs.compose.ui.tooling)

    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.process)
    implementation(libs.androidx.navigation.compose)
    implementation(libs.androidx.work.runtime)
    implementation(libs.androidx.camera.camera2)
    implementation(libs.androidx.camera.lifecycle)
    implementation(libs.androidx.camera.view)
    implementation(libs.androidx.metrics)
    implementation(libs.androidx.profileinstaller)
    implementation(libs.kotlinx.coroutines.android)

    implementation(libs.coil.compose)
    implementation(libs.coil.network.okhttp)
    implementation(libs.okhttp)
    implementation(libs.telephoto.coil3)
    implementation(libs.media3.exoplayer)
    implementation(libs.media3.ui)
    // Videos stream through the app's own HTTP client: one place adds the token, to a checked address.
    implementation(libs.media3.datasource.okhttp)
    // Google Cast: the TV shows what the viewer shows (Default Media Receiver; it fetches from the PC).
    // AppCompat only for the theme the Cast device dialogs read.
    implementation(libs.media3.cast)
    implementation(libs.androidx.appcompat)
    implementation(libs.zxing.core)
    implementation("net.java.dev.jna:jna:${libs.versions.jna.get()}@aar")

    testImplementation(libs.junit)

    baselineProfile(project(":benchmark"))
}
