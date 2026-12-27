// Mock CloudForm API for working on the web app without the Rust server.
//   npm run mock            (listens on 127.0.0.1:8420, like the real server; `npm run dev` proxies to it)
// Env: MOCK_ITEMS=6000      number of photos and videos to fake
//      MOCK_SETUP=1         start in first-run setup (no accounts yet)
//      MOCK_MFA=1           sign-in asks for a second factor
//      MOCK_AWAY=1          act as if outside the home network (admin pages refuse, MFA required)
//      MOCK_LATENCY=120     added delay per API call, in ms
// Mock accounts (test values for this mock only): "admin" and "family", password "mock-password".
// Mock second factors: authenticator code 000000, recovery code ABCD-EFGH, any passkey.
// Shapes follow crates/cf-proto/src/lib.rs. Everything lives in memory; restart to reset.
import http from 'node:http';
import { randomBytes } from 'node:crypto';
import { rgbaToThumbHash } from 'thumbhash';

const PORT = 8420;
const N = Number(process.env.MOCK_ITEMS ?? 6000);
const LATENCY = Number(process.env.MOCK_LATENCY ?? 120);
const AWAY = process.env.MOCK_AWAY === '1';
const MFA = process.env.MOCK_MFA === '1';
const PASSWORD = 'mock-password';
let VERSION = '0.1.0';
const DAY = 86_400_000;
const now = Date.now();

// ---- Deterministic randomness ---------------------------------------------------
let seed = 7;
const rnd = () => {
	seed = (seed + 0x6d2b79f5) | 0;
	let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
	t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
	return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const pick = (a) => a[Math.floor(rnd() * a.length)];
const token = (n = 16) => randomBytes(n).toString('hex');
const b64url = (buf) => Buffer.from(buf).toString('base64url');

// ---- Placeholder art: 64 gradient "photos" with matching thumbhashes --------------
function hsl(h, s, l) {
	s /= 100;
	l /= 100;
	const k = (n) => (n + h / 30) % 12;
	const a = s * Math.min(l, 1 - l);
	const f = (n) => l - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)));
	return [f(0), f(8), f(4)].map((v) => Math.round(v * 255));
}
const hex = (c) => '#' + c.map((v) => v.toString(16).padStart(2, '0')).join('');
const palette = Array.from({ length: 64 }, (_, i) => {
	const h = (i * 47) % 360;
	const a = hsl(h, 55, 52 + (i % 3) * 6);
	const b = hsl((h + 40 + (i % 5) * 22) % 360, 60, 22 + (i % 4) * 5);
	const sun = hsl((h + 180) % 360, 90, 80);
	const angle = (i * 37) % 180;
	// Render 32x32 the same way the SVG draws it, then encode the thumbhash.
	const S = 32;
	const rgba = new Uint8Array(S * S * 4);
	const rad = (angle * Math.PI) / 180;
	for (let y = 0; y < S; y++)
		for (let x = 0; x < S; x++) {
			const u = x / S;
			const v = y / S;
			const t = Math.min(1, Math.max(0, (u - 0.5) * Math.cos(rad) + (v - 0.5) * Math.sin(rad) + 0.5));
			let px = a.map((c, k) => c + (b[k] - c) * t);
			const d = Math.hypot(u - 0.7, v - 0.3) / 0.35;
			if (d < 1) px = px.map((c, k) => c + (sun[k] - c) * 0.9 * (1 - d));
			if (v > 0.72 + 0.06 * Math.sin(u * 6 + i)) px = px.map((c) => c * 0.75);
			rgba.set([...px.map(Math.round), 255], (y * S + x) * 4);
		}
	return { a: hex(a), b: hex(b), sun: hex(sun), angle, hash: Buffer.from(rgbaToThumbHash(S, S, rgba)).toString('base64') };
});

const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
function art(p, w, h, label, video) {
	const s = Math.min(w, h);
	return `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">
<defs><linearGradient id="g" gradientTransform="rotate(${p.angle} .5 .5)"><stop offset="0" stop-color="${p.a}"/><stop offset="1" stop-color="${p.b}"/></linearGradient>
<radialGradient id="s"><stop offset="0" stop-color="${p.sun}" stop-opacity=".9"/><stop offset="1" stop-color="${p.sun}" stop-opacity="0"/></radialGradient></defs>
<rect width="${w}" height="${h}" fill="url(#g)"/><circle cx="${w * 0.7}" cy="${h * 0.3}" r="${s * 0.35}" fill="url(#s)"/>
<path d="M0 ${h * 0.76} Q ${w * 0.3} ${h * 0.62} ${w * 0.55} ${h * 0.74} T ${w} ${h * 0.7} V ${h} H 0 Z" fill="#000" fill-opacity=".25"/>
${video ? `<circle cx="${w / 2}" cy="${h / 2}" r="${s * 0.12}" fill="#000" fill-opacity=".35"/><path d="M${w / 2 - s * 0.04} ${h / 2 - s * 0.06} l${s * 0.1} ${s * 0.06} l${-s * 0.1} ${s * 0.06}z" fill="#fff"/>` : ''}
${label ? `<text x="${w / 2}" y="${h * 0.93}" font-family="system-ui,sans-serif" font-size="${Math.round(s / 24)}" fill="#fff" fill-opacity=".85" text-anchor="middle">${esc(label)}</text>` : ''}
</svg>`;
}

// ---- Library ---------------------------------------------------------------------
const libraries = [
	{ id: 1, name: 'Family photos', path: 'D:\\Media', writable: true, online: true, free_bytes: 812e9, total_bytes: 2000e9 },
	{ id: 2, name: 'Old scans', path: 'E:\\Archive\\Scans', writable: false, online: true, free_bytes: 95e9, total_bytes: 1000e9 },
	{ id: 3, name: 'External drive', path: 'F:\\Backup', writable: true, online: false, free_bytes: null, total_bytes: null }
];
const users = [
	{ id: 1, username: 'admin', display_name: 'Admin', password: PASSWORD, is_admin: true, has_totp: MFA, passkeys: 1, recovery_codes_left: 8, library_ids: [1, 2, 3], disabled: false, created_at: now - 400 * DAY },
	{ id: 2, username: 'family', display_name: 'Family', password: PASSWORD, is_admin: false, has_totp: false, passkeys: 0, recovery_codes_left: 0, library_ids: [1], disabled: false, created_at: now - 300 * DAY }
];
if (process.env.MOCK_SETUP === '1') users.length = 0;
const devices = [
	{ id: 1, name: 'Phone A', platform: 'android', owner: 'admin', owner_id: 1, app_version: '0.1.0', app_version_code: 10, created_at: now - 380 * DAY, last_seen_at: now - 4 * 60e3, last_backup_at: now - 25 * 60e3, backed_up_count: 0, revoked: false, dest_library_id: 1, dest_template: '{year}' },
	{ id: 2, name: 'Phone B', platform: 'android', owner: 'family', owner_id: 2, app_version: '0.1.0', app_version_code: 10, created_at: now - 290 * DAY, last_seen_at: now - 2 * 3600e3, last_backup_at: now - 3 * 3600e3, backed_up_count: 0, revoked: false, dest_library_id: 1, dest_template: '{year}' },
	{ id: 3, name: 'Old tablet', platform: 'android', owner: 'family', owner_id: 2, app_version: '0.0.9', app_version_code: 9, created_at: now - 700 * DAY, last_seen_at: now - 5 * DAY, last_backup_at: now - 6 * DAY, backed_up_count: 0, revoked: false, dest_library_id: 1, dest_template: '{year}/{device}' }
];

const items = new Map(); // uid -> item (+ private _p palette index)
const extras = [
	{ lib: 1, path: 'Documents/Recipes.pdf', size: 482_113, mtime: now - 40 * DAY },
	{ lib: 1, path: 'Documents/Taxes/2025 return.pdf', size: 1_204_551, mtime: now - 200 * DAY },
	{ lib: 1, path: 'Documents/Notes.txt', size: 2_311, mtime: now - 3 * DAY },
	{ lib: 1, path: 'README.txt', size: 812, mtime: now - 500 * DAY },
	{ lib: 2, path: 'Scans/index.csv', size: 31_002, mtime: now - 900 * DAY }
];
const dirs = new Set(['1:Documents', '1:Documents/Taxes', '1:Empty folder']);
const events = ['Beach trip', 'Birthday', 'Hiking', 'Snow day', 'Garden', 'Road trip', 'Concert', 'Picnic', 'Museum', 'Lake weekend'];
const pad = (n, w = 2) => String(n).padStart(w, '0');
const sizes = [[4032, 3024], [3024, 4032], [4000, 2250], [2250, 4000], [3000, 3000], [1920, 1080]];

function makeItem(i, lib, path, taken, extra = {}) {
	const kind = /\.(mp4|mov)$/i.test(path) ? 'video' : 'image';
	const [width, height] = kind === 'video' ? pick([[1920, 1080], [1080, 1920]]) : pick(sizes);
	const it = {
		uid: 'u' + i.toString(36).padStart(5, '0'),
		library_id: lib,
		path,
		kind,
		taken_at: Math.round(taken),
		tz: lib === 2 ? null : 60,
		width,
		height,
		size: kind === 'video' ? Math.round(10e6 + rnd() * 300e6) : Math.round(1.2e6 + rnd() * 5e6),
		duration_ms: kind === 'video' ? Math.round(3000 + rnd() * 120_000) : null,
		thumbhash: null,
		thumb_v: 1,
		mime: kind === 'video' ? 'video/mp4' : /\.heic$/i.test(path) ? 'image/heic' : 'image/jpeg',
		origin_device: lib === 2 ? null : pick([1, 1, 2, 3, null]),
		favorite: rnd() < 0.03,
		_p: Math.floor(rnd() * palette.length),
		_geo: rnd() < 0.4 ? [48.85 + (rnd() - 0.5) * 2, 2.35 + (rnd() - 0.5) * 3] : null,
		...extra
	};
	it.thumbhash = palette[it._p].hash;
	items.set(it.uid, it);
	return it;
}

{
	let t = now - 3 * 3600e3;
	let event = null;
	let left = 0;
	const main = Math.round(N * 0.94);
	for (let i = 0; i < main; i++) {
		const gap = rnd() < 0.86 ? rnd() * 2.5 * 3600e3 : rnd() * 10 * DAY;
		t -= gap;
		if (left <= 0 && gap > 3 * DAY && rnd() < 0.35) {
			event = pick(events);
			left = 15 + Math.floor(rnd() * 50);
		}
		const d = new Date(t + 3600e3);
		const year = d.getUTCFullYear();
		const stamp = `${year}${pad(d.getUTCMonth() + 1)}${pad(d.getUTCDate())}_${pad(d.getUTCHours())}${pad(d.getUTCMinutes())}${pad(d.getUTCSeconds())}`;
		const video = rnd() < 0.06;
		const name = video ? `VID_${stamp}.mp4` : `IMG_${stamp}.${rnd() < 0.12 ? 'heic' : 'jpg'}`;
		const folder = left-- > 0 && event ? `${year}/${event}` : `${year}`;
		makeItem(i, 1, `${folder}/${name}`, t);
	}
	for (let i = main; i < N; i++) {
		const year = 1990 + Math.floor(rnd() * 16);
		const taken = Date.UTC(year, Math.floor(rnd() * 12), 1 + Math.floor(rnd() * 27), 12);
		makeItem(i, 2, `Scans/${Math.floor(year / 10) * 10}s/scan_${pad(i - main + 1, 4)}.jpg`, taken);
	}
}
let nextUid = N + 1;
for (const d of devices) d.backed_up_count = [...items.values()].filter((it) => it.origin_device === d.id).length;

const pub = ({ _p, _geo, ...it }) => it;
const visible = (u) => [...items.values()].filter((it) => u.library_ids.includes(it.library_id));
const byNewest = (a, b) => b.taken_at - a.taken_at;
const monthKey = (it) => {
	const d = new Date(it.taken_at + (it.tz ?? 0) * 60e3);
	return `${d.getUTCFullYear()}-${pad(d.getUTCMonth() + 1)}`;
};
const dirOf = (p) => (p.includes('/') ? p.slice(0, p.lastIndexOf('/')) : '');
const baseOf = (p) => p.slice(p.lastIndexOf('/') + 1);
const under = (p, dir) => !dir || p === dir || p.startsWith(dir + '/');
const yearOf = (it) => String(new Date(it.taken_at).getUTCFullYear());

// ---- Albums and shares --------------------------------------------------------------
const favs = [...items.values()].filter((it) => it.favorite);
const curated = [
	{ id: 1, name: 'Best of the year', uids: favs.slice(0, 40).map((i) => i.uid), cover: null, owner: 'admin' },
	{ id: 2, name: 'Grandparents', uids: [...items.values()].filter((_, k) => k % 97 === 0).map((i) => i.uid), cover: null, owner: 'family' },
	{ id: 3, name: 'Recipes we liked', uids: [...items.values()].slice(10, 22).map((i) => i.uid), cover: null, owner: 'admin' }
];
let nextAlbum = 4;
const shares = [];
let nextShare = 1;
const settings = {
	server_name: 'CloudForm',
	public_url: null,
	home_networks: ['127.0.0.0/8', '10.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16', '100.64.0.0/10', '169.254.0.0/16', '::1/128', 'fc00::/7', 'fe80::/10'],
	trusted_proxies: [],
	thumbs: { grid_px: 360, format: 'webp', quality: 75, preview_cap_gb: 20 },
	backup: { free_space_floor_gb: 20, default_template: '{year}', default_library_id: 1 },
	trash_retention_days: 30,
	snapshots: { dir: null, keep: 14, hour: 2 },
	updates: { auto_install: true, quiet_hour: 3, beta: false, github_repo: 'owner/cloudform', feed_url: null },
	keep_awake: true,
	rescan_hour: 4,
	albums_move_by_default: false
};
const origin = () => settings.public_url || `http://127.0.0.1:${PORT}`;

function albumSummary(a, u) {
	if (a.kind === 'folder') return a;
	const its = a.uids.map((id) => items.get(id)).filter(Boolean);
	const times = its.map((i) => i.taken_at);
	const cover = (a.cover && items.get(a.cover)) || its[0];
	return {
		id: `c${a.id}`,
		kind: 'curated',
		name: a.name,
		count: its.length,
		cover: cover?.uid ?? null,
		cover_thumb_v: cover ? 1 : null,
		start: times.length ? Math.min(...times) : null,
		end: times.length ? Math.max(...times) : null,
		library_id: null,
		dir: null,
		owner: a.owner,
		editable: u.is_admin || a.owner === u.username || !!users.find((x) => x.username === a.owner)?.share_albums_edit,
		removable: u.is_admin || a.owner === u.username
	};
}

/** Folder albums: subfolders of year folders, named "Folder 2026" (no doubled year). */
function folderAlbums(u) {
	const groups = new Map();
	for (const it of visible(u)) {
		const m = /^(\d{4})\/([^/]+)\/[^/]+$/.exec(it.path);
		if (!m) continue;
		const key = `f${it.library_id}:${m[1]}/${m[2]}`;
		if (!groups.has(key)) groups.set(key, { lib: it.library_id, year: m[1], name: m[2], items: [] });
		groups.get(key).items.push(it);
	}
	return [...groups].map(([id, g]) => {
		const times = g.items.map((i) => i.taken_at);
		const cover = [...g.items].sort(byNewest)[0];
		return {
			id,
			kind: 'folder',
			name: g.name.includes(g.year) ? g.name : `${g.name} ${g.year}`,
			count: g.items.length,
			cover: cover.uid,
			cover_thumb_v: 1,
			start: Math.min(...times),
			end: Math.max(...times),
			library_id: g.lib,
			dir: `${g.year}/${g.name}`,
			owner: null,
			editable: !!libraries.find((l) => l.id === g.lib)?.writable,
			removable: !!libraries.find((l) => l.id === g.lib)?.writable,
			_items: g.items
		};
	});
}
const stripAlbum = ({ _items, ...a }) => a;
const allAlbums = (u) => [...curated.map((a) => albumSummary(a, u)), ...folderAlbums(u).map(stripAlbum)];

function moveInto(its, dir) {
	for (const it of its) if (libraries.find((l) => l.id === it.library_id)?.writable) it.path = `${dir}/${baseOf(it.path)}`;
}
const backToYear = (its) => its.forEach((it) => (it.path = `${yearOf(it)}/${baseOf(it.path)}`));

function shareInfo(s) {
	let its = [];
	if (s.target.type === 'items') its = s.target.uids.map((id) => items.get(id)).filter(Boolean);
	if (s.target.type === 'album') {
		const c = curated.find((a) => `c${a.id}` === s.target.album_id);
		its = c ? c.uids.map((id) => items.get(id)).filter(Boolean) : folderAlbums(users[0]).find((a) => a.id === s.target.album_id)?._items ?? [];
	}
	if (s.target.type === 'folder') its = [...items.values()].filter((it) => it.library_id === s.target.library_id && under(it.path, s.target.dir));
	if (s.target.type === 'file') its = [...items.values()].filter((it) => it.library_id === s.target.library_id && it.path === s.target.path);
	const { password, ...rest } = s;
	return { ...rest, url: `${origin()}/s/${s.token}`, has_password: !!password, count: s.target.type === 'file' ? 1 : its.length, cover: its[0]?.uid ?? null, cover_thumb_v: its[0] ? 1 : null };
}
function addShare(u, b) {
	const s = { id: nextShare++, token: token(16), target: b.target, title: b.title || defaultTitle(b.target), password: b.password || '', expires_at: b.expires_at ?? null, allow_download: b.allow_download ?? true, show_location: b.show_location ?? false, allow_upload: b.allow_upload ?? false, created_at: Date.now(), views: 0, downloads: 0, revoked: false, owner: u.username };
	shares.push(s);
	return s;
}
function defaultTitle(t) {
	if (t.type === 'items') return t.uids.length === 1 ? 'A photo' : `${t.uids.length} photos`;
	if (t.type === 'album') return allAlbums(users[0]).find((a) => a.id === t.album_id)?.name ?? 'Album';
	if (t.type === 'folder') return baseOf(t.dir) || 'Folder';
	return baseOf(t.path);
}
{
	const u = { username: 'admin' };
	const a = addShare(u, { target: { type: 'album', album_id: 'c1' } });
	Object.assign(a, { views: 41, downloads: 3, created_at: now - 20 * DAY });
	const b = addShare(u, { target: { type: 'items', uids: [...items.keys()].slice(5, 17) }, title: 'Picnic photos', password: 'x', expires_at: now + 6 * DAY });
	Object.assign(b, { views: 7, downloads: 1, created_at: now - 2 * DAY });
	const c = addShare(u, { target: { type: 'folder', library_id: 1, dir: String(new Date(now).getUTCFullYear() - 1) }, expires_at: now - DAY });
	Object.assign(c, { views: 112, downloads: 9, created_at: now - 60 * DAY, allow_download: false });
}

// ---- Accounts, sessions, misc state ---------------------------------------------------
const sessions = new Map(); // token -> { id, user, created_at, last_seen_at, ip, user_agent }
const mfaTokens = new Map(); // token -> user
const uploads = new Map();
const trash = [];
let nextTrash = 1;
const passkeys = [{ id: 1, user: 1, name: 'This laptop', created_at: now - 90 * DAY, last_used_at: now - 3 * DAY }];
let nextPasskey = 2;
let alerts = [
	{ id: 1, key: 'library_offline:3', level: 'error', title: 'External drive is not connected', detail: "Drive F: isn't plugged in, so backups to it are paused. Nothing is written anywhere else.", created_at: now - 2 * 3600e3 },
	{ id: 2, key: 'device_silent:3', level: 'warn', title: 'Old tablet has been quiet for 5 days', detail: 'Open CloudForm on it and check that battery saving is not stopping backups.', created_at: now - DAY }
];
const update = { current: VERSION, state: 'idle', latest: null, last_check: now - 9 * 3600e3, last_error: null, supervised: true, history: [{ at: now - 30 * DAY, from: '0.0.9', to: '0.1.0', outcome: 'installed', detail: 'Healthy after 4 seconds.' }, { at: now - 45 * DAY, from: '0.0.8', to: '0.0.9', outcome: 'rolled_back', detail: 'The new version did not report healthy within a minute; switched back to 0.0.8.' }] };
const actions = ['auth.login', 'auth.login_failed', 'share.create', 'share.revoke', 'files.delete', 'files.upload', 'device.pair', 'settings.update', 'album.create', 'user.update'];
const audit = Array.from({ length: 300 }, (_, i) => {
	const action = actions[i % actions.length];
	return { id: 300 - i, at: now - i * 37 * 60e3, user: action === 'auth.login_failed' ? null : i % 3 ? 'admin' : 'family', ip: `192.168.1.${10 + (i % 40)}`, action, detail: action === 'auth.login_failed' ? 'Wrong password for "admin"' : action === 'files.delete' ? 'Moved 3 files to the trash' : '' };
});

const userInfo = (u) => ({
	id: u.id,
	username: u.username,
	display_name: u.display_name,
	is_admin: u.is_admin,
	has_totp: u.has_totp,
	passkeys: passkeys.filter((p) => p.user === u.id).length,
	recovery_codes_left: u.recovery_codes_left,
	share_albums: !!u.share_albums,
	share_albums_edit: !!u.share_albums_edit,
	can_edit_photos: !!u.can_edit_photos
});
const libsFor = (u) => libraries.filter((l) => u.library_ids.includes(l.id)).map((l) => ({ ...l, path: u.is_admin ? l.path : null, item_count: [...items.values()].filter((it) => it.library_id === l.id).length }));
const meFor = (u) => ({ user: userInfo(u), home: !AWAY, libraries: libsFor(u), server_name: settings.server_name, version: VERSION });
const adminUser = (u) => ({ user: userInfo(u), library_ids: u.library_ids, disabled: u.disabled, created_at: u.created_at });

function fakeQr(text) {
	// Looks like a QR code; it is not scannable (the real server renders a real one).
	const n = 29;
	let h = 0;
	for (const ch of text) h = (h * 31 + ch.charCodeAt(0)) | 0;
	const cells = [];
	const finder = (x, y) => cells.push(`<path d="M${x} ${y}h7v7h-7z M${x + 1} ${y + 1}v5h5v-5z M${x + 2} ${y + 2}h3v3h-3z" fill-rule="evenodd"/>`);
	for (let y = 0; y < n; y++)
		for (let x = 0; x < n; x++) {
			if ((x < 8 && y < 8) || (x > n - 9 && y < 8) || (x < 8 && y > n - 9)) continue;
			h = (Math.imul(h, 1103515245) + 12345) | 0;
			if ((h >>> 16) & 1) cells.push(`<rect x="${x}" y="${y}" width="1" height="1"/>`);
		}
	finder(0, 0);
	finder(n - 7, 0);
	finder(0, n - 7);
	return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="-2 -2 ${n + 4} ${n + 4}" shape-rendering="crispEdges"><rect x="-2" y="-2" width="${n + 4}" height="${n + 4}" fill="#fff"/><g fill="#000">${cells.join('')}</g></svg>`;
}

// ---- HTTP helpers -------------------------------------------------------------------
class Fail extends Error {
	constructor(status, error, message, detail) {
		super(message);
		Object.assign(this, { status, error, detail });
	}
}
const fail = (status, error, message, detail) => {
	throw new Fail(status, error, message, detail);
};
function send(res, status, body, type = 'application/json') {
	res.writeHead(status, { 'Content-Type': type, 'X-Cloudform-Version': VERSION, 'Cache-Control': 'no-store' });
	res.end(body === undefined ? undefined : type === 'application/json' ? JSON.stringify(body) : body);
}
function cookies(req) {
	return Object.fromEntries((req.headers.cookie ?? '').split(';').filter(Boolean).map((c) => c.trim().split('=').map(decodeURIComponent)));
}
function startSession(req, res, u) {
	const t = token(24);
	sessions.set(t, { id: token(6), user: u.id, created_at: Date.now(), last_seen_at: Date.now(), ip: req.socket.remoteAddress ?? '', user_agent: req.headers['user-agent'] ?? '' });
	res.setHeader('Set-Cookie', `cf_session=${t}; Path=/; HttpOnly; SameSite=Lax`);
}
const readBody = (req) =>
	new Promise((resolve) => {
		const chunks = [];
		req.on('data', (c) => chunks.push(c));
		req.on('end', () => resolve(Buffer.concat(chunks)));
	});
const need = (u, admin) => {
	if (!u) fail(401, 'unauthorized', 'Please sign in.');
	if (admin && !u.is_admin) fail(403, 'forbidden', 'Only admins can do that.');
	if (admin && AWAY) fail(403, 'home_only', 'Admin pages work only on your home network or over your VPN.');
};
const lib = (u, id, write) => {
	const l = libraries.find((x) => x.id === Number(id));
	if (!l || !u.library_ids.includes(l.id)) fail(404, 'not_found', "That library doesn't exist or isn't shared with you.");
	if (!l.online) fail(503, 'library_offline', `${l.name} is not connected. Plug the drive back in and try again.`);
	if (write && !l.writable) fail(403, 'read_only', `${l.name} is read-only, so CloudForm can't change files there.`);
	return l;
};

// ---- Files view helpers ----------------------------------------------------------------
function entriesAt(libId, dir) {
	const pre = dir ? dir + '/' : '';
	const out = new Map();
	const add = (path, file) => {
		if (!path.startsWith(pre)) return;
		const rest = path.slice(pre.length);
		const slash = rest.indexOf('/');
		if (slash < 0) return out.set(rest, file(rest));
		const name = rest.slice(0, slash);
		const e = out.get(name) ?? { name, is_dir: true, size: 0, modified_at: 0, uid: null, thumb_v: null };
		e.modified_at = Math.max(e.modified_at, file(rest).modified_at);
		out.set(name, e);
	};
	for (const it of items.values()) if (it.library_id === libId) add(it.path, (name) => ({ name, is_dir: false, size: it.size, modified_at: it.taken_at + 60e3, uid: it.uid, thumb_v: 1 }));
	for (const x of extras) if (x.lib === libId) add(x.path, (name) => ({ name, is_dir: false, size: x.size, modified_at: x.mtime, uid: null, thumb_v: null }));
	for (const d of dirs) {
		const [l, p] = [Number(d.slice(0, d.indexOf(':'))), d.slice(d.indexOf(':') + 1)];
		if (l === libId && p.startsWith(pre) && !out.has(p.slice(pre.length).split('/')[0])) out.set(p.slice(pre.length).split('/')[0], { name: p.slice(pre.length).split('/')[0], is_dir: true, size: 0, modified_at: now - 10 * DAY, uid: null, thumb_v: null });
	}
	return [...out.values()];
}
function exists(libId, path) {
	return entriesAt(libId, dirOf(path)).some((e) => e.name === baseOf(path));
}
function freeName(libId, dir, name) {
	if (!exists(libId, dir ? `${dir}/${name}` : name)) return name;
	const dot = name.lastIndexOf('.');
	const [stem, ext] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ''];
	for (let n = 2; ; n++) if (!exists(libId, `${dir ? dir + '/' : ''}${stem} (${n})${ext}`)) return `${stem} (${n})${ext}`;
}
/** Moves or renames a file or folder (and everything under it). */
function relocate(libId, from, to) {
	const swap = (p) => (p === from ? to : p.startsWith(from + '/') ? to + p.slice(from.length) : p);
	for (const it of items.values()) if (it.library_id === libId) it.path = swap(it.path);
	for (const x of extras) if (x.lib === libId) x.path = swap(x.path);
	for (const d of [...dirs]) {
		const [l, p] = d.split(/:(.*)/s);
		if (Number(l) === libId && swap(p) !== p) {
			dirs.delete(d);
			dirs.add(`${l}:${swap(p)}`);
		}
	}
}
function takeOut(libId, path) {
	const hit = (p) => p === path || p.startsWith(path + '/');
	const its = [...items.values()].filter((it) => it.library_id === libId && hit(it.path));
	its.forEach((it) => items.delete(it.uid));
	const xs = extras.filter((x) => x.lib === libId && hit(x.path));
	xs.forEach((x) => extras.splice(extras.indexOf(x), 1));
	const ds = [...dirs].filter((d) => d.startsWith(`${libId}:`) && hit(d.split(/:(.*)/s)[1]));
	ds.forEach((d) => dirs.delete(d));
	const isDir = its.some((i) => i.path !== path) || xs.some((x) => x.path !== path) || ds.length > 0;
	return { its, xs, ds, isDir, size: its.reduce((n, i) => n + i.size, 0) + xs.reduce((n, x) => n + x.size, 0) };
}

// ---- Routes ------------------------------------------------------------------------------
const routes = [];
const on = (method, pattern, fn) => routes.push([method, new RegExp(`^${pattern}$`), fn]);
const A = '/api/v1';

on('GET', '/health', () => ({ status: 'ok', version: VERSION }));
on('GET', `${A}/info`, () => ({ server_id: 'mock-server', name: settings.server_name, version: VERSION, api: 1, needs_setup: users.length === 0, home: !AWAY, min_app_version_code: 9 }));
on('GET', `${A}/me`, ({ u }) => (need(u), meFor(u)));
on('GET', `${A}/alerts`, ({ u }) => (need(u), u.is_admin ? alerts : []));
on('POST', `${A}/alerts/(\\d+)/dismiss`, ({ u, m }) => {
	need(u);
	alerts = alerts.filter((a) => a.id !== Number(m[1]));
});

// First-run setup
on('POST', `${A}/setup`, ({ req, res, body }) => {
	if (users.length) fail(409, 'conflict', 'CloudForm is already set up. Sign in instead.');
	if (AWAY) fail(403, 'home_only', 'Set up CloudForm from a browser on your home network.');
	if (!body.username || !body.password || body.password.length < 8) fail(400, 'bad_request', 'Choose a username and a password of at least 8 characters.');
	if (!body.libraries?.length) fail(400, 'bad_request', 'Add at least one library folder.');
	const u = { id: 1, username: body.username, display_name: body.display_name || body.username, password: body.password, is_admin: true, has_totp: false, passkeys: 0, recovery_codes_left: 0, library_ids: [], disabled: false, created_at: Date.now() };
	if (body.server_name) settings.server_name = body.server_name;
	libraries.length = 0;
	body.libraries.forEach((l, i) => libraries.push({ id: i + 1, name: l.name, path: l.path, writable: l.writable, online: true, free_bytes: 500e9, total_bytes: 1000e9 }));
	u.library_ids = libraries.map((l) => l.id);
	users.push(u);
	startSession(req, res, u);
	return meFor(u);
});
const fsTree = {
	'': [['C:\\', 'C:\\'], ['D:\\', 'D:\\'], ['E:\\', 'E:\\']],
	'C:\\': [['Users', 'C:\\Users'], ['ProgramData', 'C:\\ProgramData']],
	'C:\\Users': [['Public', 'C:\\Users\\Public']],
	'C:\\Users\\Public': [['Pictures', 'C:\\Users\\Public\\Pictures']],
	'D:\\': [['Media', 'D:\\Media'], ['Games', 'D:\\Games']],
	'D:\\Media': [['2024', 'D:\\Media\\2024'], ['2025', 'D:\\Media\\2025'], ['2026', 'D:\\Media\\2026']],
	'E:\\': [['Archive', 'E:\\Archive']],
	'E:\\Archive': [['Scans', 'E:\\Archive\\Scans'], ['Old phone', 'E:\\Archive\\Old phone']]
};
on('GET', `${A}/admin/fs/browse`, ({ u, url }) => {
	if (users.length) need(u, true);
	const path = url.searchParams.get('path') ?? '';
	const parent = path === '' ? null : Object.keys(fsTree).find((k) => fsTree[k].some(([, p]) => p === path)) ?? '';
	return { path, parent, entries: (fsTree[path] ?? []).map(([name, p]) => ({ name, path: p })) };
});

// Sign-in
on('POST', `${A}/auth/login`, ({ req, res, body }) => {
	const u = users.find((x) => x.username === body.username && x.password === body.password && !x.disabled);
	if (!u) fail(401, 'unauthorized', "That username and password don't match.");
	if (AWAY && !u.has_totp && !passkeys.some((p) => p.user === u.id)) fail(403, 'mfa_setup_required', 'Set up two-step sign-in at home first.');
	if (MFA || AWAY) {
		const t = token(12);
		mfaTokens.set(t, u);
		return { status: 'mfa_required', user: null, mfa_token: t, methods: ['totp', 'passkey', 'recovery'], device: null };
	}
	startSession(req, res, u);
	return { status: 'ok', user: userInfo(u), mfa_token: null, methods: [], device: null };
});
on('POST', `${A}/auth/mfa`, ({ req, res, body }) => {
	const u = mfaTokens.get(body.mfa_token);
	if (!u) fail(401, 'expired', 'That sign-in took too long. Start again with your password.');
	const ok = (body.method === 'totp' && body.code === '000000') || (body.method === 'recovery' && body.code?.toUpperCase() === 'ABCD-EFGH') || (body.method === 'passkey' && body.passkey);
	if (!ok) fail(401, 'unauthorized', body.method === 'recovery' ? "That recovery code doesn't work." : "That code doesn't match. Check the time on your phone and try the newest code.");
	mfaTokens.delete(body.mfa_token);
	startSession(req, res, u);
	return { status: 'ok', user: userInfo(u), mfa_token: null, methods: [], device: null };
});
const creationOptions = (u) => ({
	publicKey: {
		challenge: b64url(randomBytes(32)),
		rp: { name: 'CloudForm', id: 'localhost' },
		user: { id: b64url(String(u.id)), name: u.username, displayName: u.display_name },
		pubKeyCredParams: [{ type: 'public-key', alg: -7 }, { type: 'public-key', alg: -257 }],
		timeout: 60000,
		attestation: 'none',
		authenticatorSelection: { residentKey: 'preferred', userVerification: 'preferred' }
	}
});
on('POST', `${A}/auth/passkey/options`, ({ body }) => {
	if (!mfaTokens.has(body.mfa_token)) fail(401, 'expired', 'That sign-in took too long. Start again with your password.');
	return { publicKey: { challenge: b64url(randomBytes(32)), rpId: 'localhost', timeout: 60000, userVerification: 'preferred', allowCredentials: [] } };
});
on('POST', `${A}/auth/logout`, ({ req, res }) => {
	sessions.delete(cookies(req).cf_session);
	res.setHeader('Set-Cookie', 'cf_session=; Path=/; Max-Age=0');
});

// Account
on('PATCH', `${A}/account`, ({ u, body }) => {
	need(u);
	for (const k of ['share_albums', 'share_albums_edit']) if (body[k] != null) u[k] = body[k];
	return userInfo(u);
});
on('POST', `${A}/account/password`, ({ u, body }) => {
	need(u);
	if (body.current !== u.password) fail(400, 'bad_request', "Your current password isn't right.");
	if ((body.new ?? '').length < 8) fail(400, 'bad_request', 'Use at least 8 characters.');
	u.password = body.new;
});
on('POST', `${A}/account/totp/begin`, ({ u }) => {
	need(u);
	const secret = 'JBSWY3DPEHPK3PXP';
	const url = `otpauth://totp/CloudForm:${u.username}?secret=${secret}&issuer=CloudForm`;
	return { secret, otpauth_url: url, qr_svg: fakeQr(url) };
});
const newCodes = () => Array.from({ length: 10 }, () => `${token(2).toUpperCase()}-${token(2).toUpperCase()}`);
on('POST', `${A}/account/totp/confirm`, ({ u, body }) => {
	need(u);
	if (body.code !== '000000') fail(400, 'bad_request', "That code doesn't match. Type the 6 digits your app shows now (the mock accepts 000000).");
	u.has_totp = true;
	u.recovery_codes_left = 10;
	return { codes: newCodes() };
});
on('DELETE', `${A}/account/totp`, ({ u, body }) => {
	need(u);
	if (body.password !== u.password) fail(400, 'bad_request', "That password isn't right.");
	u.has_totp = false;
});
on('POST', `${A}/account/recovery-codes`, ({ u, body }) => {
	need(u);
	if (body.password !== u.password) fail(400, 'bad_request', "That password isn't right.");
	u.recovery_codes_left = 10;
	return { codes: newCodes() };
});
on('GET', `${A}/account/sessions`, ({ u, req }) => {
	need(u);
	const mine = [...sessions].filter(([, s]) => s.user === u.id).map(([t, s]) => ({ id: s.id, created_at: s.created_at, last_seen_at: s.last_seen_at, ip: s.ip, user_agent: s.user_agent, current: t === cookies(req).cf_session }));
	return [...mine, { id: 'old1', created_at: now - 12 * DAY, last_seen_at: now - 2 * DAY, ip: '192.168.1.23', user_agent: 'Mozilla/5.0 (Linux; Android 15) Mobile Safari', current: false }];
});
on('DELETE', `${A}/account/sessions/([^/]+)`, ({ u, m }) => {
	need(u);
	for (const [t, s] of sessions) if (s.id === m[1]) sessions.delete(t);
});
on('GET', `${A}/account/passkeys`, ({ u }) => (need(u), passkeys.filter((p) => p.user === u.id).map(({ user, ...p }) => p)));
on('POST', `${A}/account/passkeys/options`, ({ u }) => (need(u), creationOptions(u)));
on('POST', `${A}/account/passkeys/finish`, ({ u, body }) => {
	need(u);
	if (!body.credential) fail(400, 'bad_request', 'No passkey was sent.');
	const p = { id: nextPasskey++, user: u.id, name: body.name || 'Passkey', created_at: Date.now(), last_used_at: null };
	passkeys.push(p);
	const { user, ...rest } = p;
	return rest;
});
on('DELETE', `${A}/account/passkeys/(\\d+)`, ({ u, m }) => {
	need(u);
	const i = passkeys.findIndex((p) => p.id === Number(m[1]) && p.user === u.id);
	if (i >= 0) passkeys.splice(i, 1);
});

// Libraries and admin
on('GET', `${A}/libraries`, ({ u }) => (need(u), libsFor(u)));
on('POST', `${A}/admin/libraries`, ({ u, body }) => {
	need(u, true);
	if (libraries.some((l) => l.path.toLowerCase() === String(body.path).toLowerCase())) fail(409, 'conflict', 'That folder is already a library.');
	const l = { id: Math.max(0, ...libraries.map((x) => x.id)) + 1, name: body.name, path: body.path, writable: !!body.writable, online: true, free_bytes: 300e9, total_bytes: 1000e9 };
	libraries.push(l);
	users.filter((x) => x.is_admin).forEach((x) => x.library_ids.push(l.id));
	return { ...l, item_count: 0 };
});
on('PATCH', `${A}/admin/libraries/(\\d+)`, ({ u, m, body }) => {
	need(u, true);
	const l = libraries.find((x) => x.id === Number(m[1])) ?? fail(404, 'not_found', 'No such library.');
	if (body.name != null) l.name = body.name;
	if (body.writable != null) l.writable = body.writable;
	return libsFor(u).find((x) => x.id === l.id);
});
on('DELETE', `${A}/admin/libraries/(\\d+)`, ({ u, m }) => {
	need(u, true);
	const id = Number(m[1]);
	libraries.splice(libraries.findIndex((l) => l.id === id), 1);
	for (const it of [...items.values()]) if (it.library_id === id) items.delete(it.uid);
});
on('POST', `${A}/admin/libraries/(\\d+)/rescan`, ({ u, res }) => {
	need(u, true);
	send(res, 202);
	return undefined;
});
on('GET', `${A}/admin/users`, ({ u }) => (need(u, true), users.map(adminUser)));
on('POST', `${A}/admin/users`, ({ u, body }) => {
	need(u, true);
	if (users.some((x) => x.username === body.username)) fail(409, 'conflict', 'That username is taken.');
	if ((body.password ?? '').length < 8) fail(400, 'bad_request', 'Use a password of at least 8 characters.');
	const n = { id: Math.max(...users.map((x) => x.id)) + 1, username: body.username, display_name: body.display_name || body.username, password: body.password, is_admin: !!body.is_admin, has_totp: false, passkeys: 0, recovery_codes_left: 0, library_ids: body.library_ids ?? [], disabled: false, created_at: Date.now() };
	users.push(n);
	return adminUser(n);
});
on('PATCH', `${A}/admin/users/(\\d+)`, ({ u, m, body }) => {
	need(u, true);
	const x = users.find((y) => y.id === Number(m[1])) ?? fail(404, 'not_found', 'No such user.');
	for (const k of ['display_name', 'password', 'is_admin', 'disabled', 'library_ids', 'share_albums', 'share_albums_edit', 'can_edit_photos']) if (body[k] != null) x[k] = body[k];
	if (body.reset_mfa) Object.assign(x, { has_totp: false, recovery_codes_left: 0 });
	return adminUser(x);
});
on('DELETE', `${A}/admin/users/(\\d+)`, ({ u, m }) => {
	need(u, true);
	if (Number(m[1]) === u.id) fail(400, 'bad_request', "You can't delete your own account.");
	users.splice(users.findIndex((x) => x.id === Number(m[1])), 1);
});
on('GET', `${A}/admin/settings`, ({ u }) => (need(u, true), settings));
on('PUT', `${A}/admin/settings`, ({ u, body }) => {
	need(u, true);
	if (body.thumbs && (body.thumbs.grid_px < 160 || body.thumbs.grid_px > 720)) fail(400, 'bad_request', 'Grid thumbnails must be 160 to 720 pixels.');
	Object.assign(settings, body);
	return settings;
});
on('GET', `${A}/admin/health`, ({ u }) => {
	need(u, true);
	const checks = [
		{ id: 'libraries', title: 'Library drives', level: libraries.some((l) => !l.online) ? 'error' : 'ok', detail: libraries.some((l) => !l.online) ? `${libraries.filter((l) => !l.online).map((l) => l.name).join(', ')} is not connected.` : 'All library drives are connected.', fix: libraries.some((l) => !l.online) ? 'Plug the drive back in, or remove the library in Settings → Libraries.' : null },
		{ id: 'disk', title: 'Free space', level: 'warn', detail: 'Old scans has 95 GB free (9%).', fix: 'Free up space on drive E:, or move the library to a bigger drive.' },
		{ id: 'phones', title: 'Phones', level: 'warn', detail: "Old tablet hasn't checked in for 5 days.", fix: 'Open CloudForm on it, and turn off battery saving for the app.' },
		{ id: 'snapshots', title: 'Nightly snapshot', level: 'ok', detail: 'Last snapshot 5 hours ago; 14 kept.', fix: null },
		{ id: 'certificate', title: 'HTTPS certificate', level: 'ok', detail: 'Handled by your reverse proxy.', fix: null },
		{ id: 'proxy', title: 'Reverse proxy', level: 'ok', detail: 'Forwarded addresses come from a trusted proxy.', fix: null },
		{ id: 'updates', title: 'Updates', level: update.state === 'failed' ? 'error' : 'ok', detail: update.state === 'ready' ? `Version ${update.latest?.version} is ready to install.` : 'CloudForm is up to date.', fix: null }
	];
	const overall = checks.some((c) => c.level === 'error') ? 'error' : checks.some((c) => c.level === 'warn') ? 'warn' : 'ok';
	return { overall, checks, generated_at: Date.now() };
});
on('GET', `${A}/admin/updates`, ({ u }) => (need(u, true), { ...update, current: VERSION }));
on('POST', `${A}/admin/updates/check`, ({ u }) => {
	need(u, true);
	update.last_check = Date.now();
	if (VERSION === '0.1.0') Object.assign(update, { state: 'ready', latest: { version: '0.2.0', released_at: Date.now() - 2 * DAY, notes: '- Faster timeline scrolling on big libraries\n- Share links can now expire on a chosen date\n- Fixed: videos from some phones showed the wrong date' } });
	return { ...update, current: VERSION };
});
on('POST', `${A}/admin/updates/install`, ({ u }) => {
	need(u, true);
	if (update.state !== 'ready') fail(409, 'conflict', 'There is no update ready to install. Check for updates first.');
	update.state = 'installing';
	setTimeout(() => {
		update.history.unshift({ at: Date.now(), from: VERSION, to: update.latest.version, outcome: 'installed', detail: 'Healthy after 3 seconds.' });
		VERSION = update.latest.version;
		Object.assign(update, { state: 'idle', current: VERSION });
	}, 4000);
	return { ...update, current: VERSION };
});
on('GET', `${A}/admin/audit`, ({ u, url }) => (need(u, true), audit.slice(0, Number(url.searchParams.get('limit') ?? 100))));
on('GET', `${A}/admin/diagnostics`, ({ u, res }) => {
	need(u, true);
	res.writeHead(200, { 'Content-Type': 'application/zip', 'Content-Disposition': 'attachment; filename="cloudform-diagnostics.zip"', 'X-Cloudform-Version': VERSION });
	res.end(Buffer.from('PK\x05\x06' + '\0'.repeat(18), 'binary')); // an empty zip
});

// Devices
const pairCode = () => {
	const code = token(4).toUpperCase();
	const url = `cloudform://pair?server=${encodeURIComponent(origin())}&code=${code}`;
	const web = `${origin()}/pair/${code}`;
	return { code, expires_at: Date.now() + 5 * 60e3, pair_url: url, web_url: web, server_url: origin(), qr_svg: fakeQr(web), app_url: `${origin()}/app` };
};
on('POST', `${A}/devices/pair-code`, ({ u }) => (need(u), pairCode()));
on('POST', `${A}/admin/users/(\\d+)/pair-code`, ({ u }) => (need(u, true), pairCode()));
on('GET', `${A}/devices`, ({ u }) => (need(u), devices.filter((d) => u.is_admin || d.owner === u.username)));
on('PATCH', `${A}/devices/(\\d+)`, ({ u, m, body }) => {
	need(u);
	const d = devices.find((x) => x.id === Number(m[1])) ?? fail(404, 'not_found', 'No such device.');
	for (const k of ['name', 'dest_library_id', 'dest_template']) if (body[k] != null) d[k] = body[k];
	return d;
});
on('DELETE', `${A}/devices/(\\d+)`, ({ u, m }) => {
	need(u);
	const d = devices.find((x) => x.id === Number(m[1]));
	if (d) d.revoked = true;
});

// Library
const filtered = (u, url) => {
	const device = Number(url.searchParams.get('device')) || null;
	const kind = url.searchParams.get('kind');
	return visible(u).filter((it) => (!device || it.origin_device === device) && (!kind || it.kind === kind));
};
on('GET', `${A}/timeline/buckets`, ({ u, url }) => {
	need(u);
	const counts = new Map();
	for (const it of filtered(u, url)) counts.set(monthKey(it), (counts.get(monthKey(it)) ?? 0) + 1);
	return { buckets: [...counts].sort((a, b) => (a[0] < b[0] ? 1 : -1)).map(([key, count]) => ({ key, count, v: count })) };
});
on('GET', `${A}/timeline/bucket/(\\d{4}-\\d{2})`, ({ u, url, m }) => (need(u), { items: filtered(u, url).filter((it) => monthKey(it) === m[1]).sort(byNewest).map(pub) }));
on('GET', `${A}/folders`, ({ u, url }) => {
	need(u);
	const libId = Number(url.searchParams.get('library_id')) || null;
	const dir = url.searchParams.get('dir') ?? '';
	const summary = (name, d, its, extra = {}) => {
		const newest = [...its].sort(byNewest)[0];
		return { name, dir: d, count: its.length, cover: newest?.uid ?? null, cover_thumb_v: newest ? 1 : null, latest: newest?.taken_at ?? null, ...extra };
	};
	if (!libId) {
		const ls = libraries.filter((l) => u.library_ids.includes(l.id));
		return { library_id: null, dir: '', crumbs: [], dirs: ls.map((l) => summary(l.name, '', [...items.values()].filter((it) => it.library_id === l.id), { library_id: l.id })), items: [] };
	}
	const l = lib(u, libId);
	const its = [...items.values()].filter((it) => it.library_id === l.id && under(it.path, dir));
	const subdirs = entriesAt(l.id, dir).filter((e) => e.is_dir);
	const crumbs = [{ name: l.name, dir: '' }, ...dir.split('/').filter(Boolean).map((name, i, a) => ({ name, dir: a.slice(0, i + 1).join('/') }))];
	return {
		library_id: l.id,
		dir,
		crumbs,
		dirs: subdirs.map((e) => {
			const d = dir ? `${dir}/${e.name}` : e.name;
			return summary(e.name, d, its.filter((it) => under(it.path, d) && it.path !== d));
		}),
		items: its.filter((it) => dirOf(it.path) === dir).sort(byNewest).map(pub)
	};
});
on('GET', `${A}/items/([^/]+)`, ({ u, m }) => {
	need(u);
	const it = items.get(m[1]);
	if (!it || !u.library_ids.includes(it.library_id)) fail(404, 'not_found', "This photo doesn't exist anymore.");
	return {
		item: pub(it),
		name: baseOf(it.path),
		library_name: libraries.find((l) => l.id === it.library_id)?.name ?? '',
		modified_at: it.taken_at + 60e3,
		date_source: it.library_id === 2 ? 'file' : it.kind === 'video' ? 'video' : 'exif',
		camera: it.library_id === 2 ? null : it.origin_device === 3 ? 'Tablet camera' : 'Phone camera',
		lat: it._geo?.[0] ?? null,
		lon: it._geo?.[1] ?? null,
		origin_device_name: devices.find((d) => d.id === it.origin_device)?.name ?? null,
		album_ids: [...curated.filter((a) => a.uids.includes(it.uid)).map((a) => `c${a.id}`), ...folderAlbums(u).filter((a) => a._items.includes(it)).map((a) => a.id)]
	};
});
// Every word, in any order: in the path, or a date the photo was taken on (a month's name needs a year beside it).
const MONTHS = ['january', 'february', 'march', 'april', 'may', 'june', 'july', 'august', 'september', 'october', 'november', 'december'];
const monthNamed = (w) => (w.length >= 3 ? MONTHS.findIndex((m) => m.startsWith(w)) + 1 : 0);
function searchTerms(words) {
	const two = (n) => String(n).padStart(2, '0');
	const named = words.find(monthNamed);
	const year = named && words.find((w) => /^\d{4}$/.test(w));
	const isDate = (w) => /^\d{4}(-\d\d){0,2}$/.test(w);
	return words
		.filter((w) => w !== year)
		.map((w) => {
			if (year && monthNamed(w)) return { words: [w, year], date: `${year}-${two(monthNamed(w))}` };
			const day = year && /^\d\d?$/.test(w) ? `${year}-${two(monthNamed(named))}-${two(w)}` : null;
			return { words: [w], date: isDate(w) ? w : day };
		});
}
on('GET', `${A}/search`, ({ u, url }) => {
	need(u);
	const typed = (url.searchParams.get('q') ?? '').toLowerCase().split(/\s+/);
	const words = typed.map((w) => w.replace(/,+$/, '')).filter(Boolean).slice(0, 10);
	const terms = searchTerms(words);
	const has = (text) => (w) => text.toLowerCase().includes(w);
	const localDay = (it) => new Date(it.taken_at + (it.tz ?? 0) * 60e3).toISOString().slice(0, 10);
	const fits = (it) => terms.every((t) => t.words.every(has(it.path)) || (t.date && `${localDay(it)}-`.startsWith(`${t.date}-`)));
	const from = Number(url.searchParams.get('from')) || -Infinity;
	const to = Number(url.searchParams.get('to')) || Infinity;
	const kind = url.searchParams.get('kind');
	const limit = Number(url.searchParams.get('limit')) || 500;
	const hits = visible(u).filter((it) => fits(it) && it.taken_at >= from && it.taken_at <= to && (!kind || it.kind === kind));
	const dirsHit = new Map();
	if (words.length) for (const it of visible(u)) {
		const d = dirOf(it.path);
		if (words.every(has(d))) dirsHit.set(`${it.library_id}:${d}`, { library_id: it.library_id, dir: d, count: (dirsHit.get(`${it.library_id}:${d}`)?.count ?? 0) + 1 });
	}
	return { items: hits.sort(byNewest).slice(0, limit).map(pub), dirs: [...dirsHit.values()].slice(0, 20) };
});
on('GET', `${A}/favorites`, ({ u }) => (need(u), { items: visible(u).filter((it) => it.favorite).sort(byNewest).map(pub) }));
on('PUT', `${A}/favorites/([^/]+)`, ({ u, m }) => {
	need(u);
	const it = items.get(m[1]) ?? fail(404, 'not_found', "This photo doesn't exist anymore.");
	it.favorite = true;
});
on('DELETE', `${A}/favorites/([^/]+)`, ({ u, m }) => {
	need(u);
	const it = items.get(m[1]);
	if (it) it.favorite = false;
});
// Several photos as one zip: a ticket, then the zip (the mock's is empty).
on('POST', `${A}/media/zip`, ({ u, body }) => {
	need(u);
	if (!body.uids?.some((id) => items.has(id))) fail(404, 'not_found', "Those photos aren't there anymore.");
	return { ticket: token(24) };
});
on('GET', `${A}/media/zip/([^/]+)`, ({ u, res }) => {
	need(u);
	res.writeHead(200, { 'Content-Type': 'application/zip', 'Content-Disposition': 'attachment; filename="photos.zip"', 'X-Cloudform-Version': VERSION });
	res.end(Buffer.from('PK\x05\x06' + '\0'.repeat(18), 'binary'));
});
// Turning: a new version, and the shape swapped for a quarter turn (the mock's pictures don't turn).
const turnedOps = new Set();
on('POST', `${A}/items/([^/]+)/rotate`, ({ u, m, body }) => {
	need(u);
	if (!u.is_admin && !u.can_edit_photos) fail(403, 'forbidden', "Your account can't change photos. An admin can allow it under Settings → Users.");
	const it = items.get(m[1]) ?? fail(404, 'not_found', "That photo isn't there anymore.");
	if (!['image/jpeg', 'image/heic', 'video/mp4'].includes(it.mime)) fail(422, 'unsupported', 'Only JPEG, HEIC and AVIF photos and MP4 or MOV videos can be turned.');
	const deg = (((body?.degrees ?? 0) % 360) + 360) % 360;
	if (![90, 180, 270].includes(deg)) fail(400, 'bad_request', 'Turn it by 90, 180 or 270 degrees.');
	if (!body.op || !turnedOps.has(body.op)) {
		turnedOps.add(body.op);
		if (deg !== 180) [it.width, it.height] = [it.height, it.width];
		it.thumb_v += 1;
	}
	return pub(it);
});

// Albums
const findAlbum = (u, id) => {
	if (id.startsWith('c')) {
		const a = curated.find((x) => `c${x.id}` === id) ?? fail(404, 'not_found', "This album doesn't exist anymore.");
		return { a, s: albumSummary(a, u) };
	}
	const s = folderAlbums(u).find((x) => x.id === id) ?? fail(404, 'not_found', "This album doesn't exist anymore. Its folder may have been renamed or removed.");
	return { a: null, s };
};
on('GET', `${A}/albums`, ({ u }) => (need(u), allAlbums(u)));
on('POST', `${A}/albums`, ({ u, body }) => {
	need(u);
	const name = String(body.name ?? '').trim() || fail(400, 'bad_request', 'Give the album a name.');
	const its = (body.items ?? []).map((id) => items.get(id)).filter(Boolean);
	if (body.move_into_folder) {
		if (!its.length) fail(400, 'bad_request', 'Pick at least one photo to make a folder album.');
		const first = [...its].sort((a, b) => a.taken_at - b.taken_at)[0];
		const dir = `${yearOf(first)}/${name}`;
		moveInto(its, dir);
		return stripAlbum(folderAlbums(u).find((a) => a.id === `f${first.library_id}:${dir}`));
	}
	const a = { id: nextAlbum++, name, uids: its.map((i) => i.uid), cover: null, owner: u.username };
	curated.push(a);
	return albumSummary(a, u);
});
on('GET', `${A}/albums/([^/]+)`, ({ u, m }) => {
	need(u);
	const { a, s } = findAlbum(u, decodeURIComponent(m[1]));
	const its = a ? a.uids.map((id) => items.get(id)).filter(Boolean) : s._items;
	return { album: stripAlbum(s), items: [...its].sort(byNewest).map(pub) };
});
on('PATCH', `${A}/albums/([^/]+)`, ({ u, m, body }) => {
	need(u);
	const { a, s } = findAlbum(u, decodeURIComponent(m[1]));
	if (!s.editable) fail(403, 'forbidden', "You can't change this album.");
	if (a) {
		if (body.name) a.name = body.name;
		if (body.cover) a.cover = body.cover;
		return albumSummary(a, u);
	}
	if (body.name) {
		const to = `${s.dir.split('/')[0]}/${body.name}`;
		relocate(s.library_id, s.dir, to);
		return stripAlbum(folderAlbums(u).find((x) => x.id === `f${s.library_id}:${to}`));
	}
	return stripAlbum(s);
});
on('POST', `${A}/albums/([^/]+)/items`, ({ u, m, body }) => {
	need(u);
	const { a, s } = findAlbum(u, decodeURIComponent(m[1]));
	const add = (body.add ?? []).map((id) => items.get(id)).filter(Boolean);
	const remove = (body.remove ?? []).map((id) => items.get(id)).filter(Boolean);
	if (a) {
		a.uids = [...new Set([...a.uids, ...add.map((i) => i.uid)])].filter((id) => !remove.some((r) => r.uid === id));
		return albumSummary(a, u);
	}
	moveInto(add, s.dir);
	backToYear(remove);
	return stripAlbum(folderAlbums(u).find((x) => x.id === s.id) ?? { ...s, count: 0 });
});
on('POST', `${A}/albums/([^/]+)/convert`, ({ u, m, body }) => {
	need(u);
	const { a, s } = findAlbum(u, decodeURIComponent(m[1]));
	if (body.to === 'folder' && a) {
		const its = a.uids.map((id) => items.get(id)).filter(Boolean);
		if (!its.length) fail(400, 'bad_request', 'Add photos before turning this into a folder album.');
		const first = [...its].sort((x, y) => x.taken_at - y.taken_at)[0];
		const dir = `${yearOf(first)}/${a.name}`;
		moveInto(its, dir);
		curated.splice(curated.indexOf(a), 1);
		return stripAlbum(folderAlbums(u).find((x) => x.id === `f${first.library_id}:${dir}`));
	}
	if (body.to === 'curated' && !a) {
		const c = { id: nextAlbum++, name: s.name, uids: s._items.map((i) => i.uid), cover: null, owner: u.username };
		backToYear(s._items);
		curated.push(c);
		return albumSummary(c, u);
	}
	return stripAlbum(s);
});
on('DELETE', `${A}/albums/([^/]+)`, ({ u, m }) => {
	need(u);
	const { a, s } = findAlbum(u, decodeURIComponent(m[1]));
	if (!s.editable) fail(403, 'forbidden', "You can't delete this album.");
	if (a) curated.splice(curated.indexOf(a), 1);
	else backToYear(s._items);
});

// Files view
on('GET', `${A}/files`, ({ u, url }) => {
	need(u);
	const l = lib(u, url.searchParams.get('library_id'));
	const path = url.searchParams.get('path') ?? '';
	const entries = entriesAt(l.id, path);
	if (path && !entries.length && !dirs.has(`${l.id}:${path}`) && !entriesAt(l.id, dirOf(path)).some((e) => e.name === baseOf(path) && e.is_dir)) fail(404, 'not_found', "This folder doesn't exist anymore.");
	return { library_id: l.id, path, writable: l.writable, entries };
});
on('GET', `${A}/files/download`, ({ u, url, res }) => {
	need(u);
	const l = lib(u, url.searchParams.get('library_id'));
	const path = url.searchParams.get('path') ?? '';
	const it = [...items.values()].find((i) => i.library_id === l.id && i.path === path);
	const body = it ? art(palette[it._p], it.width / 4, it.height / 4, baseOf(path), it.kind === 'video') : `Mock file: ${path}\n`;
	res.writeHead(200, { 'Content-Type': it ? 'image/svg+xml' : 'text/plain', 'Content-Disposition': `attachment; filename="${encodeURIComponent(baseOf(path))}"`, 'X-Cloudform-Version': VERSION });
	res.end(body);
});
on('POST', `${A}/files/mkdir`, ({ u, body }) => {
	need(u);
	const l = lib(u, body.library_id, true);
	const name = String(body.name ?? '').trim();
	if (!name || /[\\/:*?"<>|]/.test(name)) fail(400, 'bad_request', 'Folder names can’t contain \\ / : * ? " < > |');
	const p = body.path ? `${body.path}/${name}` : name;
	if (exists(l.id, p)) fail(409, 'conflict', 'Something with that name is already here.');
	dirs.add(`${l.id}:${p}`);
});
on('POST', `${A}/files/rename`, ({ u, body }) => {
	need(u);
	const l = lib(u, body.library_id, true);
	const to = dirOf(body.path) ? `${dirOf(body.path)}/${body.new_name}` : body.new_name;
	if (/[\\/:*?"<>|]/.test(body.new_name)) fail(400, 'bad_request', 'Names can’t contain \\ / : * ? " < > |');
	if (exists(l.id, to)) fail(409, 'conflict', 'Something with that name is already here.');
	relocate(l.id, body.path, to);
});
on('POST', `${A}/files/move`, ({ u, body }) => {
	need(u);
	const l = lib(u, body.library_id, true);
	for (const p of body.paths) {
		if (under(body.dest, p) && body.dest !== dirOf(p)) fail(400, 'bad_request', "A folder can't move into itself.");
		const name = freeName(l.id, body.dest, baseOf(p));
		relocate(l.id, p, body.dest ? `${body.dest}/${name}` : name);
	}
});
on('POST', `${A}/files/delete`, ({ u, body }) => {
	need(u);
	const l = lib(u, body.library_id, true);
	if (body.dry_run) return { trash_ids: [], refused: [] };
	const first = nextTrash;
	for (const p of body.paths) {
		const out = takeOut(l.id, p);
		trash.push({ id: nextTrash++, library_id: l.id, original_path: p, is_dir: out.isDir, size: out.size, deleted_at: Date.now(), purge_at: Date.now() + settings.trash_retention_days * DAY, _out: out });
	}
	return { trash_ids: body.paths.map((_, i) => first + i), refused: [] };
});
on('POST', `${A}/files/uploads`, ({ u, body }) => {
	need(u);
	lib(u, body.library_id, true);
	const id = token(8);
	uploads.set(id, { ...body, received: 0 });
	return { upload_id: id, offset: 0, chunk_size: 8 * 1024 * 1024 };
});
on('PUT', `${A}/files/uploads/([^/]+)`, ({ u, m, url, raw }) => {
	need(u);
	const up = uploads.get(m[1]) ?? fail(404, 'not_found', 'That upload expired. Start it again.');
	const offset = Number(url.searchParams.get('offset'));
	if (offset !== up.received) fail(409, 'offset_mismatch', 'The server has a different part of this file.', { offset: up.received });
	if (raw.length > 8 * 1024 * 1024) fail(413, 'bad_request', 'Chunks can be at most 8 MiB.');
	up.received += raw.length;
	return { upload_id: m[1], offset: up.received, chunk_size: 8 * 1024 * 1024 };
});
on('POST', `${A}/files/uploads/([^/]+)/commit`, ({ u, m }) => {
	need(u);
	const up = uploads.get(m[1]) ?? fail(404, 'not_found', 'That upload expired. Start it again.');
	if (up.received !== up.size) fail(422, 'hash_mismatch', 'The upload is incomplete. Start it again.');
	uploads.delete(m[1]);
	const name = freeName(up.library_id, up.dir, up.name);
	const path = up.dir ? `${up.dir}/${name}` : name;
	if (/\.(jpe?g|png|heic|webp|gif|mp4|mov)$/i.test(name)) makeItem(nextUid++, up.library_id, path, Date.now(), { origin_device: null });
	else extras.push({ lib: up.library_id, path, size: up.size, mtime: Date.now() });
	return { library_id: up.library_id, path };
});
on('GET', `${A}/trash`, ({ u }) => (need(u), trash.filter((t) => u.library_ids.includes(t.library_id)).map(({ _out, ...t }) => t)));
on('POST', `${A}/trash/(\\d+)/restore`, ({ u, m }) => {
	need(u);
	const i = trash.findIndex((t) => t.id === Number(m[1]));
	if (i < 0) fail(404, 'not_found', 'That item is no longer in the trash.');
	const [t] = trash.splice(i, 1);
	t._out.its.forEach((it) => items.set(it.uid, it));
	extras.push(...t._out.xs);
	t._out.ds.forEach((d) => dirs.add(d));
});
on('DELETE', `${A}/trash/(\\d+)`, ({ u, m }) => {
	need(u, true);
	const i = trash.findIndex((t) => t.id === Number(m[1]));
	if (i >= 0) trash.splice(i, 1);
});
{
	// Something to restore from the start.
	const p = [...items.values()].find((it) => it.library_id === 1)?.path;
	if (p) {
		const out = takeOut(1, p);
		trash.push({ id: nextTrash++, library_id: 1, original_path: p, is_dir: false, size: out.size, deleted_at: now - 27 * DAY, purge_at: now + 3 * DAY, _out: out });
	}
	const out = takeOut(1, 'Documents/Notes.txt');
	trash.push({ id: nextTrash++, library_id: 1, original_path: 'Documents/Notes.txt', is_dir: false, size: out.size, deleted_at: now - 2 * DAY, purge_at: now + 28 * DAY, _out: out });
}

// Share links
on('GET', `${A}/shares`, ({ u }) => (need(u), shares.filter((s) => u.is_admin || s.owner === u.username).map(shareInfo).reverse()));
on('POST', `${A}/shares`, ({ u, body }) => {
	need(u);
	if (!body.target?.type) fail(400, 'bad_request', 'Nothing to share.');
	return shareInfo(addShare(u, body));
});
on('PATCH', `${A}/shares/(\\d+)`, ({ u, m, body }) => {
	need(u);
	const s = shares.find((x) => x.id === Number(m[1])) ?? fail(404, 'not_found', 'That link no longer exists.');
	if (body.title != null) s.title = body.title;
	if (body.password != null) s.password = body.password;
	if (body.expires_at != null) s.expires_at = body.expires_at === 0 ? null : body.expires_at;
	if (body.allow_download != null) s.allow_download = body.allow_download;
	if (body.allow_upload != null) s.allow_upload = body.allow_upload && s.target.type === 'folder';
	if (body.show_location != null) s.show_location = body.show_location;
	return shareInfo(s);
});
on('DELETE', `${A}/shares/(\\d+)`, ({ u, m }) => {
	need(u);
	const s = shares.find((x) => x.id === Number(m[1]));
	if (s) s.revoked = true;
});

on('GET', `${A}/app/latest`, () => ({ version_code: 10, version_name: '0.1.0', size: 18_400_000, blake3: '0'.repeat(64), url: '/app/cloudform.apk', notes: 'First release.' }));

// ---- Media bytes and server-rendered pages -------------------------------------------------
function media(req, res, url, m) {
	const u = userFrom(req);
	const it = items.get(decodeURIComponent(m[1]));
	if (!u || !it) return send(res, u ? 404 : 401, { error: u ? 'not_found' : 'unauthorized', message: 'Not found.' });
	const p = palette[it._p];
	if (m[2] === 'thumb') {
		res.writeHead(200, { 'Content-Type': 'image/svg+xml', 'Cache-Control': 'private, max-age=31536000, immutable' });
		return res.end(art(p, 360, 360, '', it.kind === 'video'));
	}
	const long = m[2] === 'preview' ? Number(url.searchParams.get('size')) || 1600 : Math.max(it.width, it.height);
	const k = long / Math.max(it.width, it.height);
	if (m[2] === 'original' && it.kind === 'video') return send(res, 404, { error: 'not_found', message: 'The mock has no real video files.' });
	const label = `${baseOf(it.path)} · ${new Date(it.taken_at).toISOString().slice(0, 10)}${m[2] === 'original' ? ' · original' : ''}`;
	const headers = { 'Content-Type': 'image/svg+xml', 'Cache-Control': 'private, max-age=3600' };
	if (url.searchParams.get('download') === '1') headers['Content-Disposition'] = `attachment; filename="${encodeURIComponent(baseOf(it.path))}"`;
	res.writeHead(200, headers);
	res.end(art(p, Math.round(it.width * k), Math.round(it.height * k), label, it.kind === 'video'));
}
const page = (title, body) => `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${esc(title)}</title><body style="font-family:system-ui;background:#0C0E12;color:#ECEFF4;display:grid;place-items:center;min-height:90vh;text-align:center"><div><h1>${esc(title)}</h1><p style="color:#A6AFBD">${body}</p></div>`;

function userFrom(req) {
	const s = sessions.get(cookies(req).cf_session);
	if (!s) return null;
	s.last_seen_at = Date.now();
	return users.find((x) => x.id === s.user && !x.disabled) ?? null;
}

http
	.createServer(async (req, res) => {
		const url = new URL(req.url ?? '/', `http://${req.headers.host}`);
		const mm = /^\/api\/v1\/media\/([^/]+)\/(thumb|preview|original)$/.exec(url.pathname);
		if (mm) return media(req, res, url, mm);
		if (url.pathname.startsWith('/s/')) return send(res, 200, page('Shared with you', 'The real server renders share pages. This is the mock.'), 'text/html');
		if (url.pathname.startsWith('/app')) return send(res, 200, page('Get CloudForm for Android', 'The real server hosts the app download here.'), 'text/html');
		const route = routes.find(([method, re]) => method === req.method && re.test(url.pathname));
		if (!route) return send(res, 404, { error: 'not_found', message: `No mock route for ${req.method} ${url.pathname}.` });
		const raw = await readBody(req);
		await new Promise((r) => setTimeout(r, url.pathname.startsWith(A) ? LATENCY : 0));
		try {
			const u = userFrom(req);
			if (req.method !== 'GET' && cookies(req).cf_session && req.headers['x-cloudform'] !== '1') fail(403, 'forbidden', 'Missing the X-Cloudform header (CSRF guard).');
			let body = {};
			if ((req.headers['content-type'] ?? '').includes('json') && raw.length) body = JSON.parse(raw.toString());
			const out = await route[2]({ req, res, url, m: route[1].exec(url.pathname), u, body, raw });
			if (!res.headersSent) send(res, out === undefined ? 204 : 200, out);
		} catch (e) {
			if (e instanceof Fail) send(res, e.status, { error: e.error, message: e.message, ...(e.detail ? { detail: e.detail } : {}) });
			else {
				console.error(e);
				send(res, 500, { error: 'internal', message: 'The mock server crashed on this request.' });
			}
		}
	})
	.listen(PORT, '127.0.0.1', () => {
		console.log(`Mock CloudForm API on http://127.0.0.1:${PORT} (${N} items${users.length ? '' : ', first-run setup'}${MFA ? ', MFA' : ''}${AWAY ? ', away from home' : ''})`);
	});
