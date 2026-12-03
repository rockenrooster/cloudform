package io.github.rockenrooster.cloudform

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Which addresses get the device token: only the paired server's, never one that merely starts the same. */
class UnderTest {
    @Test
    fun theServerAndItsPaths() {
        assertTrue(under("https://cloud.example.com/api/v1/x", "https://cloud.example.com"))
        assertTrue(under("https://cloud.example.com", "https://cloud.example.com"))
        assertTrue(under("https://cloud.example.com/x", "https://cloud.example.com/"))
        assertTrue(under("https://cloud.example.com?x=1", "https://cloud.example.com"))
    }

    @Test
    fun notAnotherServerThatStartsTheSame() {
        assertFalse(under("https://cloud.example.com.other.net/x", "https://cloud.example.com"))
        assertFalse(under("http://192.168.1.2:84201/x", "http://192.168.1.2:8420"))
        assertFalse(under("https://other.example.com/x", "https://cloud.example.com"))
    }
}
