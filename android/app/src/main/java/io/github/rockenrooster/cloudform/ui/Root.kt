package io.github.rockenrooster.cloudform.ui

import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.PhotoAlbum
import androidx.compose.material.icons.filled.PhotoLibrary
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.PhotoAlbum
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.NavHostController
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import io.github.rockenrooster.cloudform.data.Session
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.albums.AlbumScreen
import io.github.rockenrooster.cloudform.ui.albums.AlbumsScreen
import io.github.rockenrooster.cloudform.ui.albums.CreateAlbumScreen
import io.github.rockenrooster.cloudform.ui.backup.BackupHeadline
import io.github.rockenrooster.cloudform.ui.backup.BackupStatusScreen
import io.github.rockenrooster.cloudform.ui.backup.rememberBackupHeadline
import io.github.rockenrooster.cloudform.ui.backup.PhoneFoldersScreen
import io.github.rockenrooster.cloudform.ui.backup.PhoneFolderScreen
import io.github.rockenrooster.cloudform.ui.backup.PhoneScreen
import io.github.rockenrooster.cloudform.ui.files.CloudFolderScreen
import io.github.rockenrooster.cloudform.ui.files.FilesScreen
import io.github.rockenrooster.cloudform.ui.files.PhoneDocsScreen
import io.github.rockenrooster.cloudform.ui.files.UploadsScreen
import io.github.rockenrooster.cloudform.ui.gallery.MemoriesLane
import io.github.rockenrooster.cloudform.ui.gallery.MemoryViewer
import io.github.rockenrooster.cloudform.ui.gallery.SelectionBar
import io.github.rockenrooster.cloudform.ui.gallery.fullWidth
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.ui.Alignment
import androidx.compose.ui.unit.dp
import io.github.rockenrooster.cloudform.ui.gallery.TimelineGrid
import io.github.rockenrooster.cloudform.ui.gallery.TimelineViewModel
import io.github.rockenrooster.cloudform.ui.onboarding.BatteryChecklist
import io.github.rockenrooster.cloudform.ui.onboarding.Onboarding
import io.github.rockenrooster.cloudform.ui.search.SearchScreen
import io.github.rockenrooster.cloudform.ui.settings.TrashScreen
import io.github.rockenrooster.cloudform.ui.settings.SettingsScreen
import io.github.rockenrooster.cloudform.ui.theme.CloudformTheme
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.ui.viewer.ViewerController
import io.github.rockenrooster.cloudform.ui.viewer.ViewerOverlay

/** Screens navigate with this; it is the app's single NavHostController. */
val LocalNav = staticCompositionLocalOf<NavHostController> { error("No NavHost") }

private const val ScreenFadeMs = 350

/** The photo viewer drawn above everything (grids open it from a cell). */
val LocalViewer = staticCompositionLocalOf<ViewerController> { error("No viewer") }

private data class Tab(val route: String, val label: String, val icon: ImageVector, val selectedIcon: ImageVector)

private val tabs = listOf(
    Tab("photos", "Photos", Icons.Outlined.PhotoLibrary, Icons.Filled.PhotoLibrary),
    Tab("albums", "Albums", Icons.Outlined.PhotoAlbum, Icons.Filled.PhotoAlbum),
    Tab("folders", "Files", Icons.Outlined.Folder, Icons.Filled.Folder),
    Tab("search", "Search", Icons.Outlined.Search, Icons.Filled.Search),
)

/** Onboarding until the phone is paired and set up; then the app. */
@Composable
fun CloudformRoot(pendingLink: MutableState<String?>, openRoute: MutableState<String?>) {
    val g = LocalContext.current.graph
    val session by g.session.state.collectAsStateWithLifecycle()
    CloudformTheme(g.settings.theme) {
        // A Surface gives every screen the theme's background and text color (onBackground);
        // testTagsAsResourceId lets the macrobenchmark find the timeline by its test tag.
        Surface(
            modifier = Modifier.fillMaxSize().semantics { testTagsAsResourceId = true },
            color = MaterialTheme.colorScheme.background,
        ) {
            if (session is Session.State.Unpaired || !g.settings.onboarded) {
                Onboarding(pendingLink)
            } else {
                MainScaffold(openRoute)
            }
        }
    }
}

@Composable
private fun MainScaffold(openRoute: MutableState<String?>) {
    val nav = rememberNavController()
    val viewer = remember { ViewerController() }
    val entry by nav.currentBackStackEntryAsState()
    val current = entry?.destination?.route
    // Routes from notifications (cloudform://open/backup, .../battery, ...).
    val pending = openRoute.value
    LaunchedEffect(pending) {
        if (pending != null) {
            nav.navigate(pending) { launchSingleTop = true }
            openRoute.value = null
        }
    }
    CompositionLocalProvider(LocalNav provides nav, LocalViewer provides viewer) {
        Box(Modifier.fillMaxSize()) {
            Scaffold(
                bottomBar = {
                    AnimatedVisibility(visible = tabs.any { it.route == current }) {
                        NavigationBar {
                            tabs.forEach { t ->
                                val selected = current == t.route
                                NavigationBarItem(
                                    selected = selected,
                                    onClick = {
                                        nav.navigate(t.route) {
                                            popUpTo(nav.graph.findStartDestination().id) { saveState = true }
                                            launchSingleTop = true
                                            restoreState = true
                                        }
                                    },
                                    icon = { Icon(if (selected) t.selectedIcon else t.icon, null) },
                                    label = { Text(t.label) },
                                )
                            }
                        }
                    }
                },
            ) { padding ->
                // Quick crossfades between screens (the library's default is a slow 700 ms).
                NavHost(
                    nav,
                    startDestination = "photos",
                    enterTransition = { fadeIn(tween(ScreenFadeMs)) },
                    exitTransition = { fadeOut(tween(ScreenFadeMs)) },
                    popEnterTransition = { fadeIn(tween(ScreenFadeMs)) },
                    popExitTransition = { fadeOut(tween(ScreenFadeMs)) },
                ) {
                    composable("photos") { PhotosScreen(padding) }
                    composable("albums") { AlbumsScreen(padding) }
                    composable("folders") { FilesScreen(padding) }
                    composable("search") { SearchScreen(padding) }
                    composable("album/{id}") { e -> AlbumScreen(e.arguments?.getString("id").orEmpty()) }
                    composable("albums/new") { CreateAlbumScreen() }
                    composable(
                        "folder/{lib}?dir={dir}",
                        arguments = listOf(
                            navArgument("lib") { type = NavType.LongType },
                            navArgument("dir") { type = NavType.StringType; defaultValue = "" },
                        ),
                    ) { e -> CloudFolderScreen(e.arguments?.getLong("lib") ?: 0, e.arguments?.getString("dir").orEmpty()) }
                    composable("uploads") { UploadsScreen() }
                    composable(
                        "phone-docs?tree={tree}&doc={doc}&name={name}",
                        arguments = listOf(
                            navArgument("tree") { type = NavType.StringType; defaultValue = "" },
                            navArgument("doc") { type = NavType.StringType; defaultValue = "" },
                            navArgument("name") { type = NavType.StringType; defaultValue = "" },
                        ),
                    ) { e -> PhoneDocsScreen(e.arguments?.getString("tree").orEmpty(), e.arguments?.getString("doc").orEmpty(), e.arguments?.getString("name").orEmpty()) }
                    composable("backup") { BackupStatusScreen() }
                    composable("phone-folders") { PhoneFoldersScreen() }
                    composable("phone") { PhoneScreen() }
                    composable(
                        "phone-folder/{id}?name={name}",
                        arguments = listOf(navArgument("name") { type = NavType.StringType; defaultValue = "" }),
                    ) { e -> PhoneFolderScreen(e.arguments?.getString("id").orEmpty(), e.arguments?.getString("name").orEmpty()) }
                    composable("battery") { BatteryScreen() }
                    composable("settings") { SettingsScreen() }
                    composable("trash") { TrashScreen() }
                }
            }
            ViewerOverlay(viewer)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PhotosScreen(padding: PaddingValues) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val vm: TimelineViewModel = viewModel()
    val server = g.session.serverUrl ?: return
    val backup = rememberBackupHeadline()
    var story by remember { mutableStateOf<Int?>(null) } // the memory open full screen
    val extra = LocalExtraColors.current
    // Back on Photos (app reopened, or back from another screen): pick up what changed on the PC.
    LifecycleStartEffect(vm) {
        vm.refresh()
        onStopOrDispose { }
    }
    Scaffold(
        modifier = Modifier.padding(bottom = padding.calculateBottomPadding()),
        topBar = {
            if (vm.selection.isEmpty()) {
                TopAppBar(
                    title = {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                            AppMark(30.dp)
                            Text("Photos")
                        }
                    },
                    actions = {
                        IconButton(onClick = { nav.navigate("backup") }) {
                            Icon(
                                backup.icon,
                                contentDescription = "Backup: ${backup.title}",
                                tint = when (backup.tone) {
                                    BackupHeadline.Tone.Problem -> extra.warning
                                    BackupHeadline.Tone.Busy -> MaterialTheme.colorScheme.primary
                                    else -> MaterialTheme.colorScheme.onSurface
                                },
                            )
                        }
                        IconButton(onClick = { nav.navigate("settings") }) { Icon(Icons.Outlined.Settings, "Settings") }
                    },
                )
            } else {
                SelectionBar(vm.selection)
            }
        },
    ) { pad ->
        val empty = vm.source.loaded && vm.source.layout.totalItems == 0
        PullToRefreshBox(isRefreshing = vm.syncing && !empty, onRefresh = { vm.sync() }, modifier = Modifier.padding(top = pad.calculateTopPadding())) {
            val err = vm.syncError
            when {
                empty && vm.syncing -> Loading(label = "Getting your library from your PC…")
                vm.source.loaded && vm.source.layout.totalItems == 0 && err != null ->
                    StateMessage(Icons.Outlined.CloudOff, "Can't reach your PC", err, action = "Try again") { vm.sync() }
                vm.source.loaded && vm.source.layout.totalItems == 0 ->
                    Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                        StateMessage(
                            Icons.Outlined.PhotoLibrary, "No photos yet",
                            "Photos appear here once your PC has scanned its folders or this phone has backed up.",
                        )
                    }
                !vm.source.loaded -> Loading()
                else -> Box(Modifier.fillMaxSize()) {
                    val memories = vm.memories
                    TimelineGrid(
                        vm.source, vm.selection, server,
                        modifier = Modifier.testTag("timeline"),
                        contentPadding = PaddingValues(bottom = Tokens.Space.xl),
                        headerCount = if (memories.isEmpty()) 0 else 1,
                    ) {
                        if (memories.isNotEmpty()) {
                            fullWidth("memories") {
                                MemoriesLane(memories, server) { m -> story = memories.indexOf(m) }
                            }
                        }
                    }
                    if (err != null) {
                        Banner(err, extra.warning, Modifier.padding(Tokens.Space.md)) { vm.sync() }
                    }
                }
            }
        }
    }
    story?.let { MemoryViewer(vm.memories, it, server) { story = null } }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun BatteryScreen() {
    val nav = LocalNav.current
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Keep backups running") },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
            )
        },
    ) { pad ->
        BatteryChecklist(
            Modifier.padding(pad).padding(Tokens.Space.lg).verticalScroll(rememberScrollState()),
        )
    }
}
