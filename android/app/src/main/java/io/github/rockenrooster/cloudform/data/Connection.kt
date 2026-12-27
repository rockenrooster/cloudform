package io.github.rockenrooster.cloudform.data

import android.net.ConnectivityManager
import android.net.TrafficStats
import android.os.Process
import android.os.SystemClock
import io.github.rockenrooster.cloudform.Graph
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.text.formatRate
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch

/** Whether the PC answers this phone right now. */
sealed interface Link {
    /** Asking: the app just opened, the network changed, or the user tapped Check. */
    data class Checking(val wasOffline: Boolean = false) : Link

    /** It answered, signed in: at [url], in [ms] milliseconds. */
    data class Connected(val url: String, val ms: Long) : Link

    /** The phone has no network at all. */
    data object NoNetwork : Link

    /** The PC didn't answer, or not as it should: [why] in plain words. */
    data class Unreachable(val why: String) : Link

    val isOffline get() = this is NoNetwork || this is Unreachable

    /** Offline, or asking again after that: the line above the tabs stays until there's an answer. */
    val showsTrouble get() = isOffline || (this is Checking && wasOffline)
}

/** How soon to ask again: while connected now and then, while not soon at first, then less often. */
internal fun nextCheckMs(link: Link, failures: Int): Long = when {
    !link.isOffline -> 15_000
    failures <= 1 -> 3_000
    failures <= 4 -> 10_000
    else -> 30_000
}

/** A check that failed while this much went over the line says the line is busy, not that the PC is gone. */
internal const val BUSY_BYTES = 64 * 1024L

/**
 * Asks the PC, signed in, whether it's there, only while the app is on screen. What the screens
 * show is always the answer to a real request, never a guess from the phone having Wi-Fi.
 */
class Connection(private val g: Graph) {
    private val _state = MutableStateFlow<Link>(Link.Checking())
    val state: StateFlow<Link> = _state

    private val asked = MutableStateFlow(0)
    private var job: Job? = null
    @Volatile private var checkedAt = 0L

    /** What Android last said about a network; null until it has. */
    @Volatile private var online: Boolean? = null

    /** The app came on screen. */
    @Synchronized
    fun start() {
        if (job?.isActive == true) return
        // What it said before the phone was put away may no longer hold.
        if (SystemClock.elapsedRealtime() - checkedAt > 60_000) _state.value = Link.Checking()
        job = g.scope.launch(Dispatchers.IO) { combine(asked, g.session.state) { _, s -> s is Session.State.Paired }.collectLatest { if (it) keepAsking() else _state.value = Link.Checking() } }
    }

    @Synchronized
    fun stop() {
        job?.cancel()
        job = null
    }

    /** Asks again now. */
    fun check() {
        _state.value = Link.Checking(_state.value.showsTrouble)
        asked.value++
    }

    /** A picture or video didn't come: still there? Asked quietly, and not for each of a screenful. */
    fun doubt() {
        val now = SystemClock.elapsedRealtime()
        if (_state.value !is Link.Connected || now - checkedAt < 3_000) return
        checkedAt = now
        asked.value++
    }

    fun network(there: Boolean) {
        online = there
        check()
    }

    private suspend fun keepAsking() {
        var failures = 0
        while (true) {
            val now = ask()
            failures = if (now.isOffline) failures + 1 else 0
            _state.value = now
            checkedAt = SystemClock.elapsedRealtime()
            delay(nextCheckMs(now, failures))
        }
    }

    private suspend fun ask(): Link {
        if (!(online ?: (g.app.getSystemService(ConnectivityManager::class.java).activeNetwork != null))) return Link.NoNetwork
        val before = _state.value
        val moved = Traffic.total()
        val first = askOnce()
        if (!first.isOffline || before !is Link.Connected) return first
        // One lost answer isn't a lost PC (a connection it closed meanwhile, a line full of photos).
        if (Traffic.total() - moved > BUSY_BYTES) return before
        return askOnce()
    }

    private suspend fun askOnce(): Link = try {
        val r = g.core.checkConnection()
        val now = System.currentTimeMillis()
        if (now - g.settings.lastConnectedAt !in 0..60_000) g.settings.lastConnectedAt = now
        Link.Connected(r.url, r.ms.toLong())
    } catch (e: FfiException) {
        g.session.check(e)
        Link.Unreachable(e.plain())
    }
}

/** What the app's connection line says: a few words, and the longer story for Account. */
data class LinkWords(val title: String, val detail: String)

/** [last]: when the PC last answered ("5 minutes ago"), or null if it never has. */
fun linkWords(link: Link, w: Words, last: String?): LinkWords {
    val since = last?.let { " Last connected $it." } ?: ""
    return when (link) {
        is Link.Checking -> LinkWords("Connecting to ${w.pc}…", "Asking whether it answers.")
        is Link.Connected -> LinkWords("Connected to ${w.pc}", "${link.url.substringAfter("://")} · answers in ${link.ms} ms")
        Link.NoNetwork -> LinkWords("This phone is offline", "No Wi-Fi or mobile data.$since")
        is Link.Unreachable -> LinkWords("Not connected to ${w.pc}", link.why + since)
    }
}

/** Bytes a second, up and down. */
data class Rates(val up: Long, val down: Long) {
    override fun toString() = "↑ ${formatRate(up)}  ↓ ${formatRate(down)}"
}

/** Speed over the last few looks at two ever-growing counters: steady enough to read, quick to follow. */
internal class RateMeter(private val looks: Int = 3) {
    private class Look(val at: Long, val up: Long, val down: Long)

    private val seen = ArrayDeque<Look>()

    fun add(atMs: Long, up: Long, down: Long): Rates {
        // A counter that went back started over: so does the measuring.
        seen.lastOrNull()?.let { if (up < it.up || down < it.down) seen.clear() }
        seen += Look(atMs, up, down)
        while (seen.size > looks + 1) seen.removeFirst()
        val a = seen.first()
        val ms = atMs - a.at
        return if (ms <= 0) Rates(0, 0) else Rates((up - a.up) * 1000 / ms, (down - a.down) * 1000 / ms)
    }
}

/**
 * What the app sends and receives, as Android counts it for the whole app: backups, uploads,
 * downloads, pictures and videos alike, as the bytes go over the network.
 */
class Traffic(g: Graph) {
    /** Live speeds; measured only while something shows them. */
    val rates: StateFlow<Rates> = flow {
        val meter = RateMeter()
        while (true) {
            emit(meter.add(SystemClock.elapsedRealtime(), up(), down()))
            delay(1_000)
        }
    }.stateIn(g.scope, SharingStarted.WhileSubscribed(replayExpirationMillis = 0), Rates(0, 0))

    companion object {
        private val uid = Process.myUid()
        private fun up() = TrafficStats.getUidTxBytes(uid).coerceAtLeast(0)
        private fun down() = TrafficStats.getUidRxBytes(uid).coerceAtLeast(0)
        fun total() = up() + down()
    }
}
