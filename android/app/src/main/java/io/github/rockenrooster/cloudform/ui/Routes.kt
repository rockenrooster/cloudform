package io.github.rockenrooster.cloudform.ui

import android.net.Uri
import io.github.rockenrooster.cloudform.ui.albums.Collection
import io.github.rockenrooster.cloudform.ui.settings.SettingsPage

/**
 * Every screen's address in one place: the patterns the NavHost registers ([Root]), and builders for
 * the calls, so a typo can't send anyone nowhere. Ids and names are encoded (Navigation decodes them).
 * Notifications open [BACKUP], [BATTERY] and [UPLOADS] by name (`cloudform://open/backup`).
 */
object Routes {
    // The four tabs.
    const val PHOTOS = "photos"
    const val ALBUMS = "albums"
    const val FILES = "folders"
    const val SEARCH = "search"

    const val ACCOUNT = "account"
    const val BACKUP = "backup"
    const val BATTERY = "battery"
    const val PHONE = "phone"
    const val PHONE_FOLDERS = "phone-folders"
    const val TRASH = "trash"
    const val UPLOADS = "uploads"
    const val NEW_ALBUM = "albums/new"

    const val ALBUM = "album/{id}"
    fun album(id: String) = "album/${Uri.encode(id)}"

    const val ADD_TO_ALBUM = "album-add/{id}"
    fun addToAlbum(id: String) = "album-add/${Uri.encode(id)}"

    const val COLLECTION = "collection/{kind}?year={year}"
    fun collection(kind: Collection, year: Int = 0) = "collection/${kind.name}?year=$year"

    /** A folder in a library in Cloud (Files). */
    const val FOLDER = "folder/{lib}?dir={dir}"
    fun folder(libraryId: Long, dir: String) = "folder/$libraryId?dir=${Uri.encode(dir)}"

    const val PHONE_FOLDER = "phone-folder/{id}?name={name}"
    fun phoneFolder(id: String, name: String) = "phone-folder/${Uri.encode(id)}?name=${Uri.encode(name)}"

    const val PHONE_DOCS = "phone-docs?tree={tree}&doc={doc}&name={name}"
    fun phoneDocs(tree: String, doc: String, name: String) = "phone-docs?tree=${Uri.encode(tree)}&doc=${Uri.encode(doc)}&name=${Uri.encode(name)}"

    const val SETTINGS = "settings/{page}"
    fun settings(page: SettingsPage) = "settings/${page.name}"
}
