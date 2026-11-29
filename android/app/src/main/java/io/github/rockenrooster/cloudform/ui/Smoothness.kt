package io.github.rockenrooster.cloudform.ui

import android.util.Log
import androidx.metrics.performance.FrameData

/**
 * Everyday smoothness from JankStats: how many frames missed their deadline while the app was on
 * screen. The release gate is the macrobenchmark; this shows how real use on this phone holds up.
 */
object Smoothness {
    @Volatile var frames = 0L
        private set
    @Volatile var janky = 0L
        private set

    fun record(f: FrameData) {
        frames++
        if (f.isJank) janky++
    }

    /** Share of frames drawn on time, 0..100. */
    val onTime: Double
        get() = if (frames == 0L) 100.0 else 100.0 * (frames - janky) / frames

    fun log() {
        if (frames > 0) Log.i("Cloudform", "JankStats: $janky of $frames frames janky (%.1f%% on time)".format(onTime))
    }
}
