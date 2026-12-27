package io.github.rockenrooster.cloudform.text

import android.text.format.DateUtils
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

// Numbers, sizes, dates and plurals in plain words: for screens, notifications and workers alike.

/** 1.2 TB, 20 GB, 4.4 MB, 185 KB: decimal units, as Android and the web app show sizes. */
fun formatBytes(bytes: Long): String {
    val units = arrayOf("B", "KB", "MB", "GB", "TB")
    var v = bytes.toDouble()
    var i = 0
    while (v >= 1000 && i < units.lastIndex) {
        v /= 1000
        i++
    }
    return if (i == 0) "$bytes B" else String.format(Locale.getDefault(), if (v < 10) "%.1f %s" else "%.0f %s", v, units[i])
}

/** "4.2 MB/s"; less than a kilobyte a second is as good as nothing. */
fun formatRate(perSecond: Long): String = if (perSecond < 1000) "0 KB/s" else "${formatBytes(perSecond)}/s"

/** Date and time as they were where the photo was taken (no raw UTC offset in the text). */
fun formatTaken(takenAt: Long, tzMinutes: Int?, style: FormatStyle = FormatStyle.MEDIUM): String =
    DateTimeFormatter.ofLocalizedDateTime(style, FormatStyle.SHORT).format(takenLocal(takenAt, tzMinutes))

/** When it was taken, on the clock where it was taken (this phone's zone when that's not known). */
fun takenLocal(takenAt: Long, tzMinutes: Int?): LocalDateTime {
    val zone = tzMinutes?.let { ZoneOffset.ofTotalSeconds(it * 60) } ?: ZoneId.systemDefault()
    return Instant.ofEpochMilli(takenAt).atZone(zone).toLocalDateTime()
}

/** "3:42 PM": the time it was taken. */
fun formatTime(takenAt: Long, tzMinutes: Int?): String = DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).format(takenLocal(takenAt, tzMinutes))

fun formatDay(takenAt: Long, tzMinutes: Int?): String {
    val zone = tzMinutes?.let { ZoneOffset.ofTotalSeconds(it * 60) } ?: ZoneId.systemDefault()
    return DateTimeFormatter.ofLocalizedDate(FormatStyle.LONG).withZone(zone).format(Instant.ofEpochMilli(takenAt))
}

private val dayThisYear = DateTimeFormatter.ofPattern("EEE, MMM d")
private val dayOtherYear = DateTimeFormatter.ofPattern("EEE, MMM d, yyyy")

/** A day's title in a grid: "Today", "Yesterday", "Sat, Nov 28", or "Sat, Nov 28, 2024" in another year. */
fun dayTitle(day: LocalDate, today: LocalDate = LocalDate.now()): String = when (day) {
    today -> "Today"
    today.minusDays(1) -> "Yesterday"
    else -> (if (day.year == today.year) dayThisYear else dayOtherYear).format(day)
}

fun relativeTime(ms: Long): String {
    if (ms <= 0) return "never"
    val now = System.currentTimeMillis()
    // Under a minute, or a moment ahead (the PC's clock can run ahead of the phone's): not "In 0 minutes".
    if (now - ms < DateUtils.MINUTE_IN_MILLIS) return "just now"
    return DateUtils.getRelativeTimeSpanString(ms, now, DateUtils.MINUTE_IN_MILLIS).toString()
}

/** 1234 → "1,234", grouped the phone's way. */
fun grouped(n: Long): String = String.format(Locale.getDefault(), "%,d", n)
fun grouped(n: ULong): String = grouped(n.toLong())

/** "1 photo", "2 photos", "1,234 photos". */
fun plural(n: Long, one: String, many: String = one + "s"): String = if (n == 1L) "1 $one" else "${grouped(n)} $many"
fun plural(n: ULong, one: String, many: String = one + "s"): String = plural(n.toLong(), one, many)
fun plural(n: Int, one: String, many: String = one + "s"): String = plural(n.toLong(), one, many)

fun formatDuration(ms: Long): String {
    val s = ms / 1000
    return if (s >= 3600) String.format(Locale.ROOT, "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60)
    else String.format(Locale.ROOT, "%d:%02d", s / 60, s % 60)
}
