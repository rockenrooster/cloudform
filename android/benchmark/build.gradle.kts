import groovy.json.JsonSlurper
import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.jetbrains.kotlin.gradle.tasks.KotlinJvmCompile

plugins {
    alias(libs.plugins.android.test)
    alias(libs.plugins.baselineprofile)
}

android {
    namespace = "io.github.rockenrooster.cloudform.benchmark"
    compileSdk = 37

    defaultConfig {
        minSdk = 30
        targetSdk = 36
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    targetProjectPath = ":app"
    experimentalProperties["android.experimental.self-instrumenting"] = true

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

tasks.withType<KotlinJvmCompile>().configureEach {
    compilerOptions.jvmTarget.set(JvmTarget.JVM_17)
}

baselineProfile {
    useConnectedDevices = true
}

dependencies {
    implementation(libs.androidx.test.ext.junit)
    implementation(libs.androidx.uiautomator)
    implementation(libs.androidx.benchmark.macro)
}

// Release gate: P95 frameOverrunMs of every scroll benchmark must be <= 0 (no dropped frames at 120 Hz).
// Run after `connectedBenchmarkReleaseAndroidTest`: gradlew :benchmark:verifyFrameGate
val benchmarkOutputs = layout.buildDirectory.dir("outputs/connected_android_test_additional_output")
tasks.register("verifyFrameGate") {
    description = "Fails when a FrameTimingMetric benchmark has P95 frameOverrunMs > 0."
    // Read the results only after the benchmark run copied them off the device.
    mustRunAfter("connectedBenchmarkReleaseAndroidTest")
    val outputs = benchmarkOutputs
    doLast {
        val files = outputs.get().asFile.walkTopDown().filter { it.name.endsWith("benchmarkData.json") }.toList()
        if (files.isEmpty()) throw GradleException("No benchmarkData.json found; run the scroll benchmark first.")
        val failures = mutableListOf<String>()
        for (f in files) {
            @Suppress("UNCHECKED_CAST")
            val benchmarks = (JsonSlurper().parse(f) as Map<String, Any?>)["benchmarks"] as List<Map<String, Any?>>
            for (b in benchmarks) {
                @Suppress("UNCHECKED_CAST")
                val overrun = ((b["sampledMetrics"] as? Map<String, Any?>)?.get("frameOverrunMs") as? Map<String, Any?>) ?: continue
                val p95 = (overrun["P95"] as Number).toDouble()
                logger.lifecycle("${b["name"]}: P95 frameOverrunMs = $p95")
                if (p95 > 0) failures += "${b["name"]} P95 frameOverrunMs = $p95 ms"
            }
        }
        if (failures.isNotEmpty()) throw GradleException("Frame gate failed:\n" + failures.joinToString("\n"))
    }
}
