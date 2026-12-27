// The one place that talks to the CloudForm server. Every call sends the session cookie;
// every mutating call also sends the `X-Cloudform: 1` CSRF header.
import { redirect } from '@sveltejs/kit';
import { navigating } from '$app/state';
import { net } from '#lib/state.svelte.ts';
import { MAX_CHUNK, VERSION_HEADER } from '#lib/types.ts';
import type * as T from '#lib/types.ts';

export class ApiError extends Error {
	constructor(
		public status: number,
		/** Stable machine code from cf-proto `codes`, or `offline`. */
		public error: string,
		message: string,
		public detail?: unknown
	) {
		super(message);
		this.name = 'ApiError';
	}
}

const BASE = '/api/v1';
const enc = encodeURIComponent;
type Query = Record<string, string | number | boolean | null | undefined>;
type Opts = { query?: Query; noRedirect?: boolean; signal?: AbortSignal };

const fallback: Record<number, string> = {
	400: "That didn't work. Check what you entered and try again.",
	401: 'Please sign in again.',
	403: "Your account doesn't have access to this.",
	404: "This doesn't exist anymore. It may have been moved or deleted.",
	409: 'This changed while you were working. Reload and try again.',
	413: 'That is too big for the server to accept.',
	422: "The server couldn't use that. Try again.",
	429: 'Too many attempts. Wait a minute, then try again.',
	503: "CloudForm can't reach that drive right now. Check that it's plugged in.",
	507: "The drive is almost full, so CloudForm stopped writing to it. Free up some space."
};

function offline() {
	net.offline = true;
	return new ApiError(0, 'offline', "Can't reach CloudForm. Check your connection, then try again.");
}

function noteVersion(v: string | null) {
	if (!v) return;
	if (!net.version) net.version = v;
	else if (v !== net.version) net.stale = true;
}

function toError(status: number, body: Partial<T.ApiErrorBody> | null) {
	const message =
		body?.message ||
		fallback[status] ||
		(status >= 500
			? 'CloudForm hit a problem. Try again in a moment; if it keeps happening, open Settings → Health.'
			: 'Something went wrong. Try again.');
	return new ApiError(status, body?.error || (status >= 500 ? 'internal' : 'bad_request'), message, body?.detail);
}

/** Login URL that brings the user back to where they were going. */
export function loginHref(url?: { pathname: string; search: string }) {
	const u = url ?? navigating.to?.url ?? new URL(location.href);
	const next = u.pathname + u.search;
	return next.startsWith('/login') || next === '/' ? '/login' : `/login?next=${enc(next)}`;
}

function withQuery(path: string, query?: Query) {
	if (!query) return path;
	const q = new URLSearchParams();
	for (const [k, v] of Object.entries(query)) if (v !== undefined && v !== null && v !== '') q.set(k, String(v));
	const s = q.toString();
	return s ? `${path}?${s}` : path;
}

async function call<R>(method: string, path: string, body?: unknown, opts: Opts = {}): Promise<R> {
	const headers: Record<string, string> = { Accept: 'application/json' };
	if (method !== 'GET') headers['X-Cloudform'] = '1';
	if (body !== undefined) headers['Content-Type'] = 'application/json';
	let res: Response;
	try {
		res = await fetch(BASE + withQuery(path, opts.query), {
			method,
			headers,
			body: body === undefined ? undefined : JSON.stringify(body),
			credentials: 'same-origin',
			signal: opts.signal
		});
	} catch (e) {
		if ((e as Error).name === 'AbortError') throw e;
		throw offline();
	}
	net.offline = false;
	noteVersion(res.headers.get(VERSION_HEADER));
	const json = (res.headers.get('content-type') ?? '').includes('json');
	if (res.ok) return (json && res.status !== 204 ? await res.json() : undefined) as R;
	const err = toError(res.status, json ? await res.json().catch(() => null) : null);
	// A lapsed session: SvelteKit follows this in load functions; `report()` follows it elsewhere.
	if (res.status === 401 && !opts.noRedirect && !path.startsWith('/auth/')) redirect(307, loginHref());
	// Signed in, but the account still needs its authenticator app: that comes first.
	if (res.status === 403 && err.error === 'mfa_setup_required' && !opts.noRedirect && !path.startsWith('/auth/')) redirect(307, '/two-step');
	throw err;
}

const get = <R>(path: string, query?: Query, opts?: Opts) => call<R>('GET', path, undefined, { ...opts, query });
const post = <R = void>(path: string, body?: unknown) => call<R>('POST', path, body);
const put = <R = void>(path: string, body?: unknown) => call<R>('PUT', path, body);
const patch = <R>(path: string, body: unknown) => call<R>('PATCH', path, body);
const del = <R = void>(path: string, body?: unknown) => call<R>('DELETE', path, body);

export const api = {
	// Server
	info: () => get<T.ServerInfo>('/info', undefined, { noRedirect: true }),
	me: (opts?: Opts) => get<T.Me>('/me', undefined, opts),
	alerts: () => get<T.Alert[]>('/alerts'),
	dismissAlert: (id: number) => post(`/alerts/${id}/dismiss`),

	// First-run setup
	setup: (b: T.SetupRequest) => post<T.Me>('/setup', b),
	browse: (path: string) => get<T.BrowseResponse>('/admin/fs/browse', { path }),

	// Sign-in and account
	login: (b: T.LoginRequest) => post<T.LoginResponse>('/auth/login', b),
	mfa: (b: T.MfaRequest) => post<T.LoginResponse>('/auth/mfa', b),
	passkeyLoginOptions: (b: T.PasskeyOptionsRequest) => post<T.WebAuthnOptions>('/auth/passkey/options', b),
	logout: () => post('/auth/logout'),
	setupLinkInfo: (token: string) => get<T.SetupLinkInfo>(`/auth/setup-link/${encodeURIComponent(token)}`, undefined, { noRedirect: true }),
	setupLinkSignIn: (token: string, password: string) => post<T.LoginResponse>('/auth/setup-link', { token, password }),
	changePassword: (b: T.PasswordChange) => post('/account/password', b),
	patchAccount: (b: T.AccountPatch) => patch<T.UserInfo>('/account', b),
	/** `password` is needed only to move an account that already has one to a new app. */
	totpBegin: (b: { password?: string } = {}) => post<T.TotpBegin>('/account/totp/begin', b),
	totpConfirm: (b: T.CodeRequest) => post<T.RecoveryCodes>('/account/totp/confirm', b),
	newRecoveryCodes: (b: T.PasswordConfirm) => post<T.RecoveryCodes>('/account/recovery-codes', b),
	sessions: () => get<T.SessionInfo[]>('/account/sessions'),
	revokeSession: (id: string) => del(`/account/sessions/${enc(id)}`),
	passkeys: () => get<T.PasskeyInfo[]>('/account/passkeys'),
	passkeyOptions: () => post<T.WebAuthnOptions>('/account/passkeys/options'),
	passkeyFinish: (b: T.PasskeyRegister) => post<T.PasskeyInfo>('/account/passkeys/finish', b),
	deletePasskey: (id: number) => del(`/account/passkeys/${id}`),

	// Libraries and admin
	libraries: () => get<T.LibraryInfo[]>('/libraries'),
	/** Every library, for Settings (admins only; includes groups they aren't in). */
	allLibraries: () => get<T.LibraryInfo[]>('/admin/libraries'),
	addLibrary: (b: T.NewLibrary) => post<T.LibraryInfo>('/admin/libraries', b),
	patchLibrary: (id: number, b: T.LibraryPatch) => patch<T.LibraryInfo>(`/admin/libraries/${id}`, b),
	removeLibrary: (id: number) => del(`/admin/libraries/${id}`),
	rescanLibrary: (id: number) => post(`/admin/libraries/${id}/rescan`),
	musicAdmin: () => get<T.MusicAdmin>('/admin/music'),
	setMusicAccounts: (id: number, account_ids: number[]) => put(`/admin/music/libraries/${id}/accounts`, { account_ids }),
	users: () => get<T.AdminUser[]>('/admin/users'),
	addUser: (b: T.NewUser) => post<T.AdminUser>('/admin/users', b),
	patchUser: (id: number, b: T.UserPatch) => patch<T.AdminUser>(`/admin/users/${id}`, b),
	deleteUser: (id: number) => del(`/admin/users/${id}`),
	makeSetupLink: (id: number) => post<T.SetupLink>(`/admin/users/${id}/setup-link`),
	groups: () => get<T.Group[]>('/admin/groups'),
	addGroup: (b: T.GroupPatch) => post<T.Group>('/admin/groups', b),
	patchGroup: (id: number, b: T.GroupPatch) => patch<T.Group>(`/admin/groups/${id}`, b),
	deleteGroup: (id: number) => del(`/admin/groups/${id}`),
	encryptGroup: (id: number) => post<T.RecoveryCode>(`/admin/groups/${id}/encrypt`),
	decryptGroup: (id: number) => post(`/admin/groups/${id}/decrypt`),
	newRecoveryCode: (id: number) => post<T.RecoveryCode>(`/admin/groups/${id}/recovery-code`),
	unlockGroup: (id: number, b: T.RecoverRequest) => post(`/admin/groups/${id}/unlock`, b),
	settings: () => get<T.Settings>('/admin/settings'),
	saveSettings: (b: T.Settings) => put<T.Settings>('/admin/settings', b),
	health: () => get<T.HealthReport>('/admin/health'),
	cacheUsage: () => get<T.CacheUsage>('/admin/storage'),
	restart: () => post('/admin/restart'),
	updates: () => get<T.UpdateStatus>('/admin/updates'),
	checkUpdates: () => post<T.UpdateStatus>('/admin/updates/check'),
	installUpdate: () => post<T.UpdateStatus>('/admin/updates/install'),
	setUpdateToken: (token: string) => put<T.UpdateStatus>('/admin/updates/token', { token }),
	selfCheck: () => post<T.SelfCheckResult>('/admin/self-check'),
	audit: (limit: number) => get<T.AuditEntry[]>('/admin/audit', { limit }),

	// Devices
	pairCode: (app?: 'trueform') => post<T.PairCode>(app ? `/devices/pair-code?app=${app}` : '/devices/pair-code'),
	/** An admin's code that pairs a phone as another account (say, one just added). */
	pairCodeFor: (userId: number) => post<T.PairCode>(`/admin/users/${userId}/pair-code`),
	devices: () => get<T.DeviceInfo[]>('/devices'),
	patchDevice: (id: number, b: T.DevicePatch) => patch<T.DeviceInfo>(`/devices/${id}`, b),
	revokeDevice: (id: number) => del(`/devices/${id}`),

	// Library
	buckets: (q: { device?: number | null; kind?: T.MediaKind | null }) => get<T.Buckets>('/timeline/buckets', q),
	bucket: (key: string, q: { device?: number | null; kind?: T.MediaKind | null }) =>
		get<T.ItemList>(`/timeline/bucket/${enc(key)}`, q),
	folders: (library_id?: number, dir?: string) => get<T.FolderListing>('/folders', { library_id, dir }),
	item: (uid: string) => get<T.ItemDetail>(`/items/${enc(uid)}`),
	search: (q: { q?: string; from?: number; to?: number; kind?: string; limit?: number }) =>
		get<T.SearchResults>('/search', q),
	favorites: () => get<T.ItemList>('/favorites'),
	favorite: (uid: string, on: boolean) => (on ? put : del)(`/favorites/${enc(uid)}`),
	zip: (b: T.ZipRequest) => post<T.ZipTicket>('/media/zip', b),
	/** Turns a photo or video `degrees` clockwise on the PC; the item as it is now. `op` is new per turn. */
	rotate: (uid: string, degrees: number, op: string) => post<T.ItemSummary>(`/items/${enc(uid)}/rotate`, { degrees, op }),

	// Albums
	albums: () => get<T.AlbumSummary[]>('/albums'),
	createAlbum: (b: T.AlbumCreate) => post<T.AlbumSummary>('/albums', b),
	album: (id: string) => get<T.AlbumDetail>(`/albums/${enc(id)}`),
	patchAlbum: (id: string, b: T.AlbumPatch) => patch<T.AlbumSummary>(`/albums/${enc(id)}`, b),
	albumItems: (id: string, b: T.AlbumItemsChange) => post<T.AlbumSummary>(`/albums/${enc(id)}/items`, b),
	convertAlbum: (id: string, b: T.AlbumConvert) => post<T.AlbumSummary>(`/albums/${enc(id)}/convert`, b),
	importImmich: (b: T.ImmichImport) => post<T.ImmichImportResult>('/admin/import/immich', b),
	deleteAlbum: (id: string) => del(`/albums/${enc(id)}`),
	linkFolder: (b: T.FolderLink) => post<T.AlbumSummary>('/albums/folders', b),

	// Files
	files: (library_id: number, path: string) => get<T.FileListing>('/files', { library_id, path }),
	mkdir: (b: T.MkdirRequest) => post('/files/mkdir', b),
	rename: (b: T.RenameRequest) => post('/files/rename', b),
	move: (b: T.MoveRequest) => post('/files/move', b),
	deleteFiles: (b: T.DeleteRequest) => post<T.DeleteResult>('/files/delete', b),
	trash: () => get<T.TrashEntry[]>('/trash'),
	restore: (id: number) => post(`/trash/${id}/restore`),
	purge: (id: number) => del(`/trash/${id}`),

	// Share links
	shares: () => get<T.ShareInfo[]>('/shares'),
	createShare: (b: T.ShareCreate) => post<T.ShareInfo>('/shares', b),
	patchShare: (id: number, b: T.SharePatch) => patch<T.ShareInfo>(`/shares/${id}`, b),
	revokeShare: (id: number) => del(`/shares/${id}`),
	shareUploads: (id: number) => get<T.ShareUpload[]>(`/shares/${id}/uploads`),

	appLatest: () => get<T.AppRelease>('/app/latest')
};

// ---- Media and download URLs (plain GETs: <img>, <video> and <a> carry the cookie) ----

export const thumbUrl = (uid: string, v: number | null | undefined) => `${BASE}/media/${enc(uid)}/thumb?v=${v ?? 0}`;
/** `v` (the item's thumbnail version, or the file's time) only keeps browser caches honest: a
 * turned photo gets a new one. */
export const previewUrl = (uid: string, size: number, v?: number | null) =>
	`${BASE}/media/${enc(uid)}/preview?size=${size}${v ? `&v=${v}` : ''}`;
export const originalUrl = (uid: string, download = false, v?: number | null) =>
	withQuery(`${BASE}/media/${enc(uid)}/original`, { download: download ? 1 : undefined, v: v || undefined });
/** Picked photos as one zip (`api.zip` gives the ticket). */
export const mediaZipUrl = (ticket: string) => `${BASE}/media/zip/${enc(ticket)}`;
export const fileUrl = (library_id: number, path: string) => `${BASE}/files/download?library_id=${library_id}&path=${enc(path)}`;
/** Shown in the tab when that's safe (pictures, video, audio, PDF, text); anything else downloads. */
export const fileOpenUrl = (library_id: number, path: string) => `${fileUrl(library_id, path)}&inline=1`;
/** A picture of any photo or video in a library, made on first request. `v` changes when the file does. */
export const fileThumbUrl = (library_id: number, path: string, v: number, size = 360) =>
	`${BASE}/files/thumb?library_id=${library_id}&path=${enc(path)}&size=${size}&v=${v}`;
/** A folder, or the named things in it, as one zip. */
export const zipUrl = (library_id: number, path: string, names: string[] = []) =>
	`${BASE}/files/zip?library_id=${library_id}&path=${enc(path)}${names.length ? `&names=${enc(names.join('\n'))}` : ''}`;
export const diagnosticsUrl = `${BASE}/admin/diagnostics`;

/** Preview size that covers this screen: 1080, 1600, 2160 or 4096 px on the long edge. */
export function previewSize() {
	const px = Math.max(screen.width, screen.height) * (devicePixelRatio || 1);
	return [1080, 1600, 2160].find((s) => s >= px) ?? 4096;
}

// ---- Chunked browser uploads (Files view) -----------------------------------

function putChunk(path: string, blob: Blob, onProgress: (sent: number) => void, signal?: AbortSignal) {
	return new Promise<T.UploadState>((resolve, reject) => {
		const x = new XMLHttpRequest();
		x.open('PUT', BASE + path);
		x.setRequestHeader('X-Cloudform', '1');
		x.setRequestHeader('Content-Type', 'application/octet-stream');
		x.upload.onprogress = (e) => onProgress(e.loaded);
		x.onload = () => {
			noteVersion(x.getResponseHeader(VERSION_HEADER));
			let body = null;
			try {
				body = JSON.parse(x.responseText);
			} catch {
				/* not JSON */
			}
			if (x.status >= 200 && x.status < 300) resolve(body);
			else reject(toError(x.status, body));
		};
		x.onerror = () => reject(offline());
		x.onabort = () => reject(new DOMException('Upload cancelled', 'AbortError'));
		signal?.addEventListener('abort', () => x.abort());
		x.send(blob);
	});
}

/** Asks again when the connection is lost, for about two minutes, a little later each time. */
async function persist<R>(ask: () => Promise<R>, signal?: AbortSignal, onLost?: () => void): Promise<R> {
	for (let lost = 1; ; lost++) {
		try {
			return await ask();
		} catch (e) {
			if ((e as ApiError).error !== 'offline' || lost > 8) throw e;
		}
		onLost?.();
		await new Promise<void>((resolve, reject) => {
			const stop = () => {
				clearTimeout(timer);
				reject(new DOMException('Upload cancelled', 'AbortError'));
			};
			const timer = setTimeout(
				() => {
					signal?.removeEventListener('abort', stop);
					resolve();
				},
				Math.min(30_000, 1000 * 2 ** (lost - 1))
			);
			signal?.addEventListener('abort', stop, { once: true });
		});
	}
}

// How much of a file goes in one piece. A piece counts once all of it has arrived: on a connection
// that keeps dropping, big ones may never get through; on a good one, small ones waste time.
const SMALLEST_PIECE = 256 * 1024;
let piece = 2 * 1024 * 1024;

/** Uploads one file piece by piece, going on from what the server has after a mismatch or a lost connection. */
export async function uploadFile(
	library_id: number,
	dir: string,
	file: File,
	onProgress: (bytes: number) => void,
	signal?: AbortSignal
) {
	const start = await post<T.UploadState>('/files/uploads', {
		library_id,
		dir,
		name: file.name,
		size: file.size,
		// The copy on the PC keeps the file's own date.
		modified_at: file.lastModified || undefined
	} satisfies T.FileUploadStart);
	const id = enc(start.upload_id);
	const biggest = Math.min(start.chunk_size || MAX_CHUNK, MAX_CHUNK);
	const smaller = () => (piece = Math.max(SMALLEST_PIECE, piece / 2));
	let offset = start.offset;
	while (offset < file.size) {
		signal?.throwIfAborted();
		const at = offset;
		let began = 0;
		const send = () => {
			began = performance.now();
			const part = file.slice(at, at + Math.min(piece, biggest));
			return putChunk(`/files/uploads/${id}?offset=${at}`, part, (n) => onProgress(at + n), signal);
		};
		try {
			const st = await persist(send, signal, () => {
				smaller();
				onProgress(at);
			});
			offset = st.offset;
			const took = performance.now() - began;
			if (took < 2000) piece = Math.min(biggest, piece * 2);
			else if (took > 15_000) smaller();
		} catch (e) {
			const resume = (e as ApiError).detail as { offset?: number } | undefined;
			const ok = (e as ApiError).error === 'offset_mismatch' && typeof resume?.offset === 'number';
			if (ok && resume.offset !== at) offset = resume.offset!;
			else throw e;
		}
	}
	onProgress(file.size);
	return persist(() => post<T.FileUploadDone>(`/files/uploads/${id}/commit`), signal);
}
