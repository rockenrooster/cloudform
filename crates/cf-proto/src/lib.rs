//! Wire types for the CloudForm HTTP API (`/api/v1`).
//!
//! Conventions:
//! - JSON field names are snake_case.
//! - Timestamps are `i64` milliseconds since the Unix epoch, UTC.
//! - Item ids (`uid`) are opaque strings, stable across cache rebuilds.
//! - Errors are returned as [`ApiError`] with a non-2xx status.
//!
//! The route table lives in `docs/api.md`.

use serde::{Deserialize, Serialize};

/// API version advertised in [`ServerInfo::api`]. Bump only for breaking changes.
pub const API_VERSION: u32 = 1;
/// Largest accepted upload chunk, in bytes.
pub const MAX_CHUNK: u64 = 8 * 1024 * 1024;
/// Response header carrying the server version, so web tabs can reload after an update.
pub const VERSION_HEADER: &str = "x-cloudform-version";

pub type Uid = String;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Error body. `error` is a stable machine code, `message` is plain words for people.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    pub error: String,
    pub message: String,
    /// Extra data for some errors, e.g. `{"offset": 123}` for `offset_mismatch`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Stable error codes.
pub mod codes {
    pub const BAD_REQUEST: &str = "bad_request";
    pub const UNAUTHORIZED: &str = "unauthorized";
    pub const FORBIDDEN: &str = "forbidden";
    pub const NOT_FOUND: &str = "not_found";
    pub const CONFLICT: &str = "conflict";
    pub const RATE_LIMITED: &str = "rate_limited";
    pub const HOME_ONLY: &str = "home_only";
    pub const MFA_SETUP_REQUIRED: &str = "mfa_setup_required";
    pub const OFFSET_MISMATCH: &str = "offset_mismatch";
    pub const HASH_MISMATCH: &str = "hash_mismatch";
    pub const DISK_FULL: &str = "disk_full";
    pub const LIBRARY_OFFLINE: &str = "library_offline";
    pub const READ_ONLY: &str = "read_only";
    pub const NEEDS_SETUP: &str = "needs_setup";
    pub const PASSWORD_REQUIRED: &str = "password_required";
    pub const EXPIRED: &str = "expired";
    pub const INTERNAL: &str = "internal";
    /// Music sync for TrueForm is turned off on the PC (Settings → Music sync).
    pub const MUSIC_SYNC_OFF: &str = "music_sync_off";
    /// A different file is already at that path on the PC; `detail.sha256` is its checksum.
    pub const EXISTS: &str = "exists";
    /// A file or folder name Windows can't hold.
    pub const BAD_NAME: &str = "bad_name";
    /// A file of a kind (or built in a way) that can't be changed like that, e.g. turned.
    pub const UNSUPPORTED: &str = "unsupported";
}

// ---------------------------------------------------------------------------
// Server info and health
// ---------------------------------------------------------------------------

/// `POST /api/v1/device/home-proof` (no token): a phone asks a plain-HTTP address to prove it's
/// its server before sending the token there. The server answers only requests that come straight
/// from the home network, so nobody can fetch an answer through the public address.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeProofRequest {
    /// [`home_proof::handle`] of the phone's token: names the phone, tells nothing about the token.
    pub handle: String,
    /// 32 random bytes, hex: a new question each time.
    pub nonce: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeProof {
    /// [`home_proof::answer`], hex.
    pub proof: String,
}

/// What a phone and its server both work out from the token's BLAKE3 hash (the server keeps only
/// that hash): a public handle for the phone, and the answer to a question only they can give.
pub mod home_proof {
    const HANDLE: &str = "cloudform 2026-12-05 home proof: phone handle";
    const KEY: &str = "cloudform 2026-12-05 home proof: answer key";

    /// The token's BLAKE3 hash (what the server stores, as hex).
    pub fn token_hash(token: &str) -> [u8; 32] {
        *blake3::hash(token.as_bytes()).as_bytes()
    }

    /// Names the phone; reveals nothing that helps answer.
    pub fn handle(token_hash: &[u8; 32]) -> String {
        blake3::Hash::from(blake3::derive_key(HANDLE, token_hash))
            .to_hex()
            .to_string()
    }

    /// The answer to `nonce`. Compare with `==` on [`blake3::Hash`], which takes the same time
    /// whatever the bytes.
    pub fn answer(token_hash: &[u8; 32], nonce: &[u8]) -> blake3::Hash {
        blake3::keyed_hash(&blake3::derive_key(KEY, token_hash), nonce)
    }
}

/// `GET /api/v1/info` (public).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerInfo {
    pub server_id: String,
    pub name: String,
    pub version: String,
    pub api: u32,
    pub needs_setup: bool,
    /// True when the caller is on the home network or VPN.
    pub home: bool,
    /// Oldest Android app build the server still accepts.
    pub min_app_version_code: i64,
    /// Music sync for TrueForm phones is on (Settings → Music sync): `/api/v1/music/*` answers.
    #[serde(default)]
    pub music_sync: bool,
}

/// `GET /health` (public, used by the supervisor and probes).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthPing {
    pub status: String,
    pub version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Ok,
    Warn,
    Error,
}

/// One row on the health page: green/amber/red with a one-line fix.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthCheck {
    pub id: String,
    pub title: String,
    pub level: Level,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

/// `GET /api/v1/admin/storage` (an admin's phone: `/api/v1/device/storage`): what the cache folder
/// holds, and the room on its drive.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CacheUsage {
    /// The cache folder in use.
    pub path: String,
    /// Grid thumbnails (one per photo, made ahead of time).
    pub thumbs_bytes: u64,
    /// Viewer previews (made when a photo is first opened, trimmed to `preview_cap_bytes`).
    pub previews_bytes: u64,
    /// The photo index (metadata database).
    pub index_bytes: u64,
    /// Everything else: pictures of deleted files, scratch space.
    pub other_bytes: u64,
    pub total_bytes: u64,
    pub files: u64,
    /// Free space and size of the cache folder's drive, when known.
    pub free_bytes: Option<u64>,
    pub disk_bytes: Option<u64>,
    /// The Preview space setting, in bytes.
    pub preview_cap_bytes: u64,
    pub measured_at: i64,
}

/// `GET /api/v1/admin/health`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthReport {
    pub overall: Level,
    pub checks: Vec<HealthCheck>,
    pub generated_at: i64,
}

/// `POST /api/v1/admin/self-check` (also run nightly): backed-up files re-read from disk and
/// compared with the hash the phone sent.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SelfCheckResult {
    pub at: i64,
    /// Files re-hashed.
    pub checked: u32,
    /// Changed on the PC after they arrived (edited), so a different hash is expected.
    pub edited: u32,
    /// No longer at the recorded path (moved or deleted in Explorer).
    pub missing: u32,
    /// Changed on disk without being edited, or unreadable: restore these from another backup.
    pub damaged: Vec<String>,
}

/// Alerts surface on the health page and as phone notifications.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Alert {
    pub id: i64,
    pub key: String,
    pub level: Level,
    pub title: String,
    pub detail: String,
    pub created_at: i64,
}

// ---------------------------------------------------------------------------
// First-run setup
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewLibrary {
    pub name: String,
    /// Absolute folder path on the PC, e.g. `D:\Media`.
    pub path: String,
    /// Writable folders can receive backups, uploads, renames and moves.
    pub writable: bool,
    /// A music library for TrueForm phones (Settings → Music sync): never shown in Photos, never
    /// a backup destination.
    #[serde(default)]
    pub music: bool,
    /// A Files library: any files, browsed in Files; never scanned into Photos, never a backup
    /// destination.
    #[serde(default)]
    pub files: bool,
}

/// `POST /api/v1/setup` (home network only, only while no account exists).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupRequest {
    pub username: String,
    pub display_name: String,
    pub password: String,
    pub server_name: Option<String>,
    pub libraries: Vec<NewLibrary>,
}

/// `GET /api/v1/admin/fs/browse?path=` (admin, home only): folder picker for the wizard.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowseResponse {
    /// Empty string lists drives.
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<BrowseEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowseEntry {
    pub name: String,
    pub path: String,
}

// ---------------------------------------------------------------------------
// Auth and accounts
// ---------------------------------------------------------------------------

/// Device details sent when a phone or CLI signs in, so the server issues a device token.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceHello {
    pub name: String,
    /// "android", "cli", ...
    pub platform: String,
    pub app_version: String,
    pub app_version_code: i64,
}

/// `POST /api/v1/auth/login`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
    /// Present when a phone signs in with a password instead of a QR code.
    #[serde(default)]
    pub device: Option<DeviceHello>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginStatus {
    /// Signed in. Web clients get a session cookie; device logins get `device`.
    Ok,
    /// Password accepted, a second factor is needed: call `/auth/mfa` with `mfa_token`.
    MfaRequired,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginResponse {
    pub status: LoginStatus,
    #[serde(default)]
    pub user: Option<UserInfo>,
    #[serde(default)]
    pub mfa_token: Option<String>,
    /// Available second factors: "totp", "passkey", "recovery".
    #[serde(default)]
    pub methods: Vec<String>,
    #[serde(default)]
    pub device: Option<PairResponse>,
}

/// `POST /api/v1/auth/mfa`. `method` is "totp", "recovery" or "passkey".
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MfaRequest {
    pub mfa_token: String,
    pub method: String,
    #[serde(default)]
    pub code: Option<String>,
    /// WebAuthn assertion (`PublicKeyCredential` JSON) for passkeys.
    #[serde(default)]
    pub passkey: Option<serde_json::Value>,
}

/// `POST /api/v1/auth/passkey/options` → WebAuthn request options for an MFA step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasskeyOptionsRequest {
    pub mfa_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserInfo {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub is_admin: bool,
    pub has_totp: bool,
    pub passkeys: u32,
    pub recovery_codes_left: u32,
    /// Their albums show to everyone who sees photos in them (off unless turned on).
    #[serde(default)]
    pub share_albums: bool,
    /// ...and those people may change them too (name, cover, photos; not delete them).
    #[serde(default)]
    pub share_albums_edit: bool,
    /// An admin let this account edit photos (turn them the right way up). Admins always may.
    #[serde(default)]
    pub can_edit_photos: bool,
}

/// `PATCH /api/v1/account` (a browser or a phone): the caller's own settings → `UserInfo`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AccountPatch {
    /// Show my albums to everyone who sees photos in them.
    #[serde(default)]
    pub share_albums: Option<bool>,
    /// Let them change my albums too (name, cover, photos; not delete them).
    #[serde(default)]
    pub share_albums_edit: Option<bool>,
}

/// `GET /api/v1/me`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Me {
    pub user: UserInfo,
    pub home: bool,
    pub libraries: Vec<LibraryInfo>,
    pub server_name: String,
    pub version: String,
    /// Admins only: addresses that reach the server directly at home (home network, then this PC),
    /// for a link when they're on the public address, where admin pages don't open.
    #[serde(default)]
    pub home_urls: Vec<String>,
}

/// `POST /api/v1/account/totp/begin`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TotpBegin {
    pub secret: String,
    pub otpauth_url: String,
    /// QR code of `otpauth_url` as an inline SVG document.
    pub qr_svg: String,
}

/// `POST /api/v1/account/totp/confirm`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeRequest {
    pub code: String,
}

/// Returned when MFA is first enabled or codes are regenerated. Shown once.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryCodes {
    pub codes: Vec<String>,
}

/// `POST /api/v1/account/password`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasswordChange {
    pub current: String,
    pub new: String,
}

/// Body for actions that re-confirm the password (e.g. turning off TOTP).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasswordConfirm {
    pub password: String,
}

/// `GET /api/v1/account/sessions`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    pub created_at: i64,
    pub last_seen_at: i64,
    pub ip: String,
    pub user_agent: String,
    pub current: bool,
}

/// `GET /api/v1/account/passkeys`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasskeyInfo {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

/// `POST /api/v1/account/passkeys/finish`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasskeyRegister {
    pub name: String,
    /// `PublicKeyCredential` JSON from `navigator.credentials.create`.
    pub credential: serde_json::Value,
}

// ---------------------------------------------------------------------------
// Libraries and users (admin)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryInfo {
    pub id: i64,
    pub name: String,
    /// Full PC path; only sent to admins.
    #[serde(default)]
    pub path: Option<String>,
    pub writable: bool,
    pub online: bool,
    pub item_count: u64,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    /// How photos are told apart on this drive, once the first scan decided: `false` on normal
    /// NTFS/ReFS drives (file ids), `true` on drive pools and others (path, with renames matched).
    #[serde(default)]
    pub tracked_by_path: Option<bool>,
    /// The groups it's in (only its members see it). Sent to admins only.
    #[serde(default)]
    pub group_ids: Vec<i64>,
    /// `photos` (scanned into the gallery) or `files` (any files, never in Photos). Empty from
    /// servers before Files libraries: photos.
    #[serde(default)]
    pub kind: String,
}

/// `PATCH /api/v1/admin/libraries/{id}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryPatch {
    pub name: Option<String>,
    pub writable: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminUser {
    pub user: UserInfo,
    pub library_ids: Vec<i64>,
    pub disabled: bool,
    pub created_at: i64,
    /// The folder on the PC this user's phones back up into (in year folders); None: the server's
    /// default (Settings → Backups).
    #[serde(default)]
    pub backup_dir: Option<String>,
}

/// `POST /api/v1/admin/users/{id}/setup-link`: a one-time link for an account's first sign-in from
/// anywhere, to set up its authenticator app (it works once, for a day, with the account's password).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupLink {
    pub url: String,
    pub expires_at: i64,
    /// The link uses the public address; false: none is set, so it only works at home.
    pub public: bool,
}

/// `GET /api/v1/auth/setup-link/{token}`: who a still-usable link is for.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupLinkInfo {
    pub username: String,
    pub display_name: String,
    pub expires_at: i64,
}

/// `POST /api/v1/auth/setup-link`: the link's token and the account's password.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupLinkSignIn {
    pub token: String,
    pub password: String,
}

/// `POST /api/v1/admin/users`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewUser {
    pub username: String,
    pub display_name: String,
    pub password: String,
    pub is_admin: bool,
    pub library_ids: Vec<i64>,
    /// See [`UserPatch::backup_dir`].
    #[serde(default)]
    pub backup_dir: Option<String>,
}

/// `PATCH /api/v1/admin/users/{id}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserPatch {
    pub display_name: Option<String>,
    pub password: Option<String>,
    pub is_admin: Option<bool>,
    pub disabled: Option<bool>,
    pub library_ids: Option<Vec<i64>>,
    /// Clears TOTP, passkeys and recovery codes (for a lost phone).
    #[serde(default)]
    pub reset_mfa: bool,
    /// Any folder on the PC for this user's phones to back up into, their paired phones included:
    /// inside a writable library, or anywhere else (it becomes a library of its own that they're
    /// given). `""`: back to the server's default.
    #[serde(default)]
    pub backup_dir: Option<String>,
    /// Their albums show to everyone who sees photos in them.
    #[serde(default)]
    pub share_albums: Option<bool>,
    /// ...and those people may change them too.
    #[serde(default)]
    pub share_albums_edit: Option<bool>,
    /// They may edit photos they see (turn them the right way up), whoever's phone they came from.
    #[serde(default)]
    pub can_edit_photos: Option<bool>,
}

/// A group, like "Us" or "In-laws": only its members see its folders, admins included.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Group {
    pub id: i64,
    pub name: String,
    pub member_ids: Vec<i64>,
    pub library_ids: Vec<i64>,
    /// The folder on the PC its members' phones back up into (in year folders), unless their
    /// account has its own. None: their own, or the server's default.
    pub backup_dir: Option<String>,
    pub created_at: i64,
    /// Set when its photos are encrypted.
    #[serde(default)]
    pub crypt: Option<GroupCrypt>,
}

/// A private group's encryption.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupCrypt {
    /// The key is in memory: a member signed in since the server started (or the recovery code
    /// was used). Until then its new photos wait.
    pub unlocked: bool,
    /// Encryption is being turned off; its files are being decrypted.
    pub decrypting: bool,
    /// Files checked so far in the current pass, of how many.
    pub progress: Option<(u64, u64)>,
    /// Members with no way in yet: they get one when they sign in or open the app while the group
    /// is unlocked. After a restart, a group whose members all wait needs the recovery code.
    #[serde(default)]
    pub waiting: Vec<i64>,
    /// What the last pass couldn't convert, in words (files it couldn't change, folders it couldn't
    /// reach); None once everything is done. Until then the group isn't wholly encrypted.
    #[serde(default)]
    pub left: Option<String>,
}

/// `POST /api/v1/admin/groups/{id}/encrypt` and `.../recovery-code`: shown once, never stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryCode {
    pub recovery_code: String,
}

/// `POST /api/v1/admin/groups/{id}/unlock`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoverRequest {
    pub code: String,
}

/// `POST /api/v1/admin/groups` (name required) and `PATCH /api/v1/admin/groups/{id}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GroupPatch {
    pub name: Option<String>,
    pub member_ids: Option<Vec<i64>>,
    pub library_ids: Option<Vec<i64>>,
    /// Any folder on the PC: inside one of the group's folders, or anywhere outside your
    /// libraries (it becomes a library of the group's own). `""`: none.
    #[serde(default)]
    pub backup_dir: Option<String>,
}

// ---------------------------------------------------------------------------
// Devices and pairing
// ---------------------------------------------------------------------------

/// `POST /api/v1/devices/pair-code` (signed-in user, for their own phone) or
/// `POST /api/v1/admin/users/{id}/pair-code` (admin, for that account's phone).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairCode {
    pub code: String,
    pub expires_at: i64,
    /// The app link, `cloudform://pair?server=<url>&code=<code>` (`trueform://` for TrueForm).
    pub pair_url: String,
    /// The link to send to a phone, `<server_url>/pair/<code>`: a page that opens the app, or
    /// offers it when it isn't installed yet. The QR code holds this one, so a phone's own camera
    /// app can open it too. TrueForm codes have none (their QR code holds `pair_url`).
    #[serde(default)]
    pub web_url: String,
    pub server_url: String,
    pub qr_svg: String,
    /// Where phones download the app for a first install.
    pub app_url: String,
}

/// `POST /api/v1/pair` (public, rate-limited).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairRequest {
    pub code: String,
    pub device: DeviceHello,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairResponse {
    pub device_id: i64,
    /// Long random bearer token. Store it under an Android Keystore key.
    pub token: String,
    pub server_id: String,
    pub server_name: String,
    pub user: UserInfo,
    /// Other addresses of this server (public HTTPS address, home-network address) the phone can
    /// fall back to when the one it paired with can't be reached.
    #[serde(default)]
    pub alt_urls: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: i64,
    pub name: String,
    pub platform: String,
    /// The owner's display name, for showing; [`owner_id`](Self::owner_id) says whose it is.
    pub owner: String,
    /// The account the device belongs to (display names can repeat).
    #[serde(default)]
    pub owner_id: i64,
    pub app_version: String,
    pub app_version_code: i64,
    pub created_at: i64,
    pub last_seen_at: Option<i64>,
    pub last_backup_at: Option<i64>,
    pub backed_up_count: u64,
    pub revoked: bool,
    pub dest_library_id: Option<i64>,
    /// Folder template, e.g. `{year}` or `{year}/{month}`. Tokens: year, month, device, source.
    pub dest_template: String,
    /// The app it paired: `cloudform` (photo backup) or `trueform` (music sync only).
    #[serde(default)]
    pub app: String,
}

/// `PATCH /api/v1/devices/{id}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DevicePatch {
    pub name: Option<String>,
    pub dest_library_id: Option<i64>,
    pub dest_template: Option<String>,
}

/// `GET /api/v1/device/me` (device token): everything a phone's background job checks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceStatus {
    pub device: DeviceInfo,
    pub server_version: String,
    pub alerts: Vec<Alert>,
    pub app_update: Option<AppRelease>,
    /// The backup destination is reachable and has room.
    pub backup_ready: bool,
    pub backup_blocked_reason: Option<String>,
    /// This phone's account is an admin: it may update CloudForm on the PC
    /// (`/api/v1/device/server-update`).
    #[serde(default)]
    pub admin: bool,
    /// The server's other addresses, so phones learn a public address set after pairing.
    #[serde(default)]
    pub alt_urls: Vec<String>,
    /// This phone's account shares its albums, and lets others change them
    /// (`PATCH /api/v1/account` changes both).
    #[serde(default)]
    pub share_albums: bool,
    #[serde(default)]
    pub share_albums_edit: bool,
    /// This phone's account may edit photos (`POST /api/v1/items/{uid}/rotate`): an admin, or an
    /// account an admin let.
    #[serde(default)]
    pub can_edit_photos: bool,
}

// ---------------------------------------------------------------------------
// Backup ingest (device token)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckItem {
    /// BLAKE3 of the whole file, lowercase hex.
    pub hash: String,
    pub size: u64,
    pub name: String,
    /// Phone's date taken (ms), used to guess the destination folder.
    pub taken_at: Option<i64>,
    /// Phone-side id (MediaStore id or path), echoed back.
    pub local_id: String,
}

/// `POST /api/v1/backup/check`, at most 500 items per call.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckRequest {
    pub items: Vec<CheckItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    /// The server already holds this file; mark it backed up.
    Have,
    /// Upload it.
    Need,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckResult {
    pub local_id: String,
    pub hash: String,
    pub status: CheckStatus,
    #[serde(default)]
    pub rel_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckResponse {
    pub results: Vec<CheckResult>,
}

/// `POST /api/v1/backup/uploads`: start or resume an upload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadStart {
    pub hash: String,
    pub size: u64,
    pub name: String,
    pub taken_at: Option<i64>,
    pub modified_at: Option<i64>,
    pub mime: Option<String>,
    pub local_id: String,
    /// Phone folder the file came from, e.g. `DCIM/Camera` (template token `{source}`).
    pub source_dir: Option<String>,
}

/// `POST /api/v1/cast`: what a TV reads this phone's photos and videos with, as `?cast=` on
/// their URLs (the TV can't send the phone's token). Ask again once half of it is gone.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CastKey {
    pub key: String,
    pub expires_at: i64,
}

/// Returned by start and by each chunk `PUT /api/v1/backup/uploads/{id}?offset=N`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadState {
    pub upload_id: String,
    /// Bytes the server holds; send the next chunk from here.
    pub offset: u64,
    pub chunk_size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitStatus {
    /// Written into the library.
    Committed,
    /// An identical file was already in place; nothing new was written.
    Duplicate,
}

/// `POST /api/v1/backup/uploads/{id}/commit`. Idempotent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitResult {
    pub status: CommitStatus,
    pub library_id: i64,
    pub rel_path: String,
}

/// `POST /api/v1/backup/verify`: before "Free up space" deletes phone copies, the server
/// re-hashes each file on disk. Only `verified` local ids may be deleted from the phone.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyRequest {
    pub items: Vec<VerifyItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyItem {
    pub local_id: String,
    pub hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyResponse {
    pub verified: Vec<String>,
}

// ---------------------------------------------------------------------------
// Library items
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Image,
    Video,
}

/// Compact listing row. The phone keeps a local copy of these.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemSummary {
    pub uid: Uid,
    pub library_id: i64,
    /// Path relative to the library root, `/`-separated.
    pub path: String,
    pub kind: MediaKind,
    /// Date taken, ms UTC.
    pub taken_at: i64,
    /// Offset of the local time where it was taken, in minutes, when known.
    pub tz: Option<i32>,
    pub width: u32,
    pub height: u32,
    pub size: u64,
    pub duration_ms: Option<u64>,
    /// Base64 thumbhash for instant blurred placeholders.
    pub thumbhash: Option<String>,
    /// Thumbnail version; part of thumbnail URLs so caches stay correct.
    pub thumb_v: u32,
    pub mime: String,
    pub origin_device: Option<i64>,
    pub favorite: bool,
}

/// `POST /api/v1/items/{uid}/rotate` → the item as it is now (`ItemSummary`, with a new
/// `thumb_v`). Turns the photo or video clockwise without re-encoding it; the file keeps its dates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RotateRequest {
    /// 90, 180 or 270 (clockwise; -90 is 270).
    pub degrees: i32,
    /// A new random id for each turn asked for: the same request sent again (a retry after a
    /// timeout, at another address) answers without turning it twice.
    #[serde(default)]
    pub op: Option<String>,
}

/// `POST /api/v1/media/zip` → `ZipTicket`: photos and videos to download as one zip.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ZipRequest {
    pub uids: Vec<Uid>,
    /// What the zip is called, without `.zip` (an album's name); else what's in it: `23 photos`.
    #[serde(default)]
    pub name: Option<String>,
}

/// `GET /api/v1/media/zip/{ticket}` is the zip, for 15 minutes and for the account that asked.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ZipTicket {
    pub ticket: String,
}

/// `GET /api/v1/library/changes?cache_id=&since=&limit=` (phone listing sync).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangesResponse {
    pub cache_id: String,
    /// The server cache was rebuilt or `cache_id` did not match: drop the local copy first.
    pub reset: bool,
    pub items: Vec<ItemSummary>,
    pub deleted: Vec<Uid>,
    /// Pass as `since` on the next call.
    pub next: i64,
    pub more: bool,
}

/// `GET /api/v1/timeline/buckets`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Buckets {
    pub buckets: Vec<Bucket>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bucket {
    /// `YYYY-MM` in the photo's local time.
    pub key: String,
    pub count: u64,
    /// Goes up when anything in the month changes: a month with the same count and `v` is as it was.
    #[serde(default)]
    pub v: i64,
}

/// `GET /api/v1/timeline/bucket/{key}`, `GET /api/v1/favorites`, search results.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemList {
    pub items: Vec<ItemSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Crumb {
    pub name: String,
    pub dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirSummary {
    pub name: String,
    /// Path relative to the library root.
    pub dir: String,
    /// Media items in this folder and below.
    pub count: u64,
    pub cover: Option<Uid>,
    pub cover_thumb_v: Option<u32>,
    pub latest: Option<i64>,
}

/// `GET /api/v1/folders?library_id=&dir=`. Without `library_id`, lists libraries as dirs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderListing {
    pub library_id: Option<i64>,
    pub dir: String,
    pub crumbs: Vec<Crumb>,
    pub dirs: Vec<DirSummary>,
    pub items: Vec<ItemSummary>,
}

/// `GET /api/v1/items/{uid}`: info panel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemDetail {
    pub item: ItemSummary,
    pub name: String,
    pub library_name: String,
    pub modified_at: i64,
    /// "exif", "video", "filename" or "file".
    pub date_source: String,
    pub camera: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub origin_device_name: Option<String>,
    pub album_ids: Vec<String>,
}

/// `GET /api/v1/search?q=&from=&to=&kind=`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResults {
    pub items: Vec<ItemSummary>,
    pub dirs: Vec<SearchDir>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchDir {
    pub library_id: i64,
    pub dir: String,
    pub count: u64,
}

// ---------------------------------------------------------------------------
// Albums
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlbumKind {
    /// Files stay where they are; one photo can be in many curated albums.
    Curated,
    /// A real subfolder of a year folder, e.g. `2026/Beach trip`.
    Folder,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlbumSummary {
    /// `c<id>` for curated albums, `f<library_id>:<dir>` for folder albums.
    pub id: String,
    pub kind: AlbumKind,
    pub name: String,
    pub count: u64,
    pub cover: Option<Uid>,
    pub cover_thumb_v: Option<u32>,
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub library_id: Option<i64>,
    pub dir: Option<String>,
    pub owner: Option<String>,
    /// The caller may rename it, pick its cover and add or take out photos.
    pub editable: bool,
    /// The caller may delete it or turn it into the other kind: its owner or an admin (someone
    /// else's album they may only edit isn't).
    #[serde(default)]
    pub removable: bool,
    /// A folder shown in Albums as it is ("Show in Albums"): files never move, and removing it
    /// only takes it out of Albums.
    #[serde(default)]
    pub linked: bool,
}

/// `POST /api/v1/albums/folders`: show a folder in Albums as it is; its subfolders become
/// sub-albums. Nothing on disk changes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderLink {
    pub library_id: i64,
    pub dir: String,
}

/// `POST /api/v1/albums`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlbumCreate {
    pub name: String,
    pub items: Vec<Uid>,
    /// Move the photos into a real subfolder of their year folder.
    #[serde(default)]
    pub move_into_folder: bool,
}

/// `GET /api/v1/albums/{id}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlbumDetail {
    pub album: AlbumSummary,
    /// Folder albums with sub-albums: only what's in the folder itself (each sub-album has its own).
    pub items: Vec<ItemSummary>,
    /// The subfolders of a folder album that hold photos, as albums of their own.
    #[serde(default)]
    pub subalbums: Vec<AlbumSummary>,
}

/// `POST /api/v1/albums/{id}/items`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AlbumItemsChange {
    #[serde(default)]
    pub add: Vec<Uid>,
    #[serde(default)]
    pub remove: Vec<Uid>,
}

/// `PATCH /api/v1/albums/{id}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AlbumPatch {
    pub name: Option<String>,
    pub cover: Option<Uid>,
}

/// `POST /api/v1/albums/{id}/convert`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlbumConvert {
    pub to: AlbumKind,
}

/// `POST /api/v1/admin/import/immich` (admin, at home): copies the albums an Immich account sees into
/// the caller's albums. The photos themselves aren't copied: they're found among the library's files.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImmichImport {
    /// Immich's address, for example `http://192.168.1.20:2283`.
    pub url: String,
    /// An API key from Immich (Account Settings → API Keys) with album.read and asset.read.
    pub api_key: String,
    /// Only report what an import would do.
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImmichImportResult {
    pub albums: Vec<ImmichAlbumResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImmichAlbumResult {
    pub name: String,
    /// Photos and videos in the Immich album.
    pub total: u64,
    /// Of those, found in CloudForm's libraries.
    pub matched: u64,
    /// File names of some that weren't found (at most 20).
    pub missing: Vec<String>,
    /// The CloudForm album they're in; `None` on a dry run or when none were found.
    pub album_id: Option<String>,
    /// The album was there already (an earlier import): it only gained the photos it lacked.
    pub existing: bool,
}

// ---------------------------------------------------------------------------
// Files view
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_at: i64,
    /// Set when the file is a photo or video known to the gallery.
    pub uid: Option<Uid>,
    pub thumb_v: Option<u32>,
    /// A folder: how many things are directly in it (counted up to 10,000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<u32>,
}

/// `GET /api/v1/files?library_id=&path=`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileListing {
    pub library_id: i64,
    pub path: String,
    pub writable: bool,
    pub entries: Vec<FileEntry>,
}

/// `POST /api/v1/files/mkdir`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MkdirRequest {
    pub library_id: i64,
    pub path: String,
    pub name: String,
}

/// `POST /api/v1/files/rename`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenameRequest {
    pub library_id: i64,
    pub path: String,
    pub new_name: String,
}

/// `POST /api/v1/files/move`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoveRequest {
    pub library_id: i64,
    pub paths: Vec<String>,
    /// Destination folder, relative to the library root.
    pub dest: String,
}

/// `POST /api/v1/files/delete`: moves to the trash folder on the same drive. Admins may delete
/// anything; everyone else only what they added (phone backups, browser uploads).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteRequest {
    pub library_id: i64,
    pub paths: Vec<String>,
    /// Only report which paths this account may not delete; nothing moves.
    #[serde(default)]
    pub dry_run: bool,
}

/// Answer to [`DeleteRequest`]: the Trash entries made, so the move can be undone.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteResult {
    pub trash_ids: Vec<i64>,
    /// Dry run: the paths this account may not delete (someone else added them).
    #[serde(default)]
    pub refused: Vec<String>,
}

/// `POST /api/v1/backup/trash` (paired phone): moves photos this phone backed up in the last
/// 30 days to the Trash, e.g. a mistaken picture. Anything else is deleted from a browser.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhoneTrash {
    pub uids: Vec<Uid>,
    /// Only check: `trashed` lists what this phone may delete, `refused` the rest; nothing moves.
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhoneTrashResult {
    pub trashed: Vec<PhoneTrashed>,
    #[serde(default)]
    pub refused: Vec<Uid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhoneTrashed {
    pub uid: Uid,
    /// The phone's own id for the file it backed up (its content URI), if it sent one.
    pub local_id: Option<String>,
}

/// `POST /api/v1/files/uploads`: start a browser upload (chunks and commit like backups).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileUploadStart {
    pub library_id: i64,
    pub dir: String,
    pub name: String,
    pub size: u64,
    /// The file's own modified time (ms), when the sender knows it: the copy on the PC keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileUploadDone {
    pub library_id: i64,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashEntry {
    pub id: i64,
    pub library_id: i64,
    pub original_path: String,
    pub is_dir: bool,
    pub size: u64,
    pub deleted_at: i64,
    pub purge_at: i64,
}

// ---------------------------------------------------------------------------
// Favorites
// ---------------------------------------------------------------------------
// PUT/DELETE /api/v1/favorites/{uid}; GET /api/v1/favorites -> ItemList

// ---------------------------------------------------------------------------
// Share links
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ShareTarget {
    Items {
        uids: Vec<Uid>,
    },
    Album {
        album_id: String,
    },
    Folder {
        library_id: i64,
        dir: String,
    },
    File {
        library_id: i64,
        path: String,
    },
    /// An upload link: anyone with it sends files into this folder, never seeing what's there.
    Drop {
        library_id: i64,
        dir: String,
    },
}

/// `POST /api/v1/shares`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareCreate {
    pub target: ShareTarget,
    /// Upload links: a few words for the people sending files.
    #[serde(default)]
    pub note: Option<String>,
    /// Upload links: the most it takes in all, in bytes (none: no limit beyond the drive's room).
    #[serde(default)]
    pub max_bytes: Option<u64>,
    /// Upload links: each sender's files go in a folder named after them.
    #[serde(default)]
    pub per_person: bool,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub expires_at: Option<i64>,
    #[serde(default = "yes")]
    pub allow_download: bool,
    #[serde(default)]
    pub show_location: bool,
    /// Folder links: people may also add files to the folder (never change or delete any).
    #[serde(default)]
    pub allow_upload: bool,
}

fn yes() -> bool {
    true
}

/// `PATCH /api/v1/shares/{id}`. `password: Some("")` removes the password.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SharePatch {
    pub title: Option<String>,
    pub password: Option<String>,
    /// `Some(0)` removes the expiry.
    pub expires_at: Option<i64>,
    pub allow_download: Option<bool>,
    pub show_location: Option<bool>,
    /// Upload links. `Some("")` removes the note.
    #[serde(default)]
    pub note: Option<String>,
    /// Upload links. `Some(0)` removes the limit.
    #[serde(default)]
    pub max_bytes: Option<u64>,
    #[serde(default)]
    pub per_person: Option<bool>,
    /// Folder links: people may add files too.
    #[serde(default)]
    pub allow_upload: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareInfo {
    pub id: i64,
    pub token: String,
    pub url: String,
    pub target: ShareTarget,
    pub title: String,
    pub has_password: bool,
    pub expires_at: Option<i64>,
    pub allow_download: bool,
    pub show_location: bool,
    pub created_at: i64,
    pub views: u64,
    pub downloads: u64,
    pub revoked: bool,
    pub count: u64,
    pub cover: Option<Uid>,
    pub cover_thumb_v: Option<u32>,
    /// Upload links: the note for senders.
    #[serde(default)]
    pub note: Option<String>,
    /// Upload links: the most they take in all, in bytes.
    #[serde(default)]
    pub max_bytes: Option<u64>,
    #[serde(default)]
    pub per_person: bool,
    /// Upload links: what has come in so far.
    #[serde(default)]
    pub received_files: u64,
    #[serde(default)]
    pub received_bytes: u64,
    #[serde(default)]
    pub last_received_at: Option<i64>,
    /// Folder links: people may add files too (read and write).
    #[serde(default)]
    pub allow_upload: bool,
}

/// `GET /api/v1/shares/{id}/uploads`: one file that came in through an upload link.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareUpload {
    /// The name the sender gave.
    pub sender: String,
    /// Where it landed, relative to the library.
    pub path: String,
    pub size: u64,
    pub at: i64,
}

// ---------------------------------------------------------------------------
// Settings (admin)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThumbFormat {
    Webp,
    Jpeg,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThumbSettings {
    /// Grid thumbnail long edge, 160..=720.
    pub grid_px: u32,
    pub format: ThumbFormat,
    /// 1..=100.
    pub quality: u8,
    pub preview_cap_gb: u32,
    /// Folder for thumbnails, previews and the metadata index (best on an SSD); empty means
    /// `cache` in CloudForm's data folder. Takes effect after a restart; the cache rebuilds there.
    pub cache_dir: Option<String>,
}

impl Default for ThumbSettings {
    fn default() -> Self {
        Self {
            grid_px: 360,
            format: ThumbFormat::Webp,
            quality: 75,
            preview_cap_gb: 20,
            cache_dir: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupSettings {
    /// Uploads stop when the destination drive has less free space than this.
    pub free_space_floor_gb: u32,
    /// Template for new phones, e.g. `{year}`.
    pub default_template: String,
    pub default_library_id: Option<i64>,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            free_space_floor_gb: 20,
            default_template: "{year}".into(),
            default_library_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    pub auto_install: bool,
    /// Local hour (0-23) for installing updates.
    pub quiet_hour: u8,
    /// Include pre-releases.
    pub beta: bool,
    /// `owner/name` of the GitHub repo with signed releases.
    pub github_repo: String,
    /// Override for the release feed (testing); signatures are still required.
    pub feed_url: Option<String>,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            auto_install: true,
            quiet_hour: 3,
            beta: false,
            github_repo: "rockenrooster/cloudform".into(),
            feed_url: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapshotSettings {
    /// Folder for nightly state snapshots; defaults to `<data>/snapshots`.
    pub dir: Option<String>,
    pub keep: u32,
    pub hour: u8,
}

impl Default for SnapshotSettings {
    fn default() -> Self {
        Self {
            dir: None,
            keep: 14,
            hour: 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub server_name: String,
    /// Public HTTPS address, e.g. `https://photos.example.com`; used in share links and QR codes.
    pub public_url: Option<String>,
    /// CIDRs that count as home (admin pages, no MFA). Defaults cover private ranges and VPNs.
    pub home_networks: Vec<String>,
    /// Reverse proxies whose X-Forwarded-For is trusted.
    pub trusted_proxies: Vec<String>,
    pub thumbs: ThumbSettings,
    pub backup: BackupSettings,
    pub trash_retention_days: u32,
    pub snapshots: SnapshotSettings,
    pub updates: UpdateSettings,
    /// Keep the PC from sleeping while the service runs.
    pub keep_awake: bool,
    /// Hour (0-23) for the nightly rescan.
    pub rescan_hour: u8,
    /// New curated albums move photos into a folder by default.
    pub albums_move_by_default: bool,
    /// Who handles HTTPS and its certificate.
    pub https: HttpsSettings,
    /// Music sync for TrueForm phones (off: nothing is indexed and the music routes answer 404).
    pub music_sync: bool,
}

/// Who holds the HTTPS certificate for the public address.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HttpsProvider {
    /// A reverse proxy in front of CloudForm (the usual setup); CloudForm itself speaks HTTP.
    #[default]
    ReverseProxy,
    /// CloudForm gets and renews a Let's Encrypt certificate and serves HTTPS itself.
    Cloudform,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HttpsSettings {
    pub provider: HttpsProvider,
    /// With `CloudForm`: the host name whose DNS points at this PC's public address.
    pub domain: String,
    /// Optional contact address for the certificate authority.
    pub email: String,
    /// Port CloudForm's HTTPS listens on; outside, port 443 must reach it.
    pub port: u16,
    /// ACME directory URL; Let's Encrypt when empty (set the staging URL to test).
    pub acme_directory: Option<String>,
}

impl Default for HttpsSettings {
    fn default() -> Self {
        Self {
            provider: HttpsProvider::ReverseProxy,
            domain: String::new(),
            email: String::new(),
            port: 443,
            acme_directory: None,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            server_name: "CloudForm".into(),
            public_url: None,
            home_networks: vec![
                "127.0.0.0/8".into(),
                "10.0.0.0/8".into(),
                "172.16.0.0/12".into(),
                "192.168.0.0/16".into(),
                "100.64.0.0/10".into(),
                "169.254.0.0/16".into(),
                "::1/128".into(),
                "fc00::/7".into(),
                "fe80::/10".into(),
            ],
            trusted_proxies: vec![],
            thumbs: ThumbSettings::default(),
            backup: BackupSettings::default(),
            trash_retention_days: 30,
            snapshots: SnapshotSettings::default(),
            updates: UpdateSettings::default(),
            keep_awake: true,
            rescan_hour: 4,
            albums_move_by_default: false,
            https: HttpsSettings::default(),
            music_sync: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Music sync for TrueForm (a TrueForm phone's device token; Settings → Music sync). The PC keeps the
// master copy in music libraries; phones follow its index, and send or delete only what their
// owner confirmed. Design: docs/plan/12-sync.md in the TrueForm repository.
// ---------------------------------------------------------------------------

/// `GET /api/v1/music/libraries`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicLibraries {
    pub server_name: String,
    /// Changes when the server's index is rebuilt: phones then read every library from scratch.
    pub cache_id: String,
    /// The server's other addresses (see [`PairResponse::alt_urls`]).
    #[serde(default)]
    pub alt_urls: Vec<String>,
    pub libraries: Vec<MusicLibrary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicLibrary {
    pub id: i64,
    pub name: String,
    pub online: bool,
    pub writable: bool,
    /// Files ready to sync (checksum known) and their size.
    pub files: u64,
    pub bytes: u64,
    /// Files still being read for their checksum; they join the change feed when done.
    pub indexing: u64,
}

/// `GET /api/v1/music/folders?library=`: each folder's own files (not its subfolders').
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicFolder {
    /// `/`-separated, relative to the library; "" is the library itself.
    pub dir: String,
    pub files: u64,
    pub bytes: u64,
}

/// `GET /api/v1/music/changes?library=&cache_id=&since=&limit=`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicChanges {
    pub cache_id: String,
    /// The phone's `cache_id` was not this one: forget what is known and take these from scratch.
    pub reset: bool,
    /// Pass as `since` next time.
    pub cursor: i64,
    pub more: bool,
    pub entries: Vec<MusicEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicEntry {
    pub path: String,
    pub size: u64,
    /// Modified time on the PC, ms.
    pub mtime: i64,
    /// SHA-256 of the file, lowercase hex ("" for a deleted file).
    pub sha256: String,
    pub deleted: bool,
    /// Whether this account may delete or replace it on the PC: an admin any file, another account
    /// what its phones sent. The delete and upload routes check again.
    #[serde(default)]
    pub deletable: bool,
}

/// `POST /api/v1/music/uploads`: a file from a phone, after its owner chose "Send to PC". Then the
/// chunks (`PUT /api/v1/music/uploads/{id}?offset=`, raw bytes, at most 8 MiB) and the commit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicUploadStart {
    pub library: i64,
    pub path: String,
    pub size: u64,
    pub sha256: String,
    /// SHA-256 of the PC copy this replaces (a file changed on the phone): that copy goes to the
    /// Trash first. Without it, a file already there is never replaced (409 `exists`).
    #[serde(default)]
    pub replaces: Option<String>,
}

/// `POST /api/v1/music/uploads/{id}/commit`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicCommitResult {
    pub library: i64,
    pub path: String,
    pub sha256: String,
    /// The PC copy it replaced, now in the Trash.
    #[serde(default)]
    pub replaced_trash_id: Option<i64>,
}

/// `POST /api/v1/music/delete`: files deleted on a phone that its owner also wants gone from the PC.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicDeleteRequest {
    pub library: i64,
    pub items: Vec<MusicDeleteItem>,
    /// Only sort the items into `trashed` (allowed) and `refused`; nothing moves.
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicDeleteItem {
    pub path: String,
    /// The file as the phone knew it: a file edited on the PC since is refused.
    pub sha256: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MusicDeleteResult {
    pub trashed: Vec<MusicTrashed>,
    pub refused: Vec<MusicRefused>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicTrashed {
    pub path: String,
    /// Its Trash entry (`POST /api/v1/trash/{id}/restore` puts it back); 0 on a dry run.
    pub trash_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicRefused {
    pub path: String,
    /// `not_yours` (another account added it), `changed` (edited on the PC since) or `gone`.
    pub reason: String,
}

/// `PUT /api/v1/music/status`: a phone's summary, shown under Settings → Music sync.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MusicStatus {
    pub files: u64,
    pub bytes: u64,
    /// Files waiting to be copied to the phone.
    pub waiting: u64,
    /// Changes on the phone waiting for its owner's decision.
    pub decisions: u64,
    /// When the phone last finished a sync, ms.
    pub last_sync: i64,
    /// Set by the server: when the phone sent this.
    #[serde(default)]
    pub reported_at: i64,
}

/// `GET /api/v1/admin/music` (Settings → Music sync).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicAdmin {
    pub enabled: bool,
    pub libraries: Vec<MusicLibraryAdmin>,
    pub phones: Vec<MusicPhone>,
    /// Accounts that aren't admins, for "who may sync it" (admins always may).
    pub accounts: Vec<MusicAccount>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicLibraryAdmin {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub writable: bool,
    pub online: bool,
    pub files: u64,
    pub bytes: u64,
    pub indexing: u64,
    /// The accounts besides admins that may sync it.
    pub account_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicPhone {
    pub device_id: i64,
    pub name: String,
    pub owner: String,
    pub last_seen_at: Option<i64>,
    pub revoked: bool,
    pub status: Option<MusicStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicAccount {
    pub id: i64,
    pub name: String,
}

/// `PUT /api/v1/admin/music/libraries/{id}/accounts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicAccounts {
    pub account_ids: Vec<i64>,
}

// ---------------------------------------------------------------------------
// Updates
// ---------------------------------------------------------------------------

/// Signed release manifest (`manifest.json`, signed by `manifest.json.sig`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseManifest {
    pub version: String,
    pub released_at: i64,
    pub notes: String,
    pub assets: Vec<ReleaseAsset>,
    /// Android app inside this release.
    pub android: Option<AndroidBuild>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    /// "server-windows-x64" (zip with cloudform.exe and cloudform.apk) or "android-apk".
    pub kind: String,
    pub size: u64,
    pub blake3: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AndroidBuild {
    pub version_code: i64,
    pub version_name: String,
    pub min_sdk: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    Idle,
    Checking,
    Downloading,
    /// Downloaded and verified; installs at the quiet hour or on request.
    Ready,
    Installing,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseInfo {
    pub version: String,
    pub notes: String,
    pub released_at: i64,
}

/// `GET /api/v1/admin/updates`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateStatus {
    pub current: String,
    pub state: UpdateState,
    pub latest: Option<ReleaseInfo>,
    pub last_check: Option<i64>,
    pub last_error: Option<String>,
    /// True when running under the supervisor, which can swap versions and roll back.
    pub supervised: bool,
    pub history: Vec<UpdateEvent>,
    /// A GitHub token for a private release repository is stored.
    #[serde(default)]
    pub token_set: bool,
    /// When that token expires, as GitHub reported on the last check.
    #[serde(default)]
    pub token_expires_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateEvent {
    pub at: i64,
    pub from: String,
    pub to: String,
    /// "installed", "rolled_back", "failed".
    pub outcome: String,
    pub detail: String,
}

/// `GET /api/v1/app/latest`: the Android build this server hosts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppRelease {
    pub version_code: i64,
    pub version_name: String,
    pub size: u64,
    pub blake3: String,
    /// Absolute path on this server, e.g. `/app/cloudform-0.2.0.apk`.
    pub url: String,
    pub notes: String,
}

// ---------------------------------------------------------------------------
// Audit
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: i64,
    pub at: i64,
    pub user: Option<String>,
    pub ip: String,
    pub action: String,
    pub detail: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_target_is_tagged() {
        let t = ShareTarget::Folder {
            library_id: 1,
            dir: "2026".into(),
        };
        let s = serde_json::to_string(&t).unwrap();
        assert_eq!(s, r#"{"type":"folder","library_id":1,"dir":"2026"}"#);
        let back: ShareTarget = serde_json::from_str(&s).unwrap();
        assert!(matches!(back, ShareTarget::Folder { library_id: 1, .. }));
    }

    #[test]
    fn settings_roundtrip_with_defaults() {
        let s = Settings::default();
        let v = serde_json::to_value(&s).unwrap();
        let back: Settings = serde_json::from_value(v).unwrap();
        assert_eq!(back, s);
    }
}
