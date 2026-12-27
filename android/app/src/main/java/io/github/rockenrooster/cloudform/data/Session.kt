package io.github.rockenrooster.cloudform.data

import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import android.provider.Settings.Global
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import androidx.compose.runtime.mutableStateOf
import androidx.core.content.edit
import io.github.rockenrooster.cloudform.BuildConfig
import io.github.rockenrooster.cloudform.Graph
import io.github.rockenrooster.cloudform.core.DeviceHello
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.Pairing
import io.github.rockenrooster.cloudform.work.Scheduler
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.flow.StateFlow
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlin.properties.ReadWriteProperty
import kotlin.reflect.KProperty
import io.github.rockenrooster.cloudform.text.Words

/** User settings and small app state, persisted in SharedPreferences and observable from Compose. */
class Settings(context: Context) {
    private val p: SharedPreferences = context.getSharedPreferences("cloudform", Context.MODE_PRIVATE)
    private val all = mutableListOf<Pref<*>>() // declared before the prefs: each registers itself on init

    // Session (the token itself is stored encrypted; see Session)
    var serverUrl by string("server_url", "")
    /** The server's other addresses (public HTTPS, home network), tried when [serverUrl] can't be reached. */
    var altUrls by stringSet("alt_urls", emptySet())
    var tokenEncrypted by string("token_enc", "")
    /** The paired server's id: a plain-HTTP address must answer with it before the token goes there. */
    var serverId by string("server_id", "")
    var serverName by string("server_name", "")
    var userName by string("user_name", "")
    private var adminPref by bool("admin", false)

    /** This phone's account is an admin (pairing, then each heartbeat): its words say "your PC" (text/Words.kt). */
    var admin: Boolean
        get() = adminPref
        set(v) {
            adminPref = v
            Words.current = Words(v)
        }
    var deviceId by long("device_id", 0)
    /** This phone's account may edit photos (turn them): an admin, or one an admin let. From each heartbeat. */
    var canEditPhotos by bool("can_edit_photos", false)
    var onboarded by bool("onboarded", false)
    var signedOutReason by string("signed_out_reason", "")
    /** When the PC last answered (to the minute): "Last connected 5 minutes ago". */
    var lastConnectedAt by long("last_connected_at", 0)

    // Backup
    var buckets by stringSet("buckets", emptySet())
    /** Folders were saved before this phone had any photos: take the usual ones (camera, ...) once they appear. */
    var autoFolders by bool("auto_folders", false)
    /** Every phone folder CloudForm has come across: one that isn't here is new ([PhoneMedia.lookAtFolders]). */
    var knownFolders by stringSet("known_folders", emptySet())
    /** Usual folders (camera, WhatsApp, ...) that don't back up and nobody has decided about: Backup asks. */
    var openFolders by stringSet("open_folders", emptySet())
    /** The phone's media as it was when its folders were last looked at (written like [mediaGenerations]). */
    var foldersLookedAt by stringSet("folders_looked_at", emptySet())
    var backupMobileData by bool("backup_mobile", false)
    var backupChargingOnly by bool("backup_charging", false)
    /** The safety-net check between the instant triggers (new photo, Wi-Fi back), in minutes (15 at least). */
    var backupEveryMinutes by int("backup_every", 120)
    var mediaGenerations by stringSet("media_gen", emptySet()) // "volume|version|generation"
    /** The photo access the last scan had (MediaAccess's name): seeing all photos after less starts the scan over. */
    var mediaAccess by string("media_access", "")
    /** When the phone last said only picked photos back up. */
    var partialWarnedAt by long("partial_warned", 0)
    var lastBackupAt by long("last_backup_at", 0)
    var lastRunAt by long("last_run_at", 0)
    var pausedReason by string("paused_reason", "")
    var lastRunError by string("last_run_error", "")
    var notifiedAlerts by stringSet("notified_alerts", emptySet())
    var stallWarnedAt by long("stall_warned_at", 0)
    var batteryDone by stringSet("battery_done", emptySet())

    // Viewing
    var qualityWifi by string("quality_wifi", "original")
    var qualityMobile by string("quality_mobile", "1600")
    var prefetchWifi by int("prefetch_wifi", 3)
    var prefetchMobile by int("prefetch_mobile", 1)
    var gridColumns by int("grid_columns", 4)
    var theme by string("theme", "dark") // dark | light | system
    /** The live up and down speeds, above the tabs and on the Backup and Sending screens. */
    var showSpeed by bool("show_speed", false)
    /** Files: which side was open last, `cloud` or `phone`. */
    var filesSide by string("files_side", "cloud")
    /** Files: `name`, `newest` or `size` (folders always come first). */
    var filesSort by string("files_sort", "name")
    /** Search: the last few searches, newest first, one a line. */
    var recentSearches by string("recent_searches", "")

    // Updates
    var unknownSourcesExplained by bool("unknown_sources_explained", false)
    /** An update the user started is installing: offer to open the app again once it's done. */
    var reopenAfterUpdate by bool("reopen_after_update", false)

    /** Sets [reopenAfterUpdate] straight on disk: Android kills this process for the install right after. */
    fun markReopenAfterUpdate() {
        reopenAfterUpdate = true
        p.edit(commit = true) { putBoolean("reopen_after_update", true) }
    }

    fun clearSession() = p.edit {
        listOf("server_url", "alt_urls", "token_enc", "server_id", "admin", "server_name", "user_name", "device_id", "media_gen", "last_backup_at",
            "last_run_at", "stall_warned_at", "paused_reason", "last_run_error", "notified_alerts", "last_connected_at").forEach(::remove)
    }.also { reloadAll() }

    private fun reloadAll() {
        all.forEach { it.reload() }
        Words.current = Words(adminPref)
    }

    init {
        Words.current = Words(adminPref)
    }

    private inner class Pref<T>(
        private val key: String,
        private val default: T,
        private val read: SharedPreferences.(String, T) -> T,
        private val write: SharedPreferences.Editor.(String, T) -> Unit,
    ) : ReadWriteProperty<Any?, T> {
        private val state = mutableStateOf(p.read(key, default))
        init { all += this }
        fun reload() { state.value = p.read(key, default) }
        override fun getValue(thisRef: Any?, property: KProperty<*>): T = state.value
        override fun setValue(thisRef: Any?, property: KProperty<*>, value: T) {
            state.value = value
            p.edit { write(key, value) }
        }
    }

    private fun bool(k: String, d: Boolean) = Pref(k, d, { a, b -> getBoolean(a, b) }, { a, b -> putBoolean(a, b) })
    private fun int(k: String, d: Int) = Pref(k, d, { a, b -> getInt(a, b) }, { a, b -> putInt(a, b) })
    private fun long(k: String, d: Long) = Pref(k, d, { a, b -> getLong(a, b) }, { a, b -> putLong(a, b) })
    private fun string(k: String, d: String) = Pref(k, d, { a, b -> getString(a, b) ?: b }, { a, b -> putString(a, b) })
    private fun stringSet(k: String, d: Set<String>) =
        Pref(k, d, { a, b -> getStringSet(a, b)?.toSet() ?: b }, { a, b -> putStringSet(a, b) })
}

/** Pairing state. The device token lives only encrypted (Android Keystore AES-GCM) and in memory. */
class Session(private val g: Graph) {
    sealed interface State {
        data object Unpaired : State
        data class Paired(val serverUrl: String, val serverName: String, val userName: String) : State
    }

    private val _state = MutableStateFlow<State>(State.Unpaired)
    val state: StateFlow<State> = _state

    @Volatile var token: String? = null
        private set
    /** The server address in use right now: the paired one, or another when that can't be reached. */
    val serverUrl: String?
        get() = if (token != null) runCatching { g.core.serverUrl() }.getOrNull() else null

    /** Every known address of the server (requests to any of them carry the device token). */
    val serverUrls: List<String>
        get() = if (token != null) runCatching { g.core.serverUrls() }.getOrDefault(emptyList()) else emptyList()

    val isPaired get() = token != null

    /** On app start: decrypt the token and hand it to the core. */
    fun restore() {
        val s = g.settings
        if (s.serverUrl.isEmpty() || s.tokenEncrypted.isEmpty()) return
        val t = runCatching { TokenCrypto.decrypt(s.tokenEncrypted) }.getOrElse {
            Log.w(TAG, "Stored token can't be decrypted; pairing again", it)
            s.clearSession()
            return
        }
        runCatching { g.core.setSession(s.serverUrl, t, s.altUrls.toList()) }.onFailure { Log.w(TAG, "setSession failed", it); return }
        // Notes which PC the record of what's backed up belongs to (phones paired before it kept one).
        runCatching { g.core.pairedWith(s.serverId) }
        token = t
        _state.value = State.Paired(s.serverUrl, s.serverName, s.userName)
    }

    fun save(p: Pairing) {
        val s = g.settings
        // Paired with a different PC than before: it's asked about every photo here (it gets what it
        // lacks), instead of the phone counting them as backed up from the old one.
        runCatching { g.core.pairedWith(p.serverId) }.onSuccess { if (it) Log.i(TAG, "a different server: backups start over") }
        g.core.setSession(p.serverUrl, p.token, p.altUrls)
        s.serverUrl = p.serverUrl
        s.serverId = p.serverId
        s.altUrls = p.altUrls.toSet()
        s.tokenEncrypted = TokenCrypto.encrypt(p.token)
        s.serverName = p.serverName
        s.userName = p.userName
        s.admin = p.isAdmin
        s.deviceId = p.deviceId
        s.signedOutReason = ""
        token = p.token
        _state.value = State.Paired(p.serverUrl, p.serverName, p.userName)
        Scheduler.ensure(g.app)
    }

    /** Sign out (or the server revoked this phone). Photos on the PC are untouched. */
    fun signOut(reason: String = "") {
        g.core.cancelBackup()
        runCatching { g.core.clearSession() }
        Scheduler.cancelAll(g.app)
        g.settings.clearSession()
        g.settings.signedOutReason = reason
        token = null
        _state.value = State.Unpaired
    }

    /** The server announced its addresses (heartbeat); keep them for failover. */
    fun updateAlternates(urls: List<String>) {
        val s = g.settings
        val t = token ?: return
        if (urls.toSet() == s.altUrls) return
        s.altUrls = urls.toSet()
        runCatching { g.core.setSession(s.serverUrl, t, urls) }
    }

    private val confirming = AtomicBoolean(false)

    /**
     * A request with this phone's token was refused (401) outside the core: files, downloads,
     * pictures. The core, which knows it's talking to the paired PC, asks once; only its "signed
     * out" signs this phone out. Many refusals at once ask once.
     */
    fun confirmSignedOut() {
        if (!isPaired || !confirming.compareAndSet(false, true)) return
        g.scope.launch(Dispatchers.IO) {
            try {
                g.core.deviceStatus()
            } catch (e: FfiException) {
                check(e)
            } finally {
                confirming.set(false)
            }
        }
    }

    /** Central handling for errors from the core: a revoked token sends the app back to pairing. */
    fun check(e: Throwable) {
        if (e is FfiException.Unauthorized && isPaired) {
            signOut("This phone was signed out of CloudForm. Pair it again to keep backing up.")
        }
    }

    fun hello() = DeviceHello(
        name = Global.getString(g.app.contentResolver, Global.DEVICE_NAME) ?: "${Build.MANUFACTURER} ${Build.MODEL}",
        platform = "android",
        appVersion = BuildConfig.VERSION_NAME,
        appVersionCode = BuildConfig.VERSION_CODE.toLong(),
    )

    private companion object {
        const val TAG = "Session"
    }
}

private object TokenCrypto {
    private const val ALIAS = "cloudform-device-token"
    private const val GCM = "AES/GCM/NoPadding"

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return gen.generateKey()
    }

    fun encrypt(plain: String): String {
        val c = Cipher.getInstance(GCM).apply { init(Cipher.ENCRYPT_MODE, key()) }
        return Base64.encodeToString(c.iv + c.doFinal(plain.toByteArray()), Base64.NO_WRAP)
    }

    fun decrypt(stored: String): String {
        val b = Base64.decode(stored, Base64.NO_WRAP)
        val c = Cipher.getInstance(GCM).apply { init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, b, 0, 12)) }
        return String(c.doFinal(b, 12, b.size - 12))
    }
}

/** What's said when the PC refused this phone because it's signed out: by the core, or a request of the app's own (a 401). */
const val SIGNED_OUT = "This phone isn't signed in any more. Pair it again."

/** Plain-words message for an error from the core or the network. */
fun Throwable.plain(): String = when (this) {
    is FfiException.Network, is java.io.IOException ->
        if (Words.current.admin) "Can't reach your PC. Check that it's on and this phone is online." else "Can't reach Cloud. Check that this phone is online."
    is FfiException.Unauthorized -> SIGNED_OUT
    is FfiException.NotPaired -> "This phone isn't paired yet."
    is FfiException.Paused -> reason
    is FfiException.Server -> reason
    is FfiException.Other -> reason
    else -> message ?: "Something went wrong."
}
