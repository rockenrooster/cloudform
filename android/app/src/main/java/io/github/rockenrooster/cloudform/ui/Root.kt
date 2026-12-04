package io.github.rockenrooster.cloudform.ui

import androidx.compose.animation.AnimatedContentTransitionScope
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.ExperimentalSharedTransitionApi
import androidx.compose.animation.SharedTransitionLayout
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.PhotoAlbum
import androidx.compose.material.icons.filled.PhotoLibrary
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.PhotoAlbum
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NamedNavArgument
import androidx.navigation.NavBackStackEntry
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.NavGraphBuilder
import androidx.navigation.NavHostController
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import io.github.rockenrooster.cloudform.data.Session
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.albums.AddPhotosScreen
import io.github.rockenrooster.cloudform.ui.albums.AlbumScreen
import io.github.rockenrooster.cloudform.ui.albums.AlbumsScreen
import io.github.rockenrooster.cloudform.ui.albums.CollectionScreen
import io.github.rockenrooster.cloudform.ui.albums.CreateAlbumScreen
import io.github.rockenrooster.cloudform.work.BackupHeadline
import io.github.rockenrooster.cloudform.ui.backup.image
import io.github.rockenrooster.cloudform.ui.backup.BackupStatusScreen
import io.github.rockenrooster.cloudform.ui.backup.PhoneFolderScreen
import io.github.rockenrooster.cloudform.ui.backup.PhoneFoldersScreen
import io.github.rockenrooster.cloudform.ui.backup.PhoneScreen
import io.github.rockenrooster.cloudform.ui.backup.rememberBackupHeadline
import io.github.rockenrooster.cloudform.ui.files.CloudFolderScreen
import io.github.rockenrooster.cloudform.ui.files.FilesScreen
import io.github.rockenrooster.cloudform.ui.files.PhoneDocsScreen
import io.github.rockenrooster.cloudform.ui.files.UploadsScreen
import io.github.rockenrooster.cloudform.ui.gallery.MemoriesLane
import io.github.rockenrooster.cloudform.ui.gallery.MemoryViewer
import io.github.rockenrooster.cloudform.ui.gallery.SelectionActions
import io.github.rockenrooster.cloudform.ui.gallery.SelectionBar
import io.github.rockenrooster.cloudform.ui.gallery.TimelineGrid
import io.github.rockenrooster.cloudform.ui.gallery.TimelineViewModel
import io.github.rockenrooster.cloudform.ui.gallery.fullWidth
import io.github.rockenrooster.cloudform.ui.onboarding.BatteryChecklist
import io.github.rockenrooster.cloudform.ui.onboarding.Onboarding
import io.github.rockenrooster.cloudform.ui.search.SearchScreen
import io.github.rockenrooster.cloudform.ui.settings.SettingsPage
import io.github.rockenrooster.cloudform.ui.settings.SettingsScreen
import io.github.rockenrooster.cloudform.ui.settings.TrashScreen
import io.github.rockenrooster.cloudform.ui.theme.CloudformTheme
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.ui.viewer.ViewerController
import io.github.rockenrooster.cloudform.ui.viewer.ViewerOverlay
import io.github.rockenrooster.cloudform.ui.viewer.CastButton

/** Screens navigate with this; it is the app's single NavHostController. */
val LocalNav = staticCompositionLocalOf<NavHostController> { error("No NavHost") }

/** The photo viewer drawn above everything (grids open it from a cell). */
val LocalViewer = staticCompositionLocalOf<ViewerController> { error("No viewer") }

private data class Tab(val route: String, val label: String, val icon: ImageVector, val selectedIcon: ImageVector)

private val tabs = listOf(
    Tab("photos", "Photos", Icons.Outlined.PhotoLibrary, Icons.Filled.PhotoLibrary),
    Tab("albums", "Albums", Icons.Outlined.PhotoAlbum, Icons.Filled.PhotoAlbum),
    Tab("folders", "Files", Icons.Outlined.Folder, Icons.Filled.Folder),
    Tab("search", "Search", Icons.Outlined.Search, Icons.Filled.Search),
)

private val tabRoutes = tabs.map { it.route }.toSet()

// Moving between tabs: a quick fade through. Into a screen and back: a short slide with a fade, which
// the predictive back gesture plays by hand.
/** Between tabs, Material's fade through: the old screen goes quickly, the new one comes just after. */
private const val TabOutMs = 80
private const val TabInMs = 200

/** A pushed screen's fade, under its slide (Tokens.Motion.page). */
private const val PushInMs = 200
private const val PushInDelayMs = 60
private const val PushOutMs = 120
private val Emphasized = Tokens.Motion.easeEmphasized.let { CubicBezierEasing(it[0], it[1], it[2], it[3]) }

private fun AnimatedContentTransitionScope<NavBackStackEntry>.betweenTabs() =
    initialState.destination.route in tabRoutes && targetState.destination.route in tabRoutes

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

/** A destination that knows its own enter/exit animation (for pictures that move between screens). */
private fun NavGraphBuilder.screen(
    route: String,
    arguments: List<NamedNavArgument> = emptyList(),
    content: @Composable (NavBackStackEntry) -> Unit,
) = composable(route, arguments) { e -> CompositionLocalProvider(LocalScreenScope provides this) { content(e) } }

@OptIn(ExperimentalSharedTransitionApi::class)
@Composable
private fun MainScaffold(openRoute: MutableState<String?>) {
    val nav = rememberNavController()
    val viewer = remember { ViewerController() }
    val chrome = remember { Chrome() }
    val scope = rememberCoroutineScope()
    val snack = remember { Snack(scope) }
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
    CompositionLocalProvider(LocalNav provides nav, LocalViewer provides viewer, LocalChrome provides chrome, LocalSnack provides snack) {
        Box(Modifier.fillMaxSize()) {
            val showTabs = current in tabRoutes && chrome.selectionBars == 0
            Scaffold(
                bottomBar = {
                    AnimatedVisibility(
                        visible = showTabs,
                        enter = expandVertically(tween(Tokens.Motion.slow)) + fadeIn(tween(Tokens.Motion.slow)),
                        exit = shrinkVertically(tween(Tokens.Motion.slow)) + fadeOut(tween(Tokens.Motion.base)),
                    ) {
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
                SharedTransitionLayout {
                    CompositionLocalProvider(LocalShared provides this) {
                        NavHost(
                            nav,
                            startDestination = "photos",
                            enterTransition = {
                                if (betweenTabs()) fadeIn(tween(TabInMs, delayMillis = TabOutMs)) + scaleIn(tween(TabInMs, delayMillis = TabOutMs), initialScale = 0.98f)
                                else slideInHorizontally(tween(Tokens.Motion.page, easing = Emphasized)) { it / 8 } + fadeIn(tween(PushInMs, delayMillis = PushInDelayMs))
                            },
                            exitTransition = {
                                if (betweenTabs()) fadeOut(tween(TabOutMs))
                                else slideOutHorizontally(tween(Tokens.Motion.page, easing = Emphasized)) { -it / 8 } + fadeOut(tween(PushOutMs))
                            },
                            popEnterTransition = {
                                if (betweenTabs()) fadeIn(tween(TabInMs, delayMillis = TabOutMs))
                                else slideInHorizontally(tween(Tokens.Motion.page, easing = Emphasized)) { -it / 8 } + fadeIn(tween(PushInMs, delayMillis = PushInDelayMs))
                            },
                            popExitTransition = {
                                if (betweenTabs()) fadeOut(tween(TabOutMs))
                                else slideOutHorizontally(tween(Tokens.Motion.page, easing = Emphasized)) { it / 8 } + fadeOut(tween(PushOutMs))
                            },
                        ) {
                            screen("photos") { PhotosScreen(padding) }
                            screen("albums") { AlbumsScreen(padding) }
                            screen("folders") { FilesScreen(padding) }
                            screen("search") { SearchScreen(padding) }
                            screen("album/{id}") { e -> AlbumScreen(e.arguments?.getString("id").orEmpty()) }
                            screen("album-add/{id}") { e -> AddPhotosScreen(e.arguments?.getString("id").orEmpty()) }
                            screen("albums/new") { CreateAlbumScreen() }
                            screen("favorites") { CollectionScreen("favorites") }
                            screen("videos") { CollectionScreen("videos") }
                            screen("recent") { CollectionScreen("recent") }
                            screen("year/{y}", listOf(navArgument("y") { type = NavType.IntType })) { e ->
                                CollectionScreen("year", year = e.arguments?.getInt("y") ?: 0)
                            }
                            screen(
                                "folder/{lib}?dir={dir}",
                                listOf(
                                    navArgument("lib") { type = NavType.LongType },
                                    navArgument("dir") { type = NavType.StringType; defaultValue = "" },
                                ),
                            ) { e -> CloudFolderScreen(e.arguments?.getLong("lib") ?: 0, e.arguments?.getString("dir").orEmpty()) }
                            screen("uploads") { UploadsScreen() }
                            screen(
                                "phone-docs?tree={tree}&doc={doc}&name={name}",
                                listOf(
                                    navArgument("tree") { type = NavType.StringType; defaultValue = "" },
                                    navArgument("doc") { type = NavType.StringType; defaultValue = "" },
                                    navArgument("name") { type = NavType.StringType; defaultValue = "" },
                                ),
                            ) { e -> PhoneDocsScreen(e.arguments?.getString("tree").orEmpty(), e.arguments?.getString("doc").orEmpty(), e.arguments?.getString("name").orEmpty()) }
                            screen("backup") { BackupStatusScreen() }
                            screen("phone-folders") { PhoneFoldersScreen() }
                            screen("phone") { PhoneScreen() }
                            screen(
                                "phone-folder/{id}?name={name}",
                                listOf(navArgument("name") { type = NavType.StringType; defaultValue = "" }),
                            ) { e -> PhoneFolderScreen(e.arguments?.getString("id").orEmpty(), e.arguments?.getString("name").orEmpty()) }
                            screen("battery") { BatteryScreen() }
                            screen("settings") { SettingsScreen() }
                            screen("settings/{page}") { e -> SettingsPage(e.arguments?.getString("page").orEmpty()) }
                            screen("trash") { TrashScreen() }
                        }
                    }
                }
            }
            ViewerOverlay(viewer)
            // Above the tab bar, a selection's actions and the viewer's buttons, never over them.
            val lift by animateDpAsState(
                when {
                    viewer.request != null -> 64.dp
                    showTabs || chrome.selectionBars > 0 -> 80.dp
                    else -> 0.dp
                },
                label = "snack",
            )
            SnackbarHost(snack.host, Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = lift))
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
    // The top bar steps out of the way while scrolling down the photos and comes back on the way up.
    val bar = TopAppBarDefaults.enterAlwaysScrollBehavior()
    val bottom = padding.calculateBottomPadding()
    // Back on Photos (app reopened, or back from another screen): pick up what changed on the PC.
    LifecycleStartEffect(vm) {
        vm.refresh()
        onStopOrDispose { }
    }
    Scaffold(
        modifier = Modifier.padding(bottom = bottom).consumeWindowInsets(PaddingValues(bottom = bottom)).nestedScroll(bar.nestedScrollConnection),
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
                        CastButton(tint = MaterialTheme.colorScheme.onSurface)
                        IconButton(onClick = { nav.navigate("backup") }) {
                            Box(contentAlignment = Alignment.Center) {
                                // A ring around the cloud fills as a backup goes up.
                                if (backup.tone == BackupHeadline.Tone.Busy) {
                                    val f = backup.progress
                                    if (f != null) {
                                        CircularProgressIndicator(progress = { f }, Modifier.size(34.dp), strokeWidth = 2.dp, trackColor = MaterialTheme.colorScheme.surfaceContainerHigh)
                                    } else {
                                        CircularProgressIndicator(Modifier.size(34.dp), strokeWidth = 2.dp)
                                    }
                                }
                                Icon(
                                    backup.image,
                                    contentDescription = "Backup: ${backup.title}",
                                    modifier = Modifier.size(if (backup.tone == BackupHeadline.Tone.Busy) 20.dp else 24.dp),
                                    tint = when (backup.tone) {
                                        BackupHeadline.Tone.Problem -> extra.warning
                                        BackupHeadline.Tone.Busy -> MaterialTheme.colorScheme.primary
                                        else -> MaterialTheme.colorScheme.onSurface
                                    },
                                )
                            }
                        }
                        IconButton(onClick = { nav.navigate("settings") }) { Icon(Icons.Outlined.Settings, "Settings") }
                    },
                    scrollBehavior = bar,
                )
            } else {
                SelectionBar(vm.selection)
            }
        },
        bottomBar = { if (vm.selection.isNotEmpty()) SelectionActions(vm.selection) },
    ) { pad ->
        val empty = vm.source.loaded && vm.source.totalItems == 0
        RefreshBox(refreshing = vm.syncing && !empty, onRefresh = { vm.sync() }, modifier = Modifier.padding(top = pad.calculateTopPadding())) {
            val err = vm.syncError
            when {
                empty && vm.syncing -> Loading(label = "Getting your library from your PC…")
                empty && err != null ->
                    StateMessage(Icons.Outlined.CloudOff, "Can't reach your PC", err, action = "Try again") { vm.sync() }
                empty ->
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
                        contentPadding = PaddingValues(bottom = Tokens.Space.xl + pad.calculateBottomPadding()),
                        // A sync error is the grid's first row, in the flow: never over the photos.
                        headerCount = (if (err != null) 1 else 0) + (if (memories.isEmpty()) 0 else 1),
                        header = {
                            if (err != null) {
                                fullWidth("sync-error") {
                                    Callout(err, Tone.Warning, Modifier.padding(Tokens.Space.md), action = "Try again") { vm.sync() }
                                }
                            }
                            if (memories.isNotEmpty()) {
                                fullWidth("memories") {
                                    MemoriesLane(memories, server) { m -> story = memories.indexOf(m) }
                                }
                            }
                        },
                    )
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
    val bar = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(bar.nestedScrollConnection),
        topBar = {
            TopAppBar(
                title = { Text("Keep backups running") },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                scrollBehavior = bar,
            )
        },
    ) { pad ->
        BatteryChecklist(
            Modifier.padding(pad).verticalScroll(rememberScrollState()).padding(Tokens.Space.lg),
        )
    }
}
