// Mirror of crates/cf-proto/src/lib.rs (the source of truth). JSON is snake_case and
// timestamps are milliseconds since the Unix epoch, UTC. Rust `Option<T>` arrives as `T | null`;
// optional request fields (`?`) may be left out.

export const API_VERSION = 1;
/** Largest accepted upload chunk, in bytes. */
export const MAX_CHUNK = 8 * 1024 * 1024;
export const VERSION_HEADER = 'x-cloudform-version';

export type Uid = string;

// ---- Errors ---------------------------------------------------------------

export interface ApiErrorBody {
	error: string;
	message: string;
	detail?: unknown;
}

export type ErrorCode =
	| 'bad_request'
	| 'unauthorized'
	| 'forbidden'
	| 'not_found'
	| 'conflict'
	| 'rate_limited'
	| 'home_only'
	| 'mfa_setup_required'
	| 'offset_mismatch'
	| 'hash_mismatch'
	| 'disk_full'
	| 'library_offline'
	| 'read_only'
	| 'needs_setup'
	| 'password_required'
	| 'expired'
	| 'internal';

// ---- Server info and health -----------------------------------------------

export interface ServerInfo {
	server_id: string;
	name: string;
	version: string;
	api: number;
	needs_setup: boolean;
	/** True when the caller is on the home network or VPN. */
	home: boolean;
	min_app_version_code: number;
	/** Music sync for TrueForm phones is on (Settings → Music sync). */
	music_sync?: boolean;
}

export interface HealthPing {
	status: string;
	version: string;
}

export type Level = 'ok' | 'warn' | 'error';

export interface HealthCheck {
	id: string;
	title: string;
	level: Level;
	detail: string;
	fix?: string | null;
}

/** `POST /admin/users/{id}/setup-link`: a one-time link for a first sign-in from anywhere. */
export interface SetupLink {
	url: string;
	expires_at: number;
	/** Uses the public address; false: none is set, so it only works at home. */
	public: boolean;
}

/** `GET /auth/setup-link/{token}`: who a still-usable link is for. */
export interface SetupLinkInfo {
	username: string;
	display_name: string;
	expires_at: number;
}

/** `GET /admin/storage`: what the cache folder holds, and the room on its drive. */
export interface CacheUsage {
	path: string;
	thumbs_bytes: number;
	previews_bytes: number;
	index_bytes: number;
	other_bytes: number;
	total_bytes: number;
	files: number;
	free_bytes: number | null;
	disk_bytes: number | null;
	preview_cap_bytes: number;
	measured_at: number;
}

export interface HealthReport {
	overall: Level;
	checks: HealthCheck[];
	generated_at: number;
}

export interface Alert {
	id: number;
	key: string;
	level: Level;
	title: string;
	detail: string;
	created_at: number;
}

// ---- First-run setup ------------------------------------------------------

export interface NewLibrary {
	name: string;
	/** Absolute folder path on the PC. */
	path: string;
	writable: boolean;
	/** A music library for TrueForm phones: never shown in Photos. */
	music?: boolean;
	/** A Files library: any files, never scanned into Photos, never a backup destination. */
	files?: boolean;
}

export interface SetupRequest {
	username: string;
	display_name: string;
	password: string;
	server_name: string | null;
	libraries: NewLibrary[];
}

export interface BrowseResponse {
	/** Empty string lists drives. */
	path: string;
	parent: string | null;
	entries: BrowseEntry[];
}

export interface BrowseEntry {
	name: string;
	path: string;
}

// ---- Auth and accounts ----------------------------------------------------

export interface DeviceHello {
	name: string;
	platform: string;
	app_version: string;
	app_version_code: number;
}

export interface LoginRequest {
	username: string;
	password: string;
	device?: DeviceHello | null;
}

export type LoginStatus = 'ok' | 'mfa_required';
export type MfaMethod = 'totp' | 'passkey' | 'recovery';

export interface LoginResponse {
	status: LoginStatus;
	user: UserInfo | null;
	mfa_token: string | null;
	/** Available second factors. */
	methods: MfaMethod[];
	device: PairResponse | null;
}

export interface MfaRequest {
	mfa_token: string;
	method: MfaMethod;
	code?: string | null;
	/** WebAuthn assertion (`PublicKeyCredential` JSON) for passkeys. */
	passkey?: unknown;
}

export interface PasskeyOptionsRequest {
	mfa_token: string;
}

export interface UserInfo {
	id: number;
	username: string;
	display_name: string;
	is_admin: boolean;
	has_totp: boolean;
	passkeys: number;
	recovery_codes_left: number;
	/** Their albums show to everyone who sees photos in them. */
	share_albums: boolean;
	/** ...and those people may change them (name, cover, photos; never delete them). */
	share_albums_edit: boolean;
	/** An admin let this account edit photos (turn them the right way up). Admins always may. */
	can_edit_photos: boolean;
}

/** `PATCH /api/v1/account`: your own settings. */
export interface AccountPatch {
	share_albums?: boolean;
	share_albums_edit?: boolean;
}

export interface Me {
	user: UserInfo;
	home: boolean;
	libraries: LibraryInfo[];
	server_name: string;
	version: string;
	/** Admins only: addresses that reach the server directly at home (home network, then this PC). */
	home_urls: string[];
}

export interface TotpBegin {
	secret: string;
	otpauth_url: string;
	/** QR code of `otpauth_url` as an inline SVG document. */
	qr_svg: string;
}

export interface CodeRequest {
	code: string;
}

export interface RecoveryCodes {
	codes: string[];
}

export interface PasswordChange {
	current: string;
	new: string;
}

export interface PasswordConfirm {
	password: string;
}

export interface SessionInfo {
	id: string;
	created_at: number;
	last_seen_at: number;
	ip: string;
	user_agent: string;
	current: boolean;
}

export interface PasskeyInfo {
	id: number;
	name: string;
	created_at: number;
	last_used_at: number | null;
}

export interface PasskeyRegister {
	name: string;
	/** `PublicKeyCredential` JSON from `navigator.credentials.create`. */
	credential: unknown;
}

/** WebAuthn options as the server sends them: binary fields are base64url strings. */
export interface WebAuthnOptions {
	publicKey: Record<string, unknown>;
	mediation?: string;
}

// ---- Libraries and users (admin) ------------------------------------------

export interface LibraryInfo {
	id: number;
	name: string;
	/** Full PC path; only sent to admins. */
	path: string | null;
	writable: boolean;
	online: boolean;
	item_count: number;
	free_bytes: number | null;
	total_bytes: number | null;
	/** Decided by the first scan: true on drive pools and others (tracked by path), false on normal drives. */
	tracked_by_path?: boolean | null;
	/** The groups it's in (only their members see it). Sent to admins only. */
	group_ids?: number[];
	/** `photos` (scanned into Photos) or `files` (any files, never in Photos). Older servers: empty. */
	kind?: 'photos' | 'files' | '';
}

export interface LibraryPatch {
	name?: string | null;
	writable?: boolean | null;
}

export interface AdminUser {
	user: UserInfo;
	library_ids: number[];
	disabled: boolean;
	created_at: number;
	/** The folder on the PC this user's phones back up into; null: the server's default. */
	backup_dir: string | null;
}

export interface NewUser {
	username: string;
	display_name: string;
	password: string;
	is_admin: boolean;
	library_ids: number[];
	backup_dir?: string | null;
}

export interface UserPatch {
	display_name?: string | null;
	password?: string | null;
	is_admin?: boolean | null;
	disabled?: boolean | null;
	library_ids?: number[] | null;
	/** Clears TOTP, passkeys and recovery codes (for a lost phone). */
	reset_mfa?: boolean;
	/** Any folder on the PC for their phones (paired ones too); '' = the server's default. */
	backup_dir?: string | null;
	share_albums?: boolean | null;
	share_albums_edit?: boolean | null;
	/** May edit photos they see (turn them), whoever's phone they came from. */
	can_edit_photos?: boolean | null;
}

/** A group, like "Us" or "In-laws": only its members see its folders, admins included. */
export interface Group {
	id: number;
	name: string;
	member_ids: number[];
	library_ids: number[];
	/** Where members' phones back up (in year folders), unless their account has its own folder. */
	backup_dir: string | null;
	created_at: number;
	/** Set when its photos are encrypted. */
	crypt?: GroupCrypt | null;
}

/** A private group's encryption. */
export interface GroupCrypt {
	/** The key is in memory: a member signed in since the server started (or the recovery code was used). */
	unlocked: boolean;
	/** Encryption is being turned off; its files are being decrypted. */
	decrypting: boolean;
	/** [files checked, of how many] in the current pass. */
	progress: [number, number] | null;
	/** Members with no way in yet (they get one when they sign in or open the app while it's unlocked). */
	waiting?: number[];
	/** What the last pass couldn't convert, in words; null once everything is done. */
	left?: string | null;
}

/** Shown once, never stored. */
export interface RecoveryCode {
	recovery_code: string;
}

export interface RecoverRequest {
	code: string;
}

/** POST /admin/groups (name required) and PATCH /admin/groups/{id}. */
export interface GroupPatch {
	name?: string | null;
	member_ids?: number[] | null;
	library_ids?: number[] | null;
	/** Any folder on the PC; one outside your libraries becomes a library of the group's own. '' = none. */
	backup_dir?: string | null;
}

// ---- Devices and pairing --------------------------------------------------

export interface PairCode {
	code: string;
	expires_at: number;
	/** The app link, `cloudform://pair?server=<url>&code=<code>` (`trueform://` for TrueForm). */
	pair_url: string;
	/** The link to send to a phone, `<server_url>/pair/<code>`; the QR code holds it too. Empty for TrueForm. */
	web_url: string;
	server_url: string;
	qr_svg: string;
	/** Where phones download the app for a first install. */
	app_url: string;
}

export interface PairRequest {
	code: string;
	device: DeviceHello;
}

export interface PairResponse {
	device_id: number;
	token: string;
	server_id: string;
	server_name: string;
	user: UserInfo;
}

export interface DeviceInfo {
	id: number;
	name: string;
	platform: string;
	/** The owner's display name, for showing; `owner_id` says whose it is. */
	owner: string;
	/** The account the device belongs to (display names can repeat). */
	owner_id: number;
	app_version: string;
	app_version_code: number;
	created_at: number;
	last_seen_at: number | null;
	last_backup_at: number | null;
	backed_up_count: number;
	revoked: boolean;
	dest_library_id: number | null;
	/** Folder template, e.g. `{year}` or `{year}/{month}`. Tokens: year, month, device, source. */
	dest_template: string;
	/** `cloudform` (photo backup) or `trueform` (music sync only). */
	app?: string;
}

export interface DevicePatch {
	name?: string | null;
	dest_library_id?: number | null;
	dest_template?: string | null;
}

export interface DeviceStatus {
	device: DeviceInfo;
	server_version: string;
	alerts: Alert[];
	app_update: AppRelease | null;
	backup_ready: boolean;
	backup_blocked_reason: string | null;
}

// ---- Backup ingest (device token; not used by the web app) -----------------

export interface CheckItem {
	hash: string;
	size: number;
	name: string;
	taken_at: number | null;
	local_id: string;
}

export interface CheckRequest {
	items: CheckItem[];
}

export type CheckStatus = 'have' | 'need';

export interface CheckResult {
	local_id: string;
	hash: string;
	status: CheckStatus;
	rel_path: string | null;
}

export interface CheckResponse {
	results: CheckResult[];
}

export interface UploadStart {
	hash: string;
	size: number;
	name: string;
	taken_at: number | null;
	modified_at: number | null;
	mime: string | null;
	local_id: string;
	source_dir: string | null;
}

/** Returned by upload start and by each chunk PUT. */
export interface UploadState {
	upload_id: string;
	/** Bytes the server holds; send the next chunk from here. */
	offset: number;
	chunk_size: number;
}

export type CommitStatus = 'committed' | 'duplicate';

export interface CommitResult {
	status: CommitStatus;
	library_id: number;
	rel_path: string;
}

// ---- Library items --------------------------------------------------------

export type MediaKind = 'image' | 'video';

export interface ItemSummary {
	uid: Uid;
	library_id: number;
	/** Path relative to the library root, `/`-separated. */
	path: string;
	kind: MediaKind;
	/** Date taken, ms UTC. */
	taken_at: number;
	/** Offset of the local time where it was taken, in minutes, when known. */
	tz: number | null;
	width: number;
	height: number;
	size: number;
	duration_ms: number | null;
	/** Base64 thumbhash for instant blurred placeholders. */
	thumbhash: string | null;
	/** Thumbnail version; part of thumbnail URLs so caches stay correct. */
	thumb_v: number;
	mime: string;
	origin_device: number | null;
	favorite: boolean;
}

export interface ChangesResponse {
	cache_id: string;
	reset: boolean;
	items: ItemSummary[];
	deleted: Uid[];
	next: number;
	more: boolean;
}

export interface Buckets {
	buckets: Bucket[];
}

export interface Bucket {
	/** `YYYY-MM` in the photo's local time. */
	key: string;
	count: number;
	/** Goes up when anything in the month changes. */
	v: number;
}

export interface ItemList {
	items: ItemSummary[];
}

export interface Crumb {
	name: string;
	dir: string;
}

export interface DirSummary {
	name: string;
	/** Path relative to the library root. */
	dir: string;
	/** Media items in this folder and below. */
	count: number;
	cover: Uid | null;
	cover_thumb_v: number | null;
	latest: number | null;
	/**
	 * NOT in cf-proto yet: the root listing (no `library_id`) returns libraries as dirs,
	 * and the web app needs each one's id. Falls back to matching `Me.libraries` by name.
	 */
	library_id?: number | null;
}

export interface FolderListing {
	library_id: number | null;
	dir: string;
	crumbs: Crumb[];
	dirs: DirSummary[];
	items: ItemSummary[];
}

export type DateSource = 'exif' | 'video' | 'filename' | 'file';

export interface ItemDetail {
	item: ItemSummary;
	name: string;
	library_name: string;
	modified_at: number;
	date_source: DateSource | string;
	camera: string | null;
	lat: number | null;
	lon: number | null;
	origin_device_name: string | null;
	album_ids: string[];
}

export interface SearchResults {
	items: ItemSummary[];
	dirs: SearchDir[];
}

export interface SearchDir {
	library_id: number;
	dir: string;
	count: number;
}

// ---- Albums ---------------------------------------------------------------

export type AlbumKind = 'curated' | 'folder';

export interface AlbumSummary {
	/** `c<id>` for curated albums, `f<library_id>:<dir>` for folder albums. */
	id: string;
	kind: AlbumKind;
	name: string;
	count: number;
	cover: Uid | null;
	cover_thumb_v: number | null;
	start: number | null;
	end: number | null;
	library_id: number | null;
	dir: string | null;
	owner: string | null;
	/** You may rename it, pick its cover and add or take out photos. */
	editable: boolean;
	/** You may delete it or change its kind: yours, or as an admin. */
	removable: boolean;
	/** A folder shown in Albums as it is: removing it only takes it out of Albums. */
	linked: boolean;
}

/** Show a folder in Albums as it is; its subfolders become sub-albums. */
export interface FolderLink {
	library_id: number;
	dir: string;
}

export interface AlbumCreate {
	name: string;
	items: Uid[];
	/** Move the photos into a real subfolder of their year folder. */
	move_into_folder?: boolean;
}

export interface AlbumDetail {
	album: AlbumSummary;
	/** With sub-albums: only what's in the folder itself. */
	items: ItemSummary[];
	/** A folder album's subfolders that hold photos, as albums of their own. */
	subalbums: AlbumSummary[];
}

export interface AlbumItemsChange {
	add?: Uid[];
	remove?: Uid[];
}

export interface AlbumPatch {
	name?: string | null;
	cover?: Uid | null;
}

export interface AlbumConvert {
	to: AlbumKind;
}

/** `POST /api/v1/admin/import/immich`. */
export interface ImmichImport {
	url: string;
	api_key: string;
	dry_run?: boolean;
}

export interface ImmichImportResult {
	albums: ImmichAlbumResult[];
}

export interface ImmichAlbumResult {
	name: string;
	total: number;
	matched: number;
	/** File names of some not found (at most 20). */
	missing: string[];
	album_id: string | null;
	existing: boolean;
}

// ---- Files view -----------------------------------------------------------

export interface FileEntry {
	name: string;
	is_dir: boolean;
	size: number;
	modified_at: number;
	/** Set when the file is a photo or video known to the gallery. */
	uid: Uid | null;
	thumb_v: number | null;
}

export interface FileListing {
	library_id: number;
	path: string;
	writable: boolean;
	entries: FileEntry[];
}

export interface MkdirRequest {
	library_id: number;
	path: string;
	name: string;
}

export interface RenameRequest {
	library_id: number;
	path: string;
	new_name: string;
}

export interface MoveRequest {
	library_id: number;
	paths: string[];
	/** Destination folder, relative to the library root. */
	dest: string;
}

export interface DeleteRequest {
	library_id: number;
	paths: string[];
	/** Only report which paths this account may not delete; nothing moves. */
	dry_run?: boolean;
}

/** The Trash entries a delete made, so it can be undone. */
export interface DeleteResult {
	trash_ids: number[];
	/** Dry run: the paths someone else added (only they or an admin can delete them). */
	refused: string[];
}

/** In a delete's error when one couldn't go: what went before it. */
export interface DeleteStopped {
	trash_ids: number[];
	/** How many of `paths` are dealt with, from the first. */
	done: number;
}

/** Photos and videos to download as one zip. */
export interface ZipRequest {
	uids: Uid[];
	/** What it's called, without `.zip`; else what's in it ("23 photos"). */
	name?: string;
}

/** The zip's address (`mediaZipUrl`), for 15 minutes and for the same account. */
export interface ZipTicket {
	ticket: string;
}

export interface FileUploadStart {
	library_id: number;
	dir: string;
	name: string;
	size: number;
	/** The file's own modified time (ms): the copy on the PC keeps it. */
	modified_at?: number;
}

export interface FileUploadDone {
	library_id: number;
	path: string;
}

export interface TrashEntry {
	id: number;
	library_id: number;
	original_path: string;
	is_dir: boolean;
	size: number;
	deleted_at: number;
	purge_at: number;
}

// ---- Share links ----------------------------------------------------------

export type ShareTarget =
	| { type: 'items'; uids: Uid[] }
	| { type: 'album'; album_id: string }
	| { type: 'folder'; library_id: number; dir: string }
	| { type: 'file'; library_id: number; path: string }
	/** An upload link: anyone with it sends files into this folder, never seeing what's there. */
	| { type: 'drop'; library_id: number; dir: string };

export interface ShareCreate {
	target: ShareTarget;
	title?: string | null;
	password?: string | null;
	expires_at?: number | null;
	allow_download?: boolean;
	show_location?: boolean;
	/** Upload links: a few words for the people sending files. */
	note?: string | null;
	/** Upload links: the most they take in all, in bytes. */
	max_bytes?: number | null;
	/** Upload links: each sender's files go in a folder named after them. */
	per_person?: boolean;
	/** Folder links: people may add files too (never change or delete any). */
	allow_upload?: boolean;
}

/** `password: ""` removes the password; `expires_at: 0` removes the expiry. */
export interface SharePatch {
	title?: string | null;
	password?: string | null;
	expires_at?: number | null;
	allow_download?: boolean | null;
	show_location?: boolean | null;
	/** Upload links. `""` removes the note. */
	note?: string | null;
	/** Upload links. `0` removes the limit. */
	max_bytes?: number | null;
	per_person?: boolean | null;
	/** Folder links: people may add files too. */
	allow_upload?: boolean | null;
}

export interface ShareInfo {
	id: number;
	token: string;
	url: string;
	target: ShareTarget;
	title: string;
	has_password: boolean;
	expires_at: number | null;
	allow_download: boolean;
	show_location: boolean;
	created_at: number;
	views: number;
	downloads: number;
	revoked: boolean;
	count: number;
	cover: Uid | null;
	cover_thumb_v: number | null;
	/** Upload links. */
	note?: string | null;
	max_bytes?: number | null;
	per_person?: boolean;
	received_files?: number;
	received_bytes?: number;
	last_received_at?: number | null;
	/** Folder links: people may add files too (read and write). */
	allow_upload?: boolean;
}

/** One file that came in through an upload link. */
export interface ShareUpload {
	sender: string;
	/** Where it landed, relative to the library. */
	path: string;
	size: number;
	at: number;
}

// ---- Settings (admin) -----------------------------------------------------

export type ThumbFormat = 'webp' | 'jpeg';

export interface ThumbSettings {
	/** Grid thumbnail long edge, 160..=720. */
	grid_px: number;
	format: ThumbFormat;
	/** 1..=100. */
	quality: number;
	preview_cap_gb: number;
	/** Folder for thumbnails, previews and the metadata index; empty: in the data folder. Applies on restart. */
	cache_dir: string | null;
}

export interface BackupSettings {
	free_space_floor_gb: number;
	default_template: string;
	default_library_id: number | null;
}

export interface UpdateSettings {
	auto_install: boolean;
	/** Local hour (0-23) for installing updates. */
	quiet_hour: number;
	beta: boolean;
	/** `owner/name` of the GitHub repo with signed releases. */
	github_repo: string;
	feed_url: string | null;
}

export interface SnapshotSettings {
	dir: string | null;
	keep: number;
	hour: number;
}

export interface Settings {
	server_name: string;
	public_url: string | null;
	home_networks: string[];
	trusted_proxies: string[];
	thumbs: ThumbSettings;
	backup: BackupSettings;
	trash_retention_days: number;
	snapshots: SnapshotSettings;
	updates: UpdateSettings;
	keep_awake: boolean;
	rescan_hour: number;
	albums_move_by_default: boolean;
	https: HttpsSettings;
	/** Music sync for TrueForm phones. */
	music_sync: boolean;
}

// ---- Music sync (Settings → Music sync) -------------------------------------

export interface MusicStatus {
	files: number;
	bytes: number;
	/** Files waiting to be copied to the phone. */
	waiting: number;
	/** Changes on the phone waiting for its owner's decision. */
	decisions: number;
	last_sync: number;
	reported_at: number;
}

export interface MusicLibraryAdmin {
	id: number;
	name: string;
	path: string;
	writable: boolean;
	online: boolean;
	files: number;
	bytes: number;
	/** Files still being read for their checksum. */
	indexing: number;
	/** Accounts besides admins that may sync it. */
	account_ids: number[];
}

export interface MusicPhone {
	device_id: number;
	name: string;
	owner: string;
	last_seen_at: number | null;
	revoked: boolean;
	status: MusicStatus | null;
}

export interface MusicAdmin {
	enabled: boolean;
	libraries: MusicLibraryAdmin[];
	phones: MusicPhone[];
	accounts: { id: number; name: string }[];
}

/** Who holds the HTTPS certificate: a reverse proxy in front of CloudForm, or CloudForm itself. */
export type HttpsProvider = 'reverse_proxy' | 'cloudform';

export interface HttpsSettings {
	provider: HttpsProvider;
	/** With `cloudform`: the host name whose DNS points at this PC's public address. */
	domain: string;
	/** Optional contact address for the certificate authority. */
	email: string;
	port: number;
	/** ACME directory; Let's Encrypt when empty. */
	acme_directory: string | null;
}

/** `POST /api/v1/admin/self-check`. */
export interface SelfCheckResult {
	at: number;
	checked: number;
	edited: number;
	missing: number;
	damaged: string[];
}

// ---- Updates --------------------------------------------------------------

export interface ReleaseManifest {
	version: string;
	released_at: number;
	notes: string;
	assets: ReleaseAsset[];
	android: AndroidBuild | null;
}

export interface ReleaseAsset {
	name: string;
	kind: string;
	size: number;
	blake3: string;
}

export interface AndroidBuild {
	version_code: number;
	version_name: string;
	min_sdk: number;
}

export type UpdateState = 'idle' | 'checking' | 'downloading' | 'ready' | 'installing' | 'failed';

export interface ReleaseInfo {
	version: string;
	notes: string;
	released_at: number;
}

export interface UpdateStatus {
	current: string;
	state: UpdateState;
	latest: ReleaseInfo | null;
	last_check: number | null;
	last_error: string | null;
	/** True when running under the supervisor, which can swap versions and roll back. */
	supervised: boolean;
	history: UpdateEvent[];
	/** A GitHub token for a private release repository is stored. */
	token_set: boolean;
	/** When that token expires, as GitHub reported on the last check. */
	token_expires_at: number | null;
}

export interface UpdateEvent {
	at: number;
	from: string;
	to: string;
	/** "installed", "rolled_back", "failed". */
	outcome: string;
	detail: string;
}

export interface AppRelease {
	version_code: number;
	version_name: string;
	size: number;
	blake3: string;
	url: string;
	notes: string;
}

// ---- Audit ----------------------------------------------------------------

export interface AuditEntry {
	id: number;
	at: number;
	user: string | null;
	ip: string;
	action: string;
	detail: string;
}
