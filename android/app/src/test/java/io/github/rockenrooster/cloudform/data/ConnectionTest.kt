package io.github.rockenrooster.cloudform.data

import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.text.formatRate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What the connection line says and how the live speeds are measured. */
class ConnectionTest {
    private val admin = Words(admin = true)
    private val member = Words(admin = false)
    private val up = Link.Connected("https://cloud.example.com", 12)
    private val down = Link.Unreachable("Can't reach your PC.")

    @Test fun connectedNamesTheAddressInUse() =
        assertEquals(LinkWords("Connected to your PC", "cloud.example.com · answers in 12 ms"), linkWords(up, admin, "just now"))

    @Test fun offlineSaysWhyAndSinceWhen() {
        assertEquals(LinkWords("Not connected to your PC", "Can't reach your PC. Last connected 5 minutes ago."), linkWords(down, admin, "5 minutes ago"))
        assertEquals(LinkWords("This phone is offline", "No Wi-Fi or mobile data."), linkWords(Link.NoNetwork, admin, null))
        assertEquals("Not connected to Cloud", linkWords(down, member, null).title)
    }

    @Test fun onlyARealNoIsOffline() {
        assertTrue(down.isOffline && Link.NoNetwork.isOffline)
        assertFalse(Link.Checking(wasOffline = true).isOffline || up.isOffline)
        assertTrue("asking again after a no keeps the line there", Link.Checking(wasOffline = true).showsTrouble)
        assertFalse(Link.Checking().showsTrouble || up.showsTrouble)
    }

    @Test fun asksSoonAfterLosingItThenLessOften() =
        assertEquals(listOf(15_000L, 3_000L, 10_000L, 10_000L, 30_000L), listOf(nextCheckMs(up, 0), nextCheckMs(down, 1), nextCheckMs(down, 2), nextCheckMs(down, 4), nextCheckMs(down, 5)))

    @Test fun speedIsOverTheLastThreeSeconds() {
        val m = RateMeter()
        assertEquals(Rates(0, 0), m.add(0, 1_000_000, 500))
        assertEquals(Rates(2_000_000, 100), m.add(1_000, 3_000_000, 600))
        m.add(2_000, 5_000_000, 700)
        // Android may hand out the same count twice, then both seconds at once: no drop to nothing.
        assertEquals(Rates(1_333_333, 66), m.add(3_000, 5_000_000, 700))
        assertEquals(Rates(2_000_000, 100), m.add(4_000, 9_000_000, 900))
        listOf(5_000L, 6_000L).forEach { m.add(it, 9_000_000, 900) }
        assertEquals("nothing moved for three seconds", Rates(0, 0), m.add(7_000, 9_000_000, 900))
    }

    @Test fun aCounterThatStartsOverIsntASpeed() {
        val m = RateMeter()
        m.add(0, 9_000_000, 9_000_000)
        assertEquals(Rates(0, 0), m.add(1_000, 10, 10))
        assertEquals(Rates(5_000, 0), m.add(2_000, 5_010, 10))
    }

    @Test fun aFewBytesReadAsNothing() = assertEquals(listOf("0 KB/s", "185 KB/s"), listOf(formatRate(900), formatRate(185_000)))
}
