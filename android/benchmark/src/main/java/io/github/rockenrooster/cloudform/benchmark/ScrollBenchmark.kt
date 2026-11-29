package io.github.rockenrooster.cloudform.benchmark

import androidx.benchmark.macro.BaselineProfileMode
import androidx.benchmark.macro.CompilationMode
import androidx.benchmark.macro.FrameTimingMetric
import androidx.benchmark.macro.StartupMode
import androidx.benchmark.macro.junit4.MacrobenchmarkRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import androidx.test.uiautomator.Direction
import androidx.test.uiautomator.Until
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The 120 Hz gate: fling the timeline and record frame timing. `:benchmark:verifyFrameGate` fails
 * the release when P95 frameOverrunMs > 0. Needs Android 12+ and a paired device with photos.
 * Run: gradlew :benchmark:connectedBenchmarkReleaseAndroidTest :benchmark:verifyFrameGate
 */
@RunWith(AndroidJUnit4::class)
class ScrollBenchmark {
    @get:Rule
    val rule = MacrobenchmarkRule()

    @Test
    fun timelineFling() = rule.measureRepeated(
        packageName = PACKAGE,
        metrics = listOf(FrameTimingMetric()),
        compilationMode = CompilationMode.Partial(BaselineProfileMode.Require),
        startupMode = StartupMode.WARM,
        iterations = 5,
        setupBlock = { startActivityAndWait() },
    ) {
        val grid = device.wait(Until.findObject(By.res(TIMELINE)), 10_000)
            ?: error("The timeline isn't showing: pair this device and back up some photos first.")
        grid.setGestureMargin(device.displayWidth / 5)
        repeat(3) { grid.fling(Direction.DOWN) }
        repeat(3) { grid.fling(Direction.UP) }
    }
}
