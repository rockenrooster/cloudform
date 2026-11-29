package io.github.rockenrooster.cloudform.benchmark

import androidx.benchmark.macro.junit4.BaselineProfileRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import androidx.test.uiautomator.Direction
import androidx.test.uiautomator.Until
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Records the startup and scrolling code paths so they ship precompiled (Baseline Profile).
 * Needs a paired device with some photos backed up. Run: gradlew :app:generateBaselineProfile
 */
@RunWith(AndroidJUnit4::class)
class BaselineProfileGenerator {
    @get:Rule
    val rule = BaselineProfileRule()

    @Test
    fun generate() = rule.collect(packageName = PACKAGE) {
        pressHome()
        startActivityAndWait()
        device.wait(Until.findObject(By.res(TIMELINE)), 10_000)?.let { grid ->
            grid.setGestureMargin(device.displayWidth / 5)
            repeat(3) { grid.fling(Direction.DOWN) }
            repeat(3) { grid.fling(Direction.UP) }
        }
    }
}

const val PACKAGE = "io.github.rockenrooster.cloudform"
const val TIMELINE = "timeline"
