// App-wide reactive state: network/release status, toasts, confirm/prompt dialogs, preferences.
import { goto } from '$app/navigation';
import { isRedirect } from '@sveltejs/kit';
import { SvelteMap } from 'svelte/reactivity';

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

export function toast(
	text: string,
	opts: { kind?: Toast['kind']; action?: Toast['action']; ms?: number } = {}
) {
	const t: Toast = { id: ++toastId, text, kind: opts.kind ?? 'info', action: opts.action };
	toasts.push(t);
	if (toasts.length > 3) toasts.shift();
	setTimeout(() => dismissToast(t.id), opts.ms ?? (t.kind === 'error' ? 8000 : 4500));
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
	danger?: boolean;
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
