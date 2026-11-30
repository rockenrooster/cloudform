package io.github.rockenrooster.cloudform

import android.content.Context
import android.util.Log

/**
 * Lets the Rust core check server certificates with Android's own verifier, so certificates the
 * phone trusts (including CAs the user installed) work for backup too. Without it, the core still
 * accepts certificates from public authorities.
 */
object TlsInit {
    @JvmStatic
    private external fun init(context: Context)

    fun install(context: Context) {
        runCatching {
            System.loadLibrary("cf_ffi")
            init(context.applicationContext)
        }.onFailure { Log.w("Cloudform", "Android certificate checks unavailable; using public roots", it) }
    }
}
