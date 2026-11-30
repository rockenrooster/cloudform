// Formatting helpers: plain words, the browser's locale.
import { thumbHashToDataURL } from 'thumbhash';

const num = new Intl.NumberFormat();
export const fmtNum = (n: number) => num.format(n);

/** "1 photo", "2,034 photos". */
export function plural(n: number, one: string, many = one + 's') {
	return `${fmtNum(n)} ${n === 1 ? one : many}`;
}

export function fmtBytes(n: number | null | undefined) {
	if (n == null) return '—';
	const units = ['bytes', 'KB', 'MB', 'GB', 'TB'];
	let i = 0;
	while (n >= 1000 && i < units.length - 1) {
		n /= 1000;
		i++;
	}
	return `${i === 0 ? n : n.toFixed(n < 10 ? 1 : 0)} ${units[i]}`;
}

export function fmtDuration(ms: number | null | undefined) {
	if (!ms) return '';
	const s = Math.round(ms / 1000);
	const h = Math.floor(s / 3600);
	const m = Math.floor((s % 3600) / 60);
	const ss = String(s % 60).padStart(2, '0');
	return h ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

/**
 * Date in the photo's own local time when its offset is known (`tz`, minutes),
 * otherwise in this browser's time zone.
 */
const df = (o: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(undefined, o);
const fmts = {
	day: df({ dateStyle: 'medium' }),
	dayUtc: df({ dateStyle: 'medium', timeZone: 'UTC' }),
	full: df({ dateStyle: 'full', timeStyle: 'short' }),
	fullUtc: df({ dateStyle: 'full', timeStyle: 'short', timeZone: 'UTC' }),
	dt: df({ dateStyle: 'medium', timeStyle: 'short' })
};

export function fmtDate(ms: number, tz?: number | null, withTime = false) {
	if (tz == null) return (withTime ? fmts.full : fmts.day).format(ms);
	return (withTime ? fmts.fullUtc : fmts.dayUtc).format(ms + tz * 60_000);
}

export const fmtDay = (ms: number) => fmts.day.format(ms);
export const fmtDateTime = (ms: number) => fmts.dt.format(ms);

export function fmtTz(tz: number | null | undefined) {
	if (tz == null) return '';
	const sign = tz < 0 ? '−' : '+';
	const a = Math.abs(tz);
	return `UTC${sign}${Math.floor(a / 60)}${a % 60 ? ':' + String(a % 60).padStart(2, '0') : ''}`;
}

/** "March 2026" for a `YYYY-MM` bucket key. */
export function monthTitle(key: string) {
	const [y, m] = key.split('-').map(Number);
	return new Date(Date.UTC(y, m - 1, 1)).toLocaleDateString(undefined, { month: 'long', year: 'numeric', timeZone: 'UTC' });
}

/** `YYYY-MM` of a timestamp in the photo's local time (matches the server's buckets). */
export function monthKey(ms: number, tz?: number | null) {
	const d = new Date(ms + (tz ?? -new Date(ms).getTimezoneOffset()) * 60_000);
	return `${d.getUTCFullYear()}-${String(d.getUTCMonth() + 1).padStart(2, '0')}`;
}

export function fmtRange(start: number | null, end: number | null) {
	if (start == null || end == null) return '';
	const a = fmtDay(Math.min(start, end));
	const b = fmtDay(Math.max(start, end));
	return a === b ? a : `${a} – ${b}`;
}

const rtf = new Intl.RelativeTimeFormat(undefined, { numeric: 'auto' });

/** "5 minutes ago", "in 3 days", "yesterday". */
export function ago(ms: number | null | undefined, now = Date.now()) {
	if (ms == null) return 'never';
	const s = (ms - now) / 1000;
	if (Math.abs(s) < 45) return 'just now';
	const D = 86400;
	const steps: [number, number, Intl.RelativeTimeFormatUnit][] = [
		[3600, 60, 'minute'],
		[D, 3600, 'hour'],
		[30 * D, D, 'day'],
		[365 * D, 30 * D, 'month'],
		[Infinity, 365 * D, 'year']
	];
	const [, div, unit] = steps.find(([limit]) => Math.abs(s) < limit)!;
	return rtf.format(Math.round(s / div), unit);
}

export const daysLeft = (purgeAt: number, now = Date.now()) => Math.max(0, Math.ceil((purgeAt - now) / 86_400_000));

// ---- Paths ----------------------------------------------------------------

export const basename = (p: string) => p.slice(p.lastIndexOf('/') + 1);
export const dirname = (p: string) => (p.includes('/') ? p.slice(0, p.lastIndexOf('/')) : '');
export const joinPath = (a: string, b: string) => (a ? `${a}/${b}` : b);
/** Encode each segment for use in a URL path. */
export const encPath = (p: string) => p.split('/').map(encodeURIComponent).join('/');

// ---- Thumbhash placeholders -----------------------------------------------

const hashCache = new Map<string, string>();

/** Blurred placeholder as a data URL (cached; cheap enough for every grid cell). */
export function placeholder(hash: string | null | undefined) {
	if (!hash) return '';
	let url = hashCache.get(hash);
	if (url === undefined) {
		try {
			url = thumbHashToDataURL(Uint8Array.from(atob(hash), (c) => c.charCodeAt(0)));
		} catch {
			url = '';
		}
		if (hashCache.size > 4000) hashCache.delete(hashCache.keys().next().value!);
		hashCache.set(hash, url);
	}
	return url;
}

/** A link that works only at home: localhost, or a private or link-local network address (phones
 * also ask for "nearby devices" access to open one). */
export function homeOnly(url: string) {
	let h: string;
	try {
		h = new URL(url).hostname.replace(/^\[|\]$/g, '').toLowerCase();
	} catch {
		return false;
	}
	return (
		h === 'localhost' ||
		h.endsWith('.local') ||
		/^(127|10)\./.test(h) ||
		/^192\.168\./.test(h) ||
		/^172\.(1[6-9]|2\d|3[01])\./.test(h) ||
		/^169\.254\./.test(h) ||
		h === '::1' ||
		/^(fc|fd|fe80)/.test(h)
	);
}
