package io.github.rockenrooster.cloudform.text

import org.junit.Assert.assertEquals
import org.junit.Test

/** Who reads "your PC": only an admin. Where files are kept is "Cloud" for everyone. */
class WordsTest {
    @Test
    fun anAdminReadsYourPc() {
        val w = Words(admin = true)
        assertEquals("your PC", w.pc)
        assertEquals("Your PC", w.pcStart)
        assertEquals("Cloud", w.cloud)
    }

    @Test
    fun everyoneElseReadsCloud() {
        val w = Words(admin = false)
        assertEquals("Cloud", w.pc)
        assertEquals("Cloud", w.pcStart)
        assertEquals("Cloud", w.cloud)
    }
}
