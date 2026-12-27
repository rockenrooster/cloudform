//! Kotlin-facing API over cf-core. Calls are coarse (batches), since each FFI crossing has a cost.
//! Async functions become Kotlin `suspend` functions; dropping the coroutine cancels the Rust future.

use std::sync::Arc;

use cf_core::{Core, CoreError, DeviceLogin};
use cf_proto as p;

uniffi::setup_scaffolding!();

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    #[error("{reason}")]
    NotPaired { reason: String },
    /// The device token was revoked: the app must pair again.
    #[error("{reason}")]
    Unauthorized { reason: String },
    #[error("{reason}")]
    Network { reason: String },
    /// Backups are paused by something on the PC (drive missing, disk full).
    #[error("{reason}")]
    Paused { code: String, reason: String },
    /// The server said no: its code, the HTTP status (500s and 429: try again later) and its words.
    #[error("{reason}")]
    Server {
        code: String,
        status: u16,
        reason: String,
    },
    #[error("{reason}")]
    Other { reason: String },
}

impl From<CoreError> for FfiError {
    fn from(e: CoreError) -> Self {
        let reason = e.to_string();
        if e.is_unauthorized() {
            return FfiError::Unauthorized { reason };
        }
        if e.pauses_backup() {
            return FfiError::Paused {
                code: e.code().unwrap_or_default().to_string(),
                reason,
            };
        }
        match e {
            CoreError::NotPaired => FfiError::NotPaired { reason },
            CoreError::Network(_) => FfiError::Network { reason },
            CoreError::Api { code, status, .. } => FfiError::Server {
                code,
                status,
                reason,
            },
            _ => FfiError::Other { reason },
        }
    }
}

type R<T> = Result<T, FfiError>;

// ---------------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------------

/// What [`CloudformCore::trash_check`] found: the photos this phone may delete, and the others.
#[derive(uniffi::Record)]
pub struct TrashCheck {
    pub allowed: Vec<TrashedItem>,
    pub refused: Vec<String>,
}

/// An entry in the Trash on the PC.
#[derive(uniffi::Record)]
pub struct TrashRow {
    pub id: i64,
    pub name: String,
    /// Folder it came from, relative to its library.
    pub folder: String,
    pub is_dir: bool,
    pub size: u64,
    pub deleted_at: i64,
    /// When it's removed for good.
    pub purge_at: i64,
}

/// A photo moved to the Trash on the PC, with this phone's own id (content URI) for its copy.
#[derive(uniffi::Record)]
pub struct TrashedItem {
    pub uid: String,
    pub local_id: Option<String>,
}

#[derive(uniffi::Record)]
pub struct DeviceHello {
    pub name: String,
    pub platform: String,
    pub app_version: String,
    pub app_version_code: i64,
}

impl From<DeviceHello> for p::DeviceHello {
    fn from(d: DeviceHello) -> Self {
        p::DeviceHello {
            name: d.name,
            platform: d.platform,
            app_version: d.app_version,
            app_version_code: d.app_version_code,
        }
    }
}

#[derive(uniffi::Record)]
pub struct ServerDetails {
    pub server_id: String,
    pub name: String,
    pub version: String,
    pub needs_setup: bool,
    pub home: bool,
    pub min_app_version_code: i64,
}

/// Result of pairing. Store `token` under an Android Keystore key, then call `set_session`.
#[derive(uniffi::Record)]
pub struct Pairing {
    pub server_url: String,
    pub device_id: i64,
    pub token: String,
    pub server_id: String,
    pub server_name: String,
    pub user_name: String,
    pub is_admin: bool,
    /// The server's other addresses; pass them to `set_session` with the token.
    pub alt_urls: Vec<String>,
}

fn pairing(server_url: String, r: p::PairResponse) -> Pairing {
    Pairing {
        server_url,
        device_id: r.device_id,
        token: r.token,
        server_id: r.server_id,
        server_name: r.server_name,
        user_name: r.user.display_name,
        is_admin: r.user.is_admin,
        alt_urls: r.alt_urls,
    }
}

#[derive(uniffi::Enum)]
pub enum LoginResult {
    Paired {
        pairing: Pairing,
    },
    MfaRequired {
        mfa_token: String,
        methods: Vec<String>,
    },
}

#[derive(uniffi::Record)]
pub struct ServerAlert {
    pub id: i64,
    pub level: String,
    pub title: String,
    pub detail: String,
    pub created_at: i64,
}

fn level(l: p::Level) -> String {
    match l {
        p::Level::Ok => "ok",
        p::Level::Warn => "warn",
        p::Level::Error => "error",
    }
    .into()
}

impl From<p::Alert> for ServerAlert {
    fn from(a: p::Alert) -> Self {
        ServerAlert {
            id: a.id,
            level: level(a.level),
            title: a.title,
            detail: a.detail,
            created_at: a.created_at,
        }
    }
}

#[derive(uniffi::Record)]
pub struct AppUpdate {
    pub version_code: i64,
    pub version_name: String,
    pub size: u64,
    pub blake3: String,
    /// Absolute path on the server, e.g. `/app/cloudform-0.2.0.apk`.
    pub url: String,
    pub notes: String,
}

impl From<p::AppRelease> for AppUpdate {
    fn from(a: p::AppRelease) -> Self {
        AppUpdate {
            version_code: a.version_code,
            version_name: a.version_name,
            size: a.size,
            blake3: a.blake3,
            url: a.url,
            notes: a.notes,
        }
    }
}

#[derive(uniffi::Record)]
pub struct DeviceState {
    pub device_id: i64,
    pub device_name: String,
    pub owner: String,
    pub last_backup_at: Option<i64>,
    pub backed_up_count: u64,
    pub server_version: String,
    pub alerts: Vec<ServerAlert>,
    pub app_update: Option<AppUpdate>,
    pub backup_ready: bool,
    pub backup_blocked_reason: Option<String>,
    /// This phone's account is an admin: it may update CloudForm on the PC.
    pub admin: bool,
    /// The server's other addresses (store them for the next `set_session`).
    pub alt_urls: Vec<String>,
    /// Where this phone's backups go on the PC, under its backup folder: a template like
    /// `{year}` or `{year}/{source}` (source: the phone folder's name).
    pub backup_template: String,
    /// This account's albums show to everyone who sees photos in them...
    pub share_albums: bool,
    /// ...and those people may change them (name, cover, photos; never delete them).
    pub share_albums_edit: bool,
    /// This phone's account may edit photos (turn them the right way up): an admin, or an
    /// account an admin let.
    pub can_edit_photos: bool,
}

/// The server answered: at this address, this fast.
#[derive(uniffi::Record)]
pub struct Reached {
    pub url: String,
    pub ms: u32,
}

/// The PC's cache folder, as an admin's phone sees it.
#[derive(uniffi::Record)]
pub struct PcCache {
    pub path: String,
    pub thumbs_bytes: u64,
    pub previews_bytes: u64,
    pub index_bytes: u64,
    pub other_bytes: u64,
    pub total_bytes: u64,
    /// Free space and size of its drive, when known.
    pub free_bytes: Option<u64>,
    pub disk_bytes: Option<u64>,
    pub preview_cap_bytes: u64,
}

impl From<p::CacheUsage> for PcCache {
    fn from(u: p::CacheUsage) -> Self {
        PcCache {
            path: u.path,
            thumbs_bytes: u.thumbs_bytes,
            previews_bytes: u.previews_bytes,
            index_bytes: u.index_bytes,
            other_bytes: u.other_bytes,
            total_bytes: u.total_bytes,
            free_bytes: u.free_bytes,
            disk_bytes: u.disk_bytes,
            preview_cap_bytes: u.preview_cap_bytes,
        }
    }
}

/// CloudForm on the PC, as an admin's phone sees it.
#[derive(uniffi::Record)]
pub struct ServerUpdate {
    /// The version running now.
    pub current: String,
    /// "idle", "checking", "downloading", "ready" (downloaded, installs at the quiet hour or on
    /// request), "installing" or "failed".
    pub state: String,
    /// The newest release found, when it's newer than `current`.
    pub latest: Option<String>,
    pub notes: Option<String>,
    pub last_check: Option<i64>,
    pub last_error: Option<String>,
    /// Running under the supervisor, which can swap versions (false for a hand-started server).
    pub supervised: bool,
}

impl From<p::UpdateStatus> for ServerUpdate {
    fn from(u: p::UpdateStatus) -> Self {
        let latest = u.latest.filter(|r| r.version != u.current);
        ServerUpdate {
            state: match u.state {
                p::UpdateState::Idle => "idle",
                p::UpdateState::Checking => "checking",
                p::UpdateState::Downloading => "downloading",
                p::UpdateState::Ready => "ready",
                p::UpdateState::Installing => "installing",
                p::UpdateState::Failed => "failed",
            }
            .into(),
            latest: latest.as_ref().map(|r| r.version.clone()),
            notes: latest.map(|r| r.notes),
            current: u.current,
            last_check: u.last_check,
            last_error: u.last_error,
            supervised: u.supervised,
        }
    }
}

/// A phone file, as MediaStore describes it.
#[derive(uniffi::Record)]
pub struct LocalMedia {
    pub local_id: String,
    pub name: String,
    pub size: u64,
    pub modified_at: i64,
    pub taken_at: Option<i64>,
    pub mime: Option<String>,
    /// Phone folder, e.g. `DCIM/Camera`.
    pub source_dir: Option<String>,
}

/// Which version of each phone file a question is about: its size and modified time now.
fn versions(items: Vec<LocalMedia>) -> Vec<cf_core::ItemVersion> {
    items
        .into_iter()
        .map(|m| cf_core::ItemVersion {
            local_id: m.local_id,
            size: m.size,
            modified_at: m.modified_at,
        })
        .collect()
}

#[derive(uniffi::Record)]
pub struct QueueState {
    pub pending: u64,
    pub pending_bytes: u64,
    pub failed: u64,
    pub done: u64,
    pub last_error: Option<String>,
}

#[derive(uniffi::Enum)]
pub enum BackupPhase {
    Hashing,
    Checking,
    Uploading,
    Done,
}

#[derive(uniffi::Record)]
pub struct BackupProgress {
    pub phase: BackupPhase,
    pub done: u64,
    pub total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current: Option<String>,
}

#[derive(uniffi::Record)]
pub struct BackupResult {
    pub uploaded: u64,
    pub already_there: u64,
    pub failed: u64,
    pub bytes_uploaded: u64,
    pub remaining: u64,
    pub stopped_reason: Option<String>,
}

#[derive(uniffi::Record, Default)]
pub struct ListFilter {
    /// "image", "video" or None for both.
    #[uniffi(default = None)]
    pub kind: Option<String>,
    #[uniffi(default = false)]
    pub favorites_only: bool,
    #[uniffi(default = None)]
    pub device: Option<i64>,
    #[uniffi(default = None)]
    pub library_id: Option<i64>,
    /// Taken at or after this, in the photos' local time (ms, as if that time were UTC).
    #[uniffi(default = None)]
    pub taken_from: Option<i64>,
    /// Taken before this, in the photos' local time.
    #[uniffi(default = None)]
    pub taken_to: Option<i64>,
    /// The phone's UTC offset in minutes, for photos with none of their own (their days and months).
    #[uniffi(default = None)]
    pub local_tz: Option<i32>,
}

impl From<ListFilter> for cf_core::ListFilter {
    fn from(f: ListFilter) -> Self {
        cf_core::ListFilter {
            kind: match f.kind.as_deref() {
                Some("image") => Some(p::MediaKind::Image),
                Some("video") => Some(p::MediaKind::Video),
                _ => None,
            },
            favorites_only: f.favorites_only,
            device: f.device,
            library_id: f.library_id,
            taken_from: f.taken_from,
            taken_to: f.taken_to,
            local_tz: f.local_tz,
        }
    }
}

/// A folder whose name matches a search, with how many photos and videos are in it.
#[derive(uniffi::Record)]
pub struct SearchFolder {
    pub library_id: i64,
    pub dir: String,
    pub count: u64,
}

/// What a search found: photos and videos, and folders by name.
#[derive(uniffi::Record)]
pub struct SearchHits {
    pub items: Vec<MediaItem>,
    pub folders: Vec<SearchFolder>,
    /// These are only the newest: there may be older ones too.
    pub more: bool,
}

#[derive(uniffi::Record)]
pub struct MonthCount {
    /// `YYYY-MM`.
    pub key: String,
    pub count: u64,
}

#[derive(uniffi::Record, Clone)]
pub struct MediaItem {
    pub uid: String,
    pub library_id: i64,
    pub path: String,
    pub is_video: bool,
    pub taken_at: i64,
    pub tz: Option<i32>,
    pub width: u32,
    pub height: u32,
    pub size: u64,
    pub duration_ms: Option<u64>,
    pub thumbhash: Option<String>,
    pub thumb_v: u32,
    pub mime: String,
    pub origin_device: Option<i64>,
    pub favorite: bool,
}

impl From<p::ItemSummary> for MediaItem {
    fn from(i: p::ItemSummary) -> Self {
        MediaItem {
            uid: i.uid,
            library_id: i.library_id,
            path: i.path,
            is_video: i.kind == p::MediaKind::Video,
            taken_at: i.taken_at,
            tz: i.tz,
            width: i.width,
            height: i.height,
            size: i.size,
            duration_ms: i.duration_ms,
            thumbhash: i.thumbhash,
            thumb_v: i.thumb_v,
            mime: i.mime,
            origin_device: i.origin_device,
            favorite: i.favorite,
        }
    }
}

#[derive(uniffi::Record)]
pub struct FolderEntry {
    pub name: String,
    pub dir: String,
    pub count: u64,
    pub cover: Option<MediaItem>,
}

#[derive(uniffi::Record)]
pub struct Folder {
    pub dirs: Vec<FolderEntry>,
    pub items: Vec<MediaItem>,
}

#[derive(uniffi::Record)]
pub struct Library {
    pub id: i64,
    pub name: String,
    pub writable: bool,
    pub online: bool,
    pub item_count: u64,
    /// `photos` (scanned into Photos) or `files` (any files, browsed in Files only).
    pub kind: String,
}

#[derive(uniffi::Record)]
pub struct ItemInfo {
    pub item: MediaItem,
    pub name: String,
    pub library_name: String,
    pub modified_at: i64,
    pub date_source: String,
    pub camera: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub origin_device_name: Option<String>,
    pub album_ids: Vec<String>,
}

#[derive(uniffi::Record)]
pub struct Album {
    pub id: String,
    /// "curated" or "folder".
    pub kind: String,
    pub name: String,
    pub count: u64,
    pub cover: Option<String>,
    pub cover_thumb_v: Option<u32>,
    pub start: Option<i64>,
    pub end: Option<i64>,
    /// This account may rename it, pick its cover and add photos.
    pub editable: bool,
    /// This account may delete it: its own (or an admin's to manage). Someone else's album that
    /// they let others change is editable but not removable.
    pub removable: bool,
    /// A folder shown in Albums as it is: removing it only takes it out of Albums.
    pub linked: bool,
    /// Who made a curated album (their display name); None for folder albums.
    pub owner: Option<String>,
}

/// An album opened: its photos and, for a folder album, its sub-albums (subfolders).
#[derive(uniffi::Record)]
pub struct AlbumPage {
    pub album: Album,
    pub items: Vec<MediaItem>,
    pub subalbums: Vec<Album>,
}

impl From<p::AlbumSummary> for Album {
    fn from(a: p::AlbumSummary) -> Self {
        Album {
            id: a.id,
            kind: match a.kind {
                p::AlbumKind::Curated => "curated",
                p::AlbumKind::Folder => "folder",
            }
            .into(),
            name: a.name,
            count: a.count,
            cover: a.cover,
            cover_thumb_v: a.cover_thumb_v,
            start: a.start,
            end: a.end,
            editable: a.editable,
            removable: a.removable,
            linked: a.linked,
            owner: a.owner,
        }
    }
}

/// A subfolder or a file in a library folder, as the PC lists it (the Files tab).
#[derive(uniffi::Record, Clone, PartialEq)]
pub struct CloudEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: i64,
    pub modified_at: i64,
    /// A photo or video the gallery knows.
    #[uniffi(default = None)]
    pub uid: Option<String>,
    #[uniffi(default = None)]
    pub thumb_v: Option<i64>,
    /// A folder: how many things are directly in it (counted up to 10,000).
    #[uniffi(default = None)]
    pub items: Option<i32>,
}

#[derive(uniffi::Record)]
pub struct CloudListing {
    pub library_id: i64,
    pub path: String,
    pub writable: bool,
    pub entries: Vec<CloudEntry>,
}

/// A file upload started: its id, and where to send from.
#[derive(uniffi::Record)]
pub struct FileUpload {
    pub upload_id: String,
    pub offset: u64,
}

/// What a TV reads this phone's media with while it casts, and when it stops working.
#[derive(uniffi::Record)]
pub struct CastKey {
    pub key: String,
    pub expires_at: i64,
}

#[derive(uniffi::Record)]
pub struct ShareLink {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub expires_at: Option<i64>,
    pub has_password: bool,
}

// ---------------------------------------------------------------------------
// Callbacks implemented in Kotlin
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum OpenError {
    /// The item no longer exists on the phone.
    #[error("gone")]
    Gone,
    #[error("{reason}")]
    Failed { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for OpenError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        OpenError::Failed { reason: e.reason }
    }
}

/// Kotlin opens each item through MediaStore (`setRequireOriginal`) and hands over a detached fd.
#[uniffi::export(with_foreign)]
pub trait FileOpener: Send + Sync {
    /// Returns a file descriptor that Rust takes ownership of (and closes).
    fn open_fd(&self, local_id: String) -> Result<i32, OpenError>;
}

#[uniffi::export(with_foreign)]
pub trait BackupListener: Send + Sync {
    fn on_progress(&self, progress: BackupProgress);
}

#[uniffi::export(with_foreign)]
pub trait DownloadListener: Send + Sync {
    fn on_progress(&self, done: u64, total: Option<u64>);
}

struct OpenerAdapter(Arc<dyn FileOpener>);

impl cf_core::FileOpener for OpenerAdapter {
    fn open(&self, local_id: &str) -> cf_core::Result<std::fs::File> {
        match self.0.open_fd(local_id.to_string()) {
            Ok(fd) => fd_to_file(fd),
            Err(OpenError::Gone) => Err(CoreError::Gone(local_id.to_string())),
            Err(OpenError::Failed { reason }) => Err(CoreError::Io(reason)),
        }
    }
}

#[cfg(unix)]
fn fd_to_file(fd: i32) -> cf_core::Result<std::fs::File> {
    use std::os::fd::FromRawFd;
    if fd < 0 {
        return Err(CoreError::Io("invalid file descriptor".into()));
    }
    // SAFETY: Kotlin detached this fd from its ParcelFileDescriptor and hands ownership to us.
    Ok(unsafe { std::fs::File::from_raw_fd(fd) })
}

#[cfg(not(unix))]
fn fd_to_file(_fd: i32) -> cf_core::Result<std::fs::File> {
    Err(CoreError::Io(
        "file descriptors are only supported on Android".into(),
    ))
}

struct ListenerAdapter(Arc<dyn BackupListener>);

impl cf_core::BackupListener for ListenerAdapter {
    fn on_progress(&self, p: cf_core::Progress) {
        self.0.on_progress(BackupProgress {
            phase: match p.phase {
                cf_core::Phase::Hashing => BackupPhase::Hashing,
                cf_core::Phase::Checking => BackupPhase::Checking,
                cf_core::Phase::Uploading => BackupPhase::Uploading,
                cf_core::Phase::Done => BackupPhase::Done,
            },
            done: p.done,
            total: p.total,
            bytes_done: p.bytes_done,
            bytes_total: p.bytes_total,
            current: p.current,
        });
    }
}

// ---------------------------------------------------------------------------
// The core object
// ---------------------------------------------------------------------------

#[derive(uniffi::Object)]
pub struct CloudformCore {
    core: Core,
}

#[uniffi::export(async_runtime = "tokio")]
impl CloudformCore {
    /// Opens the core's database inside `data_dir` (use `context.filesDir`).
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> R<Arc<Self>> {
        Ok(Arc::new(Self {
            core: Core::open(std::path::Path::new(&data_dir))?,
        }))
    }

    /// Call once at start with BuildConfig.VERSION_NAME / VERSION_CODE.
    pub fn set_app_info(&self, version_name: String, version_code: i64) {
        self.core.set_app_info(&version_name, version_code)
    }

    /// `alt_urls`: the server's other addresses, tried when `server_url` can't be reached
    /// (e.g. the public address while away from home).
    pub fn set_session(&self, server_url: String, token: String, alt_urls: Vec<String>) -> R<()> {
        Ok(self.core.set_session(&server_url, &token, &alt_urls)?)
    }

    /// The phone is paired with this server: say so at pairing and at each start. When it backed up
    /// to a different server before, that record is cleared, so the new PC is asked about every
    /// photo and gets what it lacks. Returns whether that happened.
    pub fn paired_with(&self, server_id: String) -> R<bool> {
        Ok(self.core.paired_with(&server_id)?)
    }

    /// The phone moved to another network: plain-HTTP addresses are checked again before use.
    pub fn network_changed(&self) {
        self.core.network_changed()
    }

    /// The server address in use, when the token may go there now (HTTPS, or checked on this network).
    pub fn verified_server_url(&self) -> Option<String> {
        self.core.verified_server_url()
    }

    /// Like `verified_server_url`, checking the address (or another one) first when it has to.
    pub async fn ensure_verified_server_url(&self) -> Option<String> {
        self.core.ensure_verified_server_url().await
    }

    /// Every known address of the paired server (for adding the token to image and video requests).
    pub fn server_urls(&self) -> Vec<String> {
        self.core.server_urls()
    }

    /// Forgets the session and the listing copy (unpair).
    pub fn clear_session(&self) -> R<()> {
        Ok(self.core.clear_session()?)
    }

    pub fn server_url(&self) -> Option<String> {
        self.core.server_url()
    }

    pub async fn server_info(&self, server_url: String) -> R<ServerDetails> {
        let i = cf_core::Client::new(&server_url, None)?.info().await?;
        Ok(ServerDetails {
            server_id: i.server_id,
            name: i.name,
            version: i.version,
            needs_setup: i.needs_setup,
            home: i.home,
            min_app_version_code: i.min_app_version_code,
        })
    }

    /// Pairs with a pairing link: the web app's (`https://<server>/pair/<code>`, also in its QR
    /// code) or the app link its page opens (`cloudform://pair?...`).
    pub async fn pair(&self, pair_url: String, device: DeviceHello) -> R<Pairing> {
        let (server, r) = self.core.pair(&pair_url, device.into()).await?;
        Ok(pairing(server, r))
    }

    pub async fn login(
        &self,
        server_url: String,
        username: String,
        password: String,
        device: DeviceHello,
    ) -> R<LoginResult> {
        let r = self
            .core
            .login(&server_url, &username, &password, device.into())
            .await?;
        Ok(login_result(&server_url, r))
    }

    /// Second step of a password sign-in. `method` is "totp" or "recovery".
    pub async fn login_mfa(
        &self,
        server_url: String,
        mfa_token: String,
        method: String,
        code: String,
    ) -> R<LoginResult> {
        let r = self
            .core
            .login_mfa(&server_url, &mfa_token, &method, &code)
            .await?;
        Ok(login_result(&server_url, r))
    }

    /// Asks the server, signed in, whether it's there (failing over between its addresses).
    pub async fn check_connection(&self) -> R<Reached> {
        let c = self.core.client()?;
        let took = c.reach().await?;
        Ok(Reached {
            url: c.base_url(),
            ms: (took.as_millis() as u32).max(1),
        })
    }

    /// Heartbeat for the background job: alerts, app update, whether backup can run.
    pub async fn device_status(&self) -> R<DeviceState> {
        let s = self.core.client()?.device_status().await?;
        Ok(DeviceState {
            device_id: s.device.id,
            device_name: s.device.name,
            owner: s.device.owner,
            last_backup_at: s.device.last_backup_at,
            backed_up_count: s.device.backed_up_count,
            server_version: s.server_version,
            alerts: s.alerts.into_iter().map(Into::into).collect(),
            app_update: s.app_update.map(Into::into),
            backup_ready: s.backup_ready,
            backup_blocked_reason: s.backup_blocked_reason,
            admin: s.admin,
            alt_urls: s.alt_urls,
            backup_template: s.device.dest_template,
            share_albums: s.share_albums,
            share_albums_edit: s.share_albums_edit,
            can_edit_photos: s.can_edit_photos,
        })
    }

    /// Whether this phone's account shows its albums to everyone who sees photos in them, and
    /// whether those people may change them too.
    pub async fn set_album_sharing(&self, share: bool, edit: bool) -> R<()> {
        self.core
            .client()?
            .patch_account(&p::AccountPatch {
                share_albums: Some(share),
                share_albums_edit: Some(edit),
            })
            .await?;
        Ok(())
    }

    // --- backup -------------------------------------------------------------

    /// Queues new or edited media (the MediaStore generation delta). Returns how many were queued.
    pub fn enqueue(&self, items: Vec<LocalMedia>) -> R<u64> {
        let items: Vec<cf_core::LocalItem> = items
            .into_iter()
            .map(|m| cf_core::LocalItem {
                local_id: m.local_id,
                name: m.name,
                size: m.size,
                modified_at: m.modified_at,
                taken_at: m.taken_at,
                mime: m.mime,
                source_dir: m.source_dir,
            })
            .collect();
        Ok(self.core.enqueue(&items)?)
    }

    pub fn queue_state(&self) -> R<QueueState> {
        let s = self.core.store.queue_stats()?;
        Ok(QueueState {
            pending: s.pending,
            pending_bytes: s.pending_bytes,
            failed: s.failed,
            done: s.done,
            last_error: s.last_error,
        })
    }

    pub fn retry_failed(&self) -> R<u64> {
        Ok(self.core.store.retry_failed()?)
    }

    /// Backs up everything queued. Cancelling the coroutine stops it; progress is kept.
    pub async fn run_backup(
        &self,
        opener: Arc<dyn FileOpener>,
        listener: Arc<dyn BackupListener>,
    ) -> R<BackupResult> {
        let s = self
            .core
            .run_backup(
                Arc::new(OpenerAdapter(opener)),
                Arc::new(ListenerAdapter(listener)),
            )
            .await?;
        Ok(BackupResult {
            uploaded: s.uploaded,
            already_there: s.already_there,
            failed: s.failed,
            bytes_uploaded: s.bytes_uploaded,
            remaining: s.remaining,
            stopped_reason: s.stopped_reason,
        })
    }

    pub fn cancel_backup(&self) {
        self.core.cancel_backup()
    }

    pub fn is_backing_up(&self) -> bool {
        self.core.is_running()
    }

    /// Backed-up badges for the phone's own items: true when the item as it is now (its size and
    /// modified time) is on the PC.
    pub fn backed_up(&self, items: Vec<LocalMedia>) -> R<Vec<bool>> {
        Ok(self.core.store.backed_up(&versions(items))?)
    }

    /// The PC re-hashes each file; only the returned ids may be deleted from the phone (never one
    /// edited since it was backed up).
    pub async fn verify_for_free_up(&self, items: Vec<LocalMedia>) -> R<Vec<String>> {
        Ok(self.core.verify_for_free_up(&versions(items)).await?)
    }

    // --- listing (local copy) ----------------------------------------------

    /// Pulls listing changes; returns how many rows changed.
    pub async fn sync_listing(&self) -> R<u64> {
        Ok(self.core.sync_listing().await?)
    }

    pub fn item_count(&self, filter: ListFilter) -> R<u64> {
        Ok(self.core.store.item_count(&filter.into())?)
    }

    pub fn month_counts(&self, filter: ListFilter) -> R<Vec<MonthCount>> {
        Ok(self
            .core
            .store
            .month_counts(&filter.into())?
            .into_iter()
            .map(|m| MonthCount {
                key: m.key,
                count: m.count,
            })
            .collect())
    }

    /// Day buckets (`YYYY-MM-DD`, the photos' local time), newest first.
    pub fn day_counts(&self, filter: ListFilter) -> R<Vec<MonthCount>> {
        Ok(self
            .core
            .store
            .day_counts(&filter.into())?
            .into_iter()
            .map(|m| MonthCount {
                key: m.key,
                count: m.count,
            })
            .collect())
    }

    /// The newest arrivals in the listing copy, newest first (works offline).
    pub fn recently_added(&self, filter: ListFilter, limit: u32) -> R<Vec<MediaItem>> {
        Ok(self
            .core
            .store
            .recently_added(&filter.into(), limit)?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// "On this day": photos and videos taken on this month and day in earlier years, newest
    /// first, from the listing copy (works offline).
    pub fn on_this_day(
        &self,
        month: u32,
        day: u32,
        before_year: i32,
        local_tz: Option<i32>,
    ) -> R<Vec<MediaItem>> {
        Ok(self
            .core
            .store
            .on_this_day(&format!("{month:02}-{day:02}"), before_year, local_tz)?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    pub fn items(&self, filter: ListFilter, offset: u64, limit: u32) -> R<Vec<MediaItem>> {
        Ok(self
            .core
            .store
            .items(&filter.into(), offset, limit)?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    pub fn item(&self, uid: String) -> R<Option<MediaItem>> {
        Ok(self.core.store.item(&uid)?.map(Into::into))
    }

    pub fn folder(&self, library_id: i64, dir: String) -> R<Folder> {
        let f = self.core.store.folder(library_id, &dir)?;
        Ok(Folder {
            dirs: f
                .dirs
                .into_iter()
                .map(|d| FolderEntry {
                    name: d.name,
                    dir: d.dir,
                    count: d.count,
                    cover: d.cover.map(Into::into),
                })
                .collect(),
            items: f.items.into_iter().map(Into::into).collect(),
        })
    }

    /// Libraries this account can see, as of the last sync.
    pub fn libraries(&self) -> Vec<Library> {
        self.core
            .cached_me()
            .map(|m| {
                m.libraries
                    .into_iter()
                    .map(|l| Library {
                        id: l.id,
                        name: l.name,
                        writable: l.writable,
                        online: l.online,
                        item_count: l.item_count,
                        kind: if l.kind.is_empty() {
                            "photos".into()
                        } else {
                            l.kind
                        },
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    // --- online calls -------------------------------------------------------

    pub async fn item_info(&self, uid: String) -> R<ItemInfo> {
        let d = self.core.client()?.item(&uid).await?;
        Ok(ItemInfo {
            item: d.item.into(),
            name: d.name,
            library_name: d.library_name,
            modified_at: d.modified_at,
            date_source: d.date_source,
            camera: d.camera,
            lat: d.lat,
            lon: d.lon,
            origin_device_name: d.origin_device_name,
            album_ids: d.album_ids,
        })
    }

    pub async fn set_favorite(&self, uid: String, on: bool) -> R<()> {
        Ok(self.core.set_favorite(&uid, on).await?)
    }

    /// Turns a photo or video on the PC `degrees` clockwise (90, 180 or 270) without re-encoding
    /// it; it keeps its dates. The item as it is now (a new `thumb_v`, maybe a new shape).
    pub async fn rotate(&self, uid: String, degrees: i32) -> R<MediaItem> {
        Ok(self.core.rotate(&uid, degrees).await?.into())
    }

    /// Which of these this phone may delete: the ones it backed up itself in the last 30 days.
    pub async fn trash_check(&self, uids: Vec<String>) -> R<TrashCheck> {
        let r = self.core.trash_check(uids).await?;
        Ok(TrashCheck {
            allowed: r
                .trashed
                .into_iter()
                .map(|t| TrashedItem {
                    uid: t.uid,
                    local_id: t.local_id,
                })
                .collect(),
            refused: r.refused,
        })
    }

    /// What this account deleted, waiting in the Trash on the PC.
    pub async fn trash_entries(&self) -> R<Vec<TrashRow>> {
        Ok(self
            .core
            .client()?
            .trash_list()
            .await?
            .into_iter()
            .map(|t| {
                let (folder, name) = match t.original_path.rsplit_once('/') {
                    Some((d, n)) => (d.to_string(), n.to_string()),
                    None => (String::new(), t.original_path.clone()),
                };
                TrashRow {
                    id: t.id,
                    name,
                    folder,
                    is_dir: t.is_dir,
                    size: t.size,
                    deleted_at: t.deleted_at,
                    purge_at: t.purge_at,
                }
            })
            .collect())
    }

    /// Puts a Trash entry back where it was.
    pub async fn restore_trash(&self, id: i64) -> R<()> {
        Ok(self.core.client()?.restore(id).await?)
    }

    /// Moves photos this phone backed up in the last 30 days to the Trash on the PC.
    pub async fn trash_items(&self, uids: Vec<String>) -> R<Vec<TrashedItem>> {
        Ok(self
            .core
            .trash_items(uids)
            .await?
            .into_iter()
            .map(|t| TrashedItem {
                uid: t.uid,
                local_id: t.local_id,
            })
            .collect())
    }

    pub async fn search(&self, query: String) -> R<SearchHits> {
        let r = self.core.client()?.search(&query).await?;
        Ok(SearchHits {
            more: r.items.len() >= cf_core::client::SEARCH_LIMIT,
            items: r.items.into_iter().map(Into::into).collect(),
            folders: r
                .dirs
                .into_iter()
                .map(|d| SearchFolder {
                    library_id: d.library_id,
                    dir: d.dir,
                    count: d.count,
                })
                .collect(),
        })
    }

    pub async fn albums(&self) -> R<Vec<Album>> {
        Ok(self
            .core
            .client()?
            .albums()
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// An album with its photos and sub-albums.
    pub async fn album_page(&self, album_id: String) -> R<AlbumPage> {
        let d = self.core.client()?.album(&album_id).await?;
        Ok(AlbumPage {
            album: d.album.into(),
            items: d.items.into_iter().map(Into::into).collect(),
            subalbums: d.subalbums.into_iter().map(Into::into).collect(),
        })
    }

    /// Shows a folder in Albums as it is; nothing on the PC changes.
    pub async fn link_folder(&self, library_id: i64, dir: String) -> R<Album> {
        Ok(self
            .core
            .client()?
            .link_folder(&p::FolderLink { library_id, dir })
            .await?
            .into())
    }

    /// For a folder shown in Albums: takes it out of Albums (the folder stays as it is).
    pub async fn remove_album(&self, album_id: String) -> R<()> {
        Ok(self.core.client()?.remove_album(&album_id).await?)
    }

    pub async fn album_items(&self, album_id: String) -> R<Vec<MediaItem>> {
        Ok(self
            .core
            .client()?
            .album(&album_id)
            .await?
            .items
            .into_iter()
            .map(Into::into)
            .collect())
    }

    pub async fn create_album(
        &self,
        name: String,
        uids: Vec<String>,
        move_into_folder: bool,
    ) -> R<Album> {
        let a = self
            .core
            .client()?
            .create_album(&p::AlbumCreate {
                name,
                items: uids,
                move_into_folder,
            })
            .await?;
        Ok(a.into())
    }

    /// Renames a curated album this account made.
    pub async fn rename_album(&self, album_id: String, name: String) -> R<Album> {
        let patch = p::AlbumPatch {
            name: Some(name),
            cover: None,
        };
        Ok(self
            .core
            .client()?
            .patch_album(&album_id, &patch)
            .await?
            .into())
    }

    /// Makes one of its photos a curated album's cover.
    pub async fn set_album_cover(&self, album_id: String, uid: String) -> R<Album> {
        let patch = p::AlbumPatch {
            name: None,
            cover: Some(uid),
        };
        Ok(self
            .core
            .client()?
            .patch_album(&album_id, &patch)
            .await?
            .into())
    }

    pub async fn add_to_album(&self, album_id: String, uids: Vec<String>) -> R<Album> {
        let a = self
            .core
            .client()?
            .change_album_items(
                &album_id,
                &p::AlbumItemsChange {
                    add: uids,
                    remove: vec![],
                },
            )
            .await?;
        Ok(a.into())
    }

    /// One tap makes a link. Pass `album_id` to share an album, otherwise `uids`.
    pub async fn create_share(
        &self,
        uids: Vec<String>,
        album_id: Option<String>,
        expires_at: Option<i64>,
        password: Option<String>,
    ) -> R<ShareLink> {
        let target = match album_id {
            Some(album_id) => p::ShareTarget::Album { album_id },
            None => p::ShareTarget::Items { uids },
        };
        let s = self
            .core
            .client()?
            .create_share(&p::ShareCreate {
                target,
                title: None,
                password,
                expires_at,
                allow_download: true,
                show_location: false,
                note: None,
                max_bytes: None,
                per_person: false,
                allow_upload: false,
            })
            .await?;
        Ok(ShareLink {
            id: s.id,
            url: s.url,
            title: s.title,
            expires_at: s.expires_at,
            has_password: s.has_password,
        })
    }

    pub async fn alerts(&self) -> R<Vec<ServerAlert>> {
        Ok(self
            .core
            .client()?
            .alerts()
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    pub async fn dismiss_alert(&self, id: i64) -> R<()> {
        Ok(self.core.client()?.dismiss_alert(id).await?)
    }

    /// The app build this server carries.
    pub async fn app_latest(&self) -> R<AppUpdate> {
        Ok(self.core.client()?.app_latest().await?.into())
    }

    /// The PC's cache folder: its parts and the room on its drive (admins only).
    pub async fn pc_cache(&self) -> R<PcCache> {
        Ok(self.core.client()?.cache_usage().await?.into())
    }

    /// CloudForm on the PC: its version and any update (admins only).
    pub async fn server_update(&self) -> R<ServerUpdate> {
        Ok(self.core.client()?.server_update().await?.into())
    }

    /// Looks for a newer CloudForm for the PC now (admins only).
    pub async fn server_update_check(&self) -> R<ServerUpdate> {
        Ok(self.core.client()?.server_update_check().await?.into())
    }

    /// Installs the newest CloudForm on the PC now; it restarts in a moment (admins only).
    pub async fn server_update_install(&self) -> R<ServerUpdate> {
        Ok(self.core.client()?.server_update_install().await?.into())
    }

    // --- Files: any library, folder by folder ----------------------------------

    /// A folder in a library, as the PC has it now.
    pub async fn files(&self, library_id: i64, path: String) -> R<CloudListing> {
        let l = self.core.client()?.files(library_id, &path).await?;
        Ok(CloudListing {
            library_id: l.library_id,
            path: l.path,
            writable: l.writable,
            entries: l
                .entries
                .into_iter()
                .map(|e| CloudEntry {
                    name: e.name,
                    is_dir: e.is_dir,
                    size: e.size as i64,
                    modified_at: e.modified_at,
                    uid: e.uid,
                    thumb_v: e.thumb_v.map(i64::from),
                    items: e.items.map(|n| n as i32),
                })
                .collect(),
        })
    }

    pub async fn make_folder(&self, library_id: i64, path: String, name: String) -> R<()> {
        Ok(self
            .core
            .client()?
            .make_folder(&p::MkdirRequest {
                library_id,
                path,
                name,
            })
            .await?)
    }

    pub async fn rename_file(&self, library_id: i64, path: String, new_name: String) -> R<()> {
        Ok(self
            .core
            .client()?
            .rename_file(&p::RenameRequest {
                library_id,
                path,
                new_name,
            })
            .await?)
    }

    pub async fn move_files(&self, library_id: i64, paths: Vec<String>, dest: String) -> R<()> {
        Ok(self
            .core
            .client()?
            .move_files(&p::MoveRequest {
                library_id,
                paths,
                dest,
            })
            .await?)
    }

    /// Which of these this account may not delete (from a phone: only what it added).
    pub async fn refused_deletes(&self, library_id: i64, paths: Vec<String>) -> R<Vec<String>> {
        let r = self
            .core
            .client()?
            .delete_files(&p::DeleteRequest {
                library_id,
                paths,
                dry_run: true,
            })
            .await?;
        Ok(r.refused)
    }

    /// Moves them to the Trash; the Trash entries made (restoring them is the undo).
    pub async fn delete_files(&self, library_id: i64, paths: Vec<String>) -> R<Vec<i64>> {
        let r = self
            .core
            .client()?
            .delete_files(&p::DeleteRequest {
                library_id,
                paths,
                dry_run: false,
            })
            .await?;
        Ok(r.trash_ids)
    }

    /// A link to a file or a folder: its URL.
    pub async fn link_file(&self, library_id: i64, path: String, is_dir: bool) -> R<String> {
        let target = if is_dir {
            p::ShareTarget::Folder {
                library_id,
                dir: path,
            }
        } else {
            p::ShareTarget::File { library_id, path }
        };
        Ok(self
            .core
            .client()?
            .create_share(&p::ShareCreate {
                target,
                title: None,
                password: None,
                expires_at: None,
                allow_download: true,
                show_location: false,
                note: None,
                max_bytes: None,
                per_person: false,
                allow_upload: false,
            })
            .await?
            .url)
    }

    /// An upload link into a folder (Request files): anyone with it sends files there without
    /// seeing what's in it. Its URL.
    #[allow(clippy::too_many_arguments)]
    pub async fn request_files(
        &self,
        library_id: i64,
        dir: String,
        title: String,
        note: Option<String>,
        expires_at: Option<i64>,
        max_bytes: Option<u64>,
        per_person: bool,
        password: Option<String>,
    ) -> R<String> {
        Ok(self
            .core
            .client()?
            .create_share(&p::ShareCreate {
                target: p::ShareTarget::Drop { library_id, dir },
                title: Some(title),
                password,
                expires_at,
                allow_download: false,
                show_location: false,
                note,
                max_bytes,
                per_person,
                allow_upload: false,
            })
            .await?
            .url)
    }

    /// Downloads a file of a library to `dest_path` (complete, or not there at all).
    pub async fn download_file(
        &self,
        library_id: i64,
        path: String,
        dest_path: String,
        listener: Arc<dyn DownloadListener>,
    ) -> R<()> {
        self.core
            .client()?
            .download_file(
                library_id,
                &path,
                std::path::Path::new(&dest_path),
                |d, t| listener.on_progress(d, t),
            )
            .await?;
        Ok(())
    }

    /// Starts sending a file into a folder. `modified_at`: the file's own modified time (ms), which
    /// the copy on the PC keeps.
    pub async fn file_upload_start(
        &self,
        library_id: i64,
        dir: String,
        name: String,
        size: u64,
        modified_at: Option<i64>,
    ) -> R<FileUpload> {
        let s = self
            .core
            .client()?
            .file_upload_start(&p::FileUploadStart {
                library_id,
                dir,
                name,
                size,
                modified_at,
            })
            .await?;
        Ok(FileUpload {
            upload_id: s.upload_id,
            offset: s.offset,
        })
    }

    /// Sends one chunk; where the server is now (from a chunk sent from the wrong place too).
    pub async fn file_upload_chunk(
        &self,
        upload_id: String,
        offset: u64,
        bytes: Vec<u8>,
    ) -> R<u64> {
        Ok(self
            .core
            .client()?
            .file_upload_chunk(&upload_id, offset, bytes)
            .await?)
    }

    /// Finishes a file upload: the path it landed at.
    pub async fn file_upload_commit(&self, upload_id: String) -> R<String> {
        Ok(self
            .core
            .client()?
            .file_upload_commit(&upload_id)
            .await?
            .path)
    }

    /// A key for the TV to read media with while casting.
    pub async fn cast_key(&self) -> R<CastKey> {
        let k = self.core.client()?.cast_key().await?;
        Ok(CastKey {
            key: k.key,
            expires_at: k.expires_at,
        })
    }

    /// Stopped casting: the keys stop working now.
    pub async fn end_cast(&self) -> R<()> {
        Ok(self.core.client()?.end_cast().await?)
    }

    /// Downloads `url_path` to `dest_path` and checks the BLAKE3 before keeping it.
    pub async fn download_verified(
        &self,
        url_path: String,
        dest_path: String,
        blake3: String,
        listener: Arc<dyn DownloadListener>,
    ) -> R<()> {
        let client = self.core.client()?;
        client
            .download_verified(
                &url_path,
                std::path::Path::new(&dest_path),
                &blake3,
                |d, t| listener.on_progress(d, t),
            )
            .await?;
        Ok(())
    }
}

fn login_result(server_url: &str, r: DeviceLogin) -> LoginResult {
    match r {
        DeviceLogin::Paired(p) => LoginResult::Paired {
            pairing: pairing(server_url.trim_end_matches('/').to_string(), p),
        },
        DeviceLogin::MfaRequired { mfa_token, methods } => {
            LoginResult::MfaRequired { mfa_token, methods }
        }
    }
}

/// BLAKE3 of a file descriptor (takes ownership), for verifying downloads in Kotlin.
#[uniffi::export]
pub fn hash_fd(fd: i32) -> R<String> {
    let f = fd_to_file(fd)?;
    Ok(cf_core::hash::hash_reader(f)?.0)
}

#[uniffi::export]
pub fn core_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// A pairing link's parts: which server it pairs with, and the one-time code.
#[derive(uniffi::Record)]
pub struct PairLink {
    pub server_url: String,
    pub code: String,
}

/// Reads a pairing link (`https://<server>/pair/<code>` or `cloudform://pair?...`) without
/// pairing; any other text fails with words saying what it is instead.
#[uniffi::export]
pub fn pair_link(link: String) -> R<PairLink> {
    let (server_url, code) = cf_core::parse_pair_url(&link)?;
    Ok(PairLink { server_url, code })
}

/// Called once by the app at start (`TlsInit.init(context)`): lets certificate checks ask Android,
/// so CAs trusted on the phone work too. Without it, the built-in public roots still apply.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_rockenrooster_cloudform_TlsInit_init<'caller>(
    mut unowned_env: jni::EnvUnowned<'caller>,
    _class: jni::objects::JClass<'caller>,
    context: jni::objects::JObject<'caller>,
) {
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            rustls_platform_verifier::android::init_with_env(env, context)?;
            cf_core::tls::platform_ready();
            Ok(())
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}
