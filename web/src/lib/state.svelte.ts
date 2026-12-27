// App-wide reactive state: network/release status, toasts, confirm/prompt dialogs, preferences.
import { goto } from '$app/navigation';
import { isRedirect } from '@sveltejs/kit';
import { SvelteMap } from 'svelte/reactivity';
import type { ItemSummary } from '#lib/types.ts';

/** Fed by api.ts: `stale` flips when the server answers with a new X-Cloudform-Version. */
export const net = $state({ offline: false, version: '', stale: false });

// ---- Toasts ---------------------------------------------------------------

export type Toast = {
	id: number;
	text: string;
	kind: 'info' | 'error';
	action?: { label: string; run: () => void };
};
export const toasts = $state<Toast[]>([]);
let toastId = 0;

/** Says something for a while, or with `ms: 0` until it's dismissed. Its id: `retoast` changes what it says. */
export function toast(
	text: string,
	opts: { kind?: Toast['kind']; action?: Toast['action']; ms?: number } = {}
) {
	const t: Toast = { id: ++toastId, text, kind: opts.kind ?? 'info', action: opts.action };
	toasts.push(t);
	if (toasts.length > 3) toasts.shift();
	const ms = opts.ms ?? (t.kind === 'error' ? 8000 : 4500);
	if (ms) setTimeout(() => dismissToast(t.id), ms);
	return t.id;
}

export function retoast(id: number, text: string) {
	const t = toasts.find((t) => t.id === id);
	if (t) t.text = text;
}

export function dismissToast(id: number) {
	const i = toasts.findIndex((t) => t.id === id);
	if (i >= 0) toasts.splice(i, 1);
}

/** Show a failed action in plain words; follows the sign-in redirect api.ts throws on 401. */
export function report(e: unknown) {
	if (isRedirect(e)) {
		goto(e.location);
		return;
	}
	if ((e as Error)?.name === 'AbortError') return;
	toast((e as Error)?.message || 'Something went wrong. Try again.', { kind: 'error' });
}

// ---- Confirm and prompt dialogs (rendered by AskHost) ----------------------

export type Ask = {
	title: string;
	body?: string;
	confirm?: string;
	/** Deletes or ends something: red button, Cancel focused, and the button waits a moment
	 * before it works, so a double click or a quick tap can't confirm by accident. */
	danger?: boolean;
	/** What it affects, shown above the buttons: photos as thumbnails, anything else by name. */
	items?: { name: string; uid?: string; v?: number }[];
	/** Can't be undone: the button stays off until this is typed. */
	typed?: string;
	input?: { label: string; value?: string; type?: string; placeholder?: string; hint?: string };
	resolve: (v: string | null) => void;
};
export const asks = $state<Ask[]>([]);

export function confirmDialog(o: Omit<Ask, 'resolve' | 'input'>): Promise<boolean> {
	return new Promise((r) => asks.push({ ...o, resolve: (v) => r(v !== null) }));
}

export function promptDialog(o: Omit<Ask, 'resolve'> & { input: NonNullable<Ask['input']> }) {
	return new Promise<string | null>((r) => asks.push({ ...o, resolve: r }));
}

// ---- Favorites: optimistic overrides on top of the server's `favorite` flag ----

export const favs = new SvelteMap<string, boolean>();
export const isFav = (it: { uid: string; favorite: boolean }) => favs.get(it.uid) ?? it.favorite;

// ---- Edited items: as the server gave them back (turned), until the pages load them again ----

/** `now`: the item as the server gave it back; `was`: its version on the pages when that happened. */
export const edited = new SvelteMap<string, { now: ItemSummary; was: number }>();
/** The item edited here as it is now, while its page still has it as it was (a page loaded since
 * has the server's word, which may be newer: turned again elsewhere). */
export const editedNow = (uid: string, v: number | null | undefined) => {
	const e = edited.get(uid);
	return e && e.was === v ? e.now : undefined;
};
export const latest = (it: ItemSummary): ItemSummary => {
	const now = editedNow(it.uid, it.thumb_v);
	return now ? { ...it, ...now, favorite: it.favorite } : it;
};
/** Notes an item the server just changed (`before`: as it was shown). */
export function noteEdited(before: ItemSummary, now: ItemSummary) {
	const was = edited.get(before.uid)?.was ?? before.thumb_v;
	edited.set(now.uid, { now, was });
}

// ---- Preferences ----------------------------------------------------------

function stored(key: string, fallback: number) {
	try {
		const v = localStorage.getItem(key);
		return v === null ? fallback : Number(v) || 0;
	} catch {
		return fallback;
	}
}

/** Grid density: columns added to the width-based default (negative = bigger photos). */
export const prefs = $state({ density: stored('cf.density', 0) });

export function setDensity(d: number) {
	prefs.density = Math.max(-3, Math.min(8, Math.round(d)));
	try {
		localStorage.setItem('cf.density', String(prefs.density));
	} catch {
		/* private mode */
	}
}
