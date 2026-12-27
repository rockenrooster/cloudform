// Grid sections and the lazy month loader behind the timeline.
import { isRedirect } from '@sveltejs/kit';
import { api } from '#lib/api.ts';
import { monthKey, monthTitle } from '#lib/format.ts';
import { report } from '#lib/state.svelte.ts';
import type { Bucket, ItemSummary, MediaKind } from '#lib/types.ts';

/** A run of grid cells under one header. `items: null` = not loaded yet (height from `count`);
 * `stale` = shown as it was until it's loaded again. */
export type Section = { key: string; title: string; count: number; items: ItemSummary[] | null; v?: number; stale?: boolean };

export const sectionCount = (s: Section) => s.items?.length ?? s.count;

/** Newest first, one section per month of the photo's local time. */
export function groupByMonth(items: ItemSummary[]): Section[] {
	const sorted = [...items].sort((a, b) => b.taken_at - a.taken_at);
	const out: Section[] = [];
	for (const it of sorted) {
		const key = monthKey(it.taken_at, it.tz);
		let s = out[out.length - 1];
		if (s?.key !== key) out.push((s = { key, title: monthTitle(key), count: 0, items: [] }));
		s.items!.push(it);
		s.count++;
	}
	return out;
}

type Query = { device?: number | null; kind?: MediaKind | null };

/**
 * Month buckets from `/timeline/buckets`, filled lazily from `/timeline/bucket/{key}` as they
 * near the viewport (at most 3 requests at a time, nearest first).
 */
export class TimelineSource {
	sections = $state.raw<Section[]>([]);
	#index = new Map<string, number>();
	#query: Query = {};
	#gen = 0;
	#active = 0;
	#loading = new Set<string>();
	#failedAt = new Map<string, number>();
	#wanted: string[] = [];
	#urgent = new Set<string>();
	/** Who waits for months to be there (`load`): which, and a look at how far they are. */
	#waiting = new Set<{ keys: string[]; look: (gaveUp?: boolean) => void }>();

	reset(buckets: Bucket[], query: Query) {
		const same = JSON.stringify(query) === JSON.stringify(this.#query);
		const old = same ? new Map(this.sections.map((s) => [s.key, s])) : new Map<string, Section>();
		if (!same) {
			this.#gen++;
			for (const w of [...this.#waiting]) w.look(true);
		}
		this.#query = query;
		this.sections = buckets.map((b) => {
			const o = old.get(b.key);
			// A month where nothing changed stays; one where something did is loaded again in its place.
			if (o?.items && !o.stale && o.v === b.v && o.items.length === b.count) return o;
			return { key: b.key, title: monthTitle(b.key), count: b.count, v: b.v, items: o?.items ?? null, stale: !!o?.items };
		});
		this.#index = new Map(this.sections.map((s, i) => [s.key, i]));
		this.#urgent.clear();
		this.#came();
	}

	/** Grid callback: the months near the viewport that still need items. */
	need = (keys: string[]) => {
		this.#wanted = keys;
		this.#pump();
	};

	/** Viewer callback: load the month holding flat index `f`. */
	needFlat = (f: number) => {
		let n = 0;
		for (const s of this.sections) {
			n += sectionCount(s);
			if (f < n) {
				if (!s.items || s.stale) this.#urgent.add(s.key);
				break;
			}
		}
		this.#pump();
	};

	/** Grid callback: loads all of these months (after the ones on screen). True once every one is there, false as
	 * soon as one can't be loaded, or `signal` says nobody waits any more. */
	load = (keys: string[], signal: AbortSignal) =>
		new Promise<boolean>((resolve) => {
			const began = Date.now();
			for (const k of keys) this.#failedAt.delete(k); // asked for anew
			const w = {
				keys,
				look: (gaveUp = signal.aborted) => {
					const left = keys.filter((k) => !this.#there(k));
					if (left.length && !gaveUp && !left.some((k) => (this.#failedAt.get(k) ?? 0) >= began)) return;
					this.#waiting.delete(w);
					resolve(!left.length);
				}
			};
			this.#waiting.add(w);
			signal.addEventListener('abort', () => w.look());
			this.#came();
		});

	/** A month came, or didn't: whoever waits looks again, and the next ones are loaded. */
	#came() {
		for (const w of [...this.#waiting]) w.look();
		this.#pump();
	}

	#pump() {
		const asked = [...this.#waiting].flatMap((w) => w.keys);
		while (this.#active < 3) {
			const key = [...this.#urgent, ...this.#wanted, ...asked].find((k) => this.#loadable(k));
			if (!key) return;
			this.#load(key);
		}
	}

	/** Nothing left to load for this month (or it's gone). */
	#there(key: string) {
		const s = this.sections[this.#index.get(key) ?? -1];
		return !s || (!!s.items && !s.stale);
	}

	#loadable(key: string) {
		if (this.#there(key) || this.#loading.has(key)) return false;
		return Date.now() - (this.#failedAt.get(key) ?? 0) > 5000;
	}

	async #load(key: string) {
		const gen = this.#gen;
		const v = this.sections[this.#index.get(key)!].v;
		this.#loading.add(key);
		this.#active++;
		try {
			const { items } = await api.bucket(key, this.#query);
			const i = this.#index.get(key);
			if (gen !== this.#gen || i === undefined) return;
			const next = this.sections.slice();
			// `stale` again if it changed once more while this was on its way.
			next[i] = { ...next[i], items, count: items.length, stale: next[i].v !== v };
			this.sections = next;
			this.#urgent.delete(key);
		} catch (e) {
			this.#failedAt.set(key, Date.now());
			if (isRedirect(e)) report(e);
		} finally {
			this.#loading.delete(key);
			this.#active--;
			this.#came();
		}
	}
}
