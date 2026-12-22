package io.github.rockenrooster.cloudform.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.roundToInt

/** The volume keys against TVs that report late, take their time, or have steps of their own. */
class CastVolumeTest {
    /** Time that moves only in [run]. */
    private class Clock {
        var now = 0L
        private val due = ArrayList<Pair<Long, Runnable>>()

        fun after(r: Runnable, ms: Long) {
            due += (now + ms) to r
        }

        fun cancel(r: Runnable) {
            due.removeAll { it.second === r }
        }

        fun run(ms: Long) {
            val end = now + ms
            while (true) {
                val next = due.filter { it.first <= end }.minByOrNull { it.first } ?: break
                due.remove(next)
                now = next.first
                next.second.run()
            }
            now = end
        }
    }

    /** A TV that does one request after the other, [latency] ms each, and reports its level when that changed it. */
    private class Tv(private val clock: Clock, var level: Double, private val latency: Long, private val steps: Int) {
        var report: (Double) -> Unit = {}
        val levels = arrayListOf(level)
        var requests = 0
        private var free = 0L

        fun ask(v: Double) {
            requests++
            free = maxOf(free, clock.now) + latency
            clock.after({ move((v * steps).roundToInt() / steps.toDouble()) }, free - clock.now)
        }

        fun move(to: Double) {
            val changed = to != level
            level = to
            levels += to
            if (changed) report(to)
        }
    }

    private class Phone(level: Double, latency: Long, steps: Int = 100) {
        val clock = Clock()
        val tv = Tv(clock, level, latency, steps)
        val volume = CastVolume(clock::after, clock::cancel).also {
            it.attach(level, tv::ask)
            tv.report = it::report
        }

        fun press(up: Boolean, times: Int, every: Long) = repeat(times) {
            volume.step(up)
            clock.run(every)
        }
    }

    @Test
    fun everyQuickPressCounts() {
        for (latency in listOf(20L, 100L, 300L, 700L, 1500L)) for (every in listOf(50L, 120L, 400L)) {
            val p = Phone(0.5, latency)
            p.press(up = false, times = 8, every)
            p.clock.run(12_000)
            val what = "a TV that takes $latency ms, a press every $every ms: ${p.tv.levels}"
            assertEquals(what, 0.1, p.tv.level, 1e-6)
            assertTrue(what, p.tv.levels.zipWithNext().all { (a, b) -> b <= a }) // never louder on the way
        }
    }

    @Test
    fun aPressBackUpCountsFromTheLastPressDown() {
        val p = Phone(0.5, latency = 300)
        p.press(up = false, times = 3, every = 120)
        p.press(up = true, times = 1, every = 5000)
        assertEquals("${p.tv.levels}", 0.4, p.tv.level, 1e-6)
    }

    @Test
    fun aHeldKeyDoesNotQueueUp() {
        val p = Phone(1.0, latency = 400)
        p.press(up = false, times = 34, every = 50) // held for about two seconds
        p.clock.run(900)
        assertEquals("${p.tv.levels}", 0.0, p.tv.level, 1e-6) // done within a second of letting go
        assertTrue("${p.tv.requests} requests", p.tv.requests <= 5)
        val before = p.tv.requests
        p.press(up = false, times = 3, every = 200) // at the bottom: nothing to ask for, and up works at once
        assertEquals(before, p.tv.requests)
        p.press(up = true, times = 1, every = 450)
        assertEquals(0.05, p.tv.level, 1e-6)
    }

    @Test
    fun theTvsOwnRemoteCounts() {
        val p = Phone(0.5, latency = 100)
        p.tv.move(0.32)
        p.press(up = false, times = 1, every = CastVolume.QUIET_MS + 200)
        assertEquals(0.27, p.tv.level, 1e-6)
        p.tv.move(0.8)
        p.press(up = true, times = 1, every = 500)
        assertEquals(0.85, p.tv.level, 1e-6)
    }

    @Test
    fun aTvWithStepsOfItsOwnReachesBothEnds() {
        for (steps in listOf(15, 25, 30, 100)) for (every in listOf(300L, 4000L)) {
            val p = Phone(1.0, latency = 100, steps)
            val what = "$steps steps, a press every $every ms"
            p.press(up = false, times = 31, every)
            assertEquals("$what: ${p.tv.levels}", 0.0, p.tv.level, 1e-6)
            assertTrue("$what: ${p.tv.levels}", p.tv.levels.zipWithNext().all { (a, b) -> b <= a })
            p.press(up = true, times = 31, every)
            assertEquals("$what: ${p.tv.levels}", 1.0, p.tv.level, 1e-6)
        }
    }

    @Test
    fun aTvThatDoesNotFollow() {
        val clock = Clock()
        val asked = ArrayList<Double>()
        val volume = CastVolume(clock::after, clock::cancel)
        volume.attach(0.5) { asked += it } // it reports nothing
        volume.step(up = false)
        clock.run(100)
        volume.step(up = false)
        assertEquals(listOf(0.45), asked)
        clock.run(CastVolume.PATIENCE_MS) // the second press doesn't wait for ever
        assertEquals(listOf(0.45, 0.4), asked)
        clock.run(CastVolume.QUIET_MS)
        volume.step(up = false) // from what the TV said last
        assertEquals(listOf(0.45, 0.4, 0.45), asked)
    }

    @Test
    fun nothingIsAskedOnceCastingStops() {
        val p = Phone(0.5, latency = 300)
        p.press(up = false, times = 3, every = 50) // the last two still wait for the first
        p.volume.detach()
        p.clock.run(10_000)
        assertEquals(1, p.tv.requests)
        assertFalse(p.volume.step(up = true)) // the keys are the phone's again
        assertEquals(1, p.tv.requests)
    }

    @Test
    fun aConnectionThatComesBackStartsFromTheTvsLevel() {
        val p = Phone(0.5, latency = 100)
        p.press(up = false, times = 4, every = 50)
        p.volume.detach()
        p.clock.run(1000)
        p.tv.level = 0.7 // turned up with its own remote meanwhile
        p.volume.attach(p.tv.level, p.tv::ask)
        p.press(up = false, times = 1, every = 500)
        assertEquals(0.65, p.tv.level, 1e-6)
    }
}
