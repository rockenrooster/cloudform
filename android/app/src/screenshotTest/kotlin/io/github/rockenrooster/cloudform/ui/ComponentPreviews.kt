package io.github.rockenrooster.cloudform.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Download
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.LibraryAdd
import androidx.compose.material.icons.outlined.Palette
import androidx.compose.material.icons.outlined.QrCodeScanner
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.tooling.preview.Preview
import com.android.tools.screenshot.PreviewTest
import io.github.rockenrooster.cloudform.ui.gallery.ActionBar
import io.github.rockenrooster.cloudform.ui.gallery.BarAction
import io.github.rockenrooster.cloudform.ui.theme.CloudformTheme
import io.github.rockenrooster.cloudform.ui.theme.ThemeMode
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.ui.viewer.ChromeAction
import io.github.rockenrooster.cloudform.ui.viewer.ViewerHeader

// The shared pieces, each in the dark and the light theme, at the normal font and a big one. They are
// previews in Android Studio and screenshot tests: `gradlew updateDebugScreenshotTest` takes new
// reference pictures, `gradlew validateDebugScreenshotTest` compares against them.

// No names: the screenshot plugin would name every function's picture after them, so they'd overwrite each other.
@Preview(widthDp = 360)
@Preview(widthDp = 360, fontScale = 1.3f)
annotation class Sizes

/** [content] twice: on the dark theme, then on the light one. */
@Composable
private fun BothThemes(content: @Composable () -> Unit) {
    Column {
        for (mode in listOf(ThemeMode.Dark, ThemeMode.Light)) {
            CloudformTheme(mode) {
                Surface(color = MaterialTheme.colorScheme.background) {
                    Box(Modifier.fillMaxWidth().padding(Tokens.Space.md)) { content() }
                }
            }
        }
    }
}

@PreviewTest
@Sizes
@Composable
fun CalloutsPreview() = BothThemes {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
        Callout("New photos back up on their own over Wi-Fi.")
        Callout("Background use is limited for Cloudform, so new photos can wait until you open the app.", Tone.Warning, title = "Android may stop backups", action = "Fix")
        Callout("Can't reach Cloud. Check that this phone is online.", Tone.Error, action = "Try again")
    }
}

@PreviewTest
@Sizes
@Composable
fun SettingsRowsPreview() = BothThemes {
    Column {
        GroupHeader("Settings")
        CardGroup {
            NavRow(Icons.Outlined.Image, "Viewing", "Original on Wi-Fi · 1600 px on mobile data") {}
            DropdownRow("Theme", listOf("dark" to "Dark", "light" to "Light"), "dark", icon = Icons.Outlined.Palette) {}
            Toggle("Back up over mobile data", "Off: backups wait for Wi-Fi.", checked = false) {}
            Toggle("Only while charging", "Saves battery during big first backups.", checked = true) {}
        }
        Hint("Updates install by themselves: Cloud at night, then this phone after it.")
    }
}

@PreviewTest
@Sizes
@Composable
fun StateMessagePreview() = BothThemes {
    StateMessage(Icons.Outlined.CloudOff, "Can't reach Cloud", "Can't reach Cloud. Check that this phone is online.", action = "Try again")
}

@PreviewTest
@Sizes
@Composable
fun FormPreview() = BothThemes {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
        PasswordField("x7q", {}, "Password", Modifier.fillMaxWidth())
        Button(onClick = {}, modifier = Modifier.fillMaxWidth()) { IconLabel(Icons.Outlined.QrCodeScanner, "Scan pairing code") }
    }
}

@PreviewTest
@Sizes
@Composable
fun ActionBarPreview() = BothThemes {
    // The photo bar's four: "Add to album" takes a second line when it can't fit on one.
    ActionBar {
        BarAction(Icons.Outlined.Share, "Share") {}
        BarAction(Icons.Outlined.Download, "Save") {}
        BarAction(Icons.Outlined.LibraryAdd, "Add to album") {}
        BarAction(Icons.Outlined.Delete, "Delete", danger = true) {}
    }
}

/** The viewer's chrome is always dark, over a picture. */
@PreviewTest
@Sizes
@Composable
fun ViewerChromePreview() = CloudformTheme(ThemeMode.Dark) {
    Surface(color = Color.Black) {
        Column {
            ViewerHeader("Mon, Nov 30", "6:05 PM · signal-2024-03.jpg", onClose = {})
            Row(Modifier.padding(Tokens.Space.md).height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                ChromeAction(Icons.Outlined.Share, "Share") {}
                ChromeAction(Icons.Filled.Favorite, "Favorite", on = true) {}
                ChromeAction(Icons.Outlined.LibraryAdd, "Add to album") {}
                ChromeAction(Icons.Outlined.Info, "Info") {}
            }
        }
    }
}
