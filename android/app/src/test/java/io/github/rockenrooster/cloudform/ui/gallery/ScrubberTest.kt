package io.github.rockenrooster.cloudform.ui.gallery

import org.junit.Assert.assertEquals
import org.junit.Test

/** TalkBack's swipe on the date scrubber goes a month on or back, however many months there are. */
class ScrubberTest {
    @Test
    fun aSwipeGoesOneMonth() {
        // Twelve months: Compose asks for exactly one step on or back.
        assertEquals(4, scrubberMonth(4f, 3, 11))
        assertEquals(2, scrubberMonth(2f, 3, 11))
    }

    @Test
    fun twoMonthsStillMove() {
        // No steps between two months: Compose asks for a twentieth of the way, on or back.
        assertEquals(1, scrubberMonth(0.05f, 0, 1))
        assertEquals(0, scrubberMonth(0.95f, 1, 1))
    }

    @Test
    fun theEndsHold() {
        assertEquals(11, scrubberMonth(12f, 11, 11))
        assertEquals(0, scrubberMonth(-1f, 0, 11))
    }

    @Test
    fun aJumpLandsOnTheMonthAskedFor() {
        assertEquals(7, scrubberMonth(7f, 2, 11))
        assertEquals(3, scrubberMonth(3f, 3, 11))
    }
}
