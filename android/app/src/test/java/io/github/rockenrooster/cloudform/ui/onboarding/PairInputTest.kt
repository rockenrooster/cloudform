package io.github.rockenrooster.cloudform.ui.onboarding

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** What "Enter a pairing code" makes of what was typed or pasted. */
class PairInputTest {
    @Test
    fun anAddressAndACodeMakeTheWebAppsLink() {
        assertEquals("http://192.168.1.20:8420/pair/ABCD-EFGH", pairLinkFrom("192.168.1.20:8420", "ABCD-EFGH"))
        assertEquals("http://192.168.1.20:8420/pair/ABCD-EFGH", pairLinkFrom(" 192.168.1.20:8420/ ", "abcd efgh"))
        assertEquals("https://photos.example.com/pair/ABCD-EFGH", pairLinkFrom("photos.example.com", "abcdefgh"))
        assertEquals("http://pc.local/pair/ABCD-EFGH", pairLinkFrom("pc.local", "ABCD-EFGH"))
    }

    @Test
    fun anyLinkFromTheServerGivesItsAddress() {
        // The app's download link, pasted where the address goes, still finds the server.
        assertEquals("http://192.168.1.20:8420/pair/ABCD-EFGH", pairLinkFrom("http://192.168.1.20:8420/app", "ABCD-EFGH"))
        assertEquals("https://photos.example.com/pair/ABCD-EFGH", pairLinkFrom("https://photos.example.com/welcome/xyz?a=1", "ABCD-EFGH"))
    }

    @Test
    fun aWholeLinkCarriesItsOwnCode() {
        assertEquals("http://192.168.1.20:8420/pair/ABCD-EFGH", pairLinkFrom("http://192.168.1.20:8420/pair/ABCD-EFGH", ""))
        assertEquals("http://192.168.1.20:8420/pair/ABCD-EFGH", pairLinkFrom("192.168.1.20:8420/pair/ABCD-EFGH", "ignored"))
        val app = "cloudform://pair?server=http%3A%2F%2F192.168.1.20%3A8420&code=ABCD-EFGH"
        assertEquals(app, pairLinkFrom(" $app ", ""))
    }

    @Test
    fun nothingUntilBothAreThere() {
        assertNull(pairLinkFrom("", "ABCD-EFGH"))
        assertNull(pairLinkFrom("192.168.1.20:8420", ""))
        assertNull(pairLinkFrom("192.168.1.20:8420", " - "))
    }

    @Test
    fun codesTidyUp() {
        assertEquals("ABCD-EFGH", tidyCode("abcd efgh"))
        assertEquals("ABCD-EFGH", tidyCode("ABCD-EFGH"))
        assertEquals("ABC", tidyCode("a-b-c"))
    }
}
