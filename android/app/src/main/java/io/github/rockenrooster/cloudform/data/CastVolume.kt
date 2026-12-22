package io.github.rockenrooster.cloudform.data

import kotlin.math.roundToInt

/**
 * The TV's volume, as the phone's volume keys move it. Cast knows only the level the TV reported
 * last, and reports come late: counted from that, quick presses all ask for the same level, and a
 * held key's requests keep a slow TV busy long after it's let go. So a step counts from what was
 * asked for last, and one request is on its way at a time; what the TV reports counts again once
 * there was neither a press nor a report for [QUIET_MS]. Levels are 0..1. Main thread.
 */
class CastVolume(private val after: (Runnable, Long) -> Unit, private val cancel: (Runnable) -> Unit) {
    private var send: ((Double) -> Unit)? = null // null: no TV
    private var reported = 0.0
    private var wanted: Double? = null // asked for, the TV may still be on its way; null: its report counts
    private var sent = 0.0
    private var waiting = false // for the report of [sent]

    private val goOn = Runnable {
        waiting = false
        push()
    }
    private val settle = Runnable {
        wanted = null
        sent = reported
    }

    /** From now on the keys move this TV, which is at [level]; [send] asks it for another. */
    fun attach(level: Double, send: (Double) -> Unit) {
        detach()
        reported = level
        sent = level
        this.send = send
    }

    fun detach() {
        send = null
        wanted = null
        waiting = false
        cancel(goOn)
        cancel(settle)
    }

    /** One press of a volume key (a held one presses again and again). False without a TV. */
    fun step(up: Boolean): Boolean {
        if (send == null) return false
        val v = (wanted ?: reported) + if (up) STEP else -STEP
        wanted = (v.coerceIn(0.0, 1.0) * 1000).roundToInt() / 1000.0 // no tail of digits: the ends are exactly 0 and 1
        hold()
        push()
        return true
    }

    /** The TV says how loud it is: what was asked for, something older, or its own remote. */
    fun report(level: Double) {
        reported = level
        waiting = false
        if (wanted == null) {
            sent = level
        } else {
            hold()
            push()
        }
    }

    private fun hold() {
        cancel(settle)
        after(settle, QUIET_MS)
    }

    private fun push() {
        val v = wanted ?: return
        if (waiting || v == sent) return
        sent = v
        waiting = true
        cancel(goOn)
        after(goOn, PATIENCE_MS) // a TV that's at that level already reports nothing
        send?.invoke(v)
    }

    companion object {
        private const val STEP = 0.05
        const val QUIET_MS = 3000L
        const val PATIENCE_MS = 1000L
    }
}
