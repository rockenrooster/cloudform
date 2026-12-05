package io.github.rockenrooster.cloudform.ui.onboarding

/** "192.168.1.20:8420" → http (a PC at home answers on an address and port); a bare name → https. */
internal fun withScheme(address: String): String {
    val a = address.trim()
    if (a.contains("://")) return a
    val host = a.substringBefore('/')
    val local = host.contains(':') || host.substringBefore(':').all { it.isDigit() || it == '.' } ||
        host == "localhost" || host.endsWith(".local") || host.endsWith(".lan")
    return (if (local) "http://" else "https://") + a
}

/**
 * [text] as a whole pairing link, one that carries its code: the web app's `<server>/pair/<code>`
 * (http(s):// added when typed without) or the app link `cloudform://pair?...`. Null for anything
 * else, such as a bare address.
 */
internal fun wholePairLink(text: String): String? {
    val t = text.trim()
    return when {
        t.startsWith("cloudform:", ignoreCase = true) || t.startsWith("trueform:", ignoreCase = true) -> t
        t.contains("/pair/") -> withScheme(t)
        else -> null
    }
}

/** The server part of an address or any link from it: `192.168.1.20:8420/app` → `http://192.168.1.20:8420`. */
internal fun serverOf(address: String): String? {
    val a = withScheme(address.trim())
    val scheme = a.substringBefore("://")
    val host = a.substringAfter("://").substringBefore('/').substringBefore('?').substringBefore('#')
    return if (host.isBlank() || scheme.isBlank()) null else "$scheme://$host"
}

/** A code as typed ("abcd efgh", "ABCD-EFGH") in the form the web app shows it: `ABCD-EFGH`. */
internal fun tidyCode(code: String): String {
    val c = code.filter { it.isLetterOrDigit() }.uppercase()
    return if (c.length == 8) c.take(4) + "-" + c.drop(4) else c
}

/**
 * The pairing link for what was typed on the "Enter a pairing code" screen: a whole link as it
 * is; otherwise the address's server and the code, as the web app's link. Null while either is
 * missing.
 */
internal fun pairLinkFrom(address: String, code: String): String? {
    wholePairLink(address)?.let { return it }
    val server = serverOf(address) ?: return null
    val c = tidyCode(code)
    if (c.isEmpty()) return null
    return "$server/pair/$c"
}
