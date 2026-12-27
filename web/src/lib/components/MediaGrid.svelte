<script lang="ts">
	// Virtualized square grid. Heights come from section counts, so 200k items lay out exactly
	// before they load; only cells within ~1.5 screens are in the DOM. Handles density
	// (ctrl+wheel, pinch, buttons), selection (click, shift-range, long-press, drag), arrow keys
	// and an optional date scrubber.
	import { flushSync } from 'svelte';
	import type { SvelteMap } from 'svelte/reactivity';
	import { prefs, setDensity, isFav, toast } from '#lib/state.svelte.ts';
	import { fmtDate, fmtDuration } from '#lib/format.ts';
	import { sectionCount, type Section } from '#lib/timeline.svelte.ts';
	import type { ItemSummary } from '#lib/types.ts';
	import Thumb from '#lib/components/Thumb.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let {
		sections,
		selection,
		onopen,
		onneed,
		load,
		headers = true,
		scrubber = false,
		pick = false,
		scroller = null,
		label = 'Photos'
	}: {
		sections: Section[];
		selection: SvelteMap<string, ItemSummary>;
		onopen?: (f: number) => void;
		onneed?: (keys: string[]) => void;
		/** Loads all of these sections; false when one can't be (or `signal` ended it). */
		load?: (keys: string[], signal: AbortSignal) => Promise<boolean>;
		headers?: boolean;
		scrubber?: boolean;
		/** Picker mode: every click selects. */
		pick?: boolean;
		/** Scroll container; the window when null. */
		scroller?: HTMLElement | null;
		label?: string;
	} = $props();

	const GAP = 2;
	const HEAD = $derived(headers ? 48 : 0);
	/** Height hidden under the sticky page header (window scrolling only). */
	const STICKY = $derived(scroller ? 0 : 64);
	let el: HTMLDivElement;
	let width = $state(0);
	let scrollY = $state(0);
	let vh = $state(800);
	let top0 = $state(0);
	let fast = $state(false);

	const baseCols = (w: number) => (w < 600 ? 4 : Math.max(4, Math.round(w / 190)));
	const cols = $derived(Math.max(1, Math.min(24, baseCols(width) + prefs.density)));
	const cell = $derived(width > 0 ? (width - GAP * (cols - 1)) / cols : 0);
	const pitch = $derived(cell + GAP);
	const selecting = $derived(pick || selection.size > 0);

	const layout = $derived.by(() => {
		const n = sections.length;
		const tops = new Float64Array(n + 1);
		const starts = new Float64Array(n + 1);
		let y = 0;
		let f = 0;
		for (let i = 0; i < n; i++) {
			const c = sectionCount(sections[i]);
			tops[i] = y;
			starts[i] = f;
			y += HEAD + Math.ceil(c / cols) * pitch;
			f += c;
		}
		tops[n] = y;
		starts[n] = f;
		return { tops, starts, height: Math.max(0, y - GAP), total: f };
	});

	/** Last index i with arr[i] <= v. */
	function search(arr: Float64Array, v: number) {
		let lo = 0;
		let hi = sections.length - 1;
		while (lo < hi) {
			const mid = (lo + hi + 1) >> 1;
			if (arr[mid] <= v) lo = mid;
			else hi = mid - 1;
		}
		return lo;
	}

	export function itemAt(f: number): ItemSummary | undefined {
		if (f < 0 || f >= layout.total) return undefined;
		const i = search(layout.starts, f);
		return sections[i]?.items?.[f - layout.starts[i]];
	}

	function posOf(f: number) {
		const i = search(layout.starts, f);
		const j = f - layout.starts[i];
		return { x: (j % cols) * pitch, y: layout.tops[i] + HEAD + Math.floor(j / cols) * pitch };
	}

	/** Flat index under a viewport point, or -1. */
	function flatAt(cx: number, cy: number) {
		const r = el.getBoundingClientRect();
		const x = cx - r.left;
		const y = cy - r.top;
		if (x < 0 || y < 0 || x > width || y > layout.height) return -1;
		const i = search(layout.tops, y);
		const row = Math.floor((y - layout.tops[i] - HEAD) / pitch);
		const col = Math.min(cols - 1, Math.floor(x / pitch));
		const j = row * cols + col;
		return row < 0 || j >= sectionCount(sections[i]) ? -1 : layout.starts[i] + j;
	}

	function flatAtY(y: number) {
		const i = search(layout.tops, Math.max(0, y));
		const row = Math.max(0, Math.floor((y - layout.tops[i] - HEAD) / pitch));
		return Math.min(layout.starts[i] + row * cols, Math.max(0, layout.starts[i + 1] - 1));
	}

	function scrollToY(y: number) {
		const target = Math.max(0, y);
		if (scroller) scroller.scrollTo({ top: target });
		else window.scrollTo({ top: target });
	}

	/** Viewport rect of a rendered cell (for the viewer's zoom animation). */
	export function rectOf(f: number) {
		return el?.querySelector<HTMLElement>(`[data-f="${f}"]`) ?? null;
	}

	/** Bring a cell into view (rendered synchronously, for the viewer's zoom-out) and focus it. */
	export function reveal(f: number, focus = true) {
		const p = posOf(f);
		const y = top0 + p.y;
		if (y < scrollY + STICKY || y + cell > scrollY + vh) {
			scrollToY(y - vh / 2 + cell / 2);
			scrollY = scroller ? scroller.scrollTop : window.scrollY;
		}
		wantFocus = focus;
		focusF = f;
		flushSync();
	}

	// ---- Scroll tracking -------------------------------------------------------

	$effect(() => {
		const target: HTMLElement | Window = scroller ?? window;
		let raf = 0;
		let last = 0;
		let timer = 0;
		const read = () => {
			raf = 0;
			if (!el) return;
			const sy = scroller ? scroller.scrollTop : window.scrollY;
			vh = scroller ? scroller.clientHeight : window.innerHeight;
			top0 = el.getBoundingClientRect().top + sy - (scroller ? scroller.getBoundingClientRect().top : 0);
			if (Math.abs(sy - last) > vh * 1.5) {
				fast = true;
				clearTimeout(timer);
				timer = window.setTimeout(() => (fast = dragging), 150);
			}
			last = sy;
			scrollY = sy;
		};
		const on = () => {
			if (!raf) raf = requestAnimationFrame(read);
		};
		read();
		target.addEventListener('scroll', on, { passive: true });
		window.addEventListener('resize', on);
		const ro = new ResizeObserver(on);
		ro.observe(document.body);
		return () => {
			cancelAnimationFrame(raf);
			clearTimeout(timer);
			ro.disconnect();
			target.removeEventListener('scroll', on);
			window.removeEventListener('resize', on);
		};
	});

	type Cell = { id: string; f: number; x: number; y: number; it?: ItemSummary };
	type Head = { i: number; y: number; s: Section };

	// Cell objects are reused while unchanged, so scrolling only touches cells entering or leaving.
	const cache = new Map<string, Cell>();
	const view = $derived.by(() => {
		const cells: Cell[] = [];
		const heads: Head[] = [];
		if (!cell || !sections.length) return { cells, heads };
		if (cache.size > 3000) cache.clear();
		const y0 = Math.max(0, scrollY - top0 - vh * 0.6);
		const y1 = scrollY - top0 + vh * 1.6;
		for (let i = search(layout.tops, y0); i < sections.length && layout.tops[i] < y1; i++) {
			const s = sections[i];
			const t = layout.tops[i];
			const n = sectionCount(s);
			if (headers && t + HEAD > y0) heads.push({ i, y: t, s });
			const r0 = Math.max(0, Math.floor((y0 - t - HEAD) / pitch));
			const r1 = Math.min(Math.ceil(n / cols), Math.ceil((y1 - t - HEAD) / pitch));
			for (let r = r0; r < r1; r++) {
				for (let k = 0; k < cols; k++) {
					const j = r * cols + k;
					if (j >= n) break;
					const it = s.items?.[j];
					const id = it ? it.uid : `${s.key}#${j}`;
					const f = layout.starts[i] + j;
					const x = k * pitch;
					const y = t + HEAD + r * pitch;
					let c = cache.get(id);
					if (!c || c.f !== f || c.x !== x || c.y !== y || c.it !== it) cache.set(id, (c = { id, f, x, y, it }));
					cells.push(c);
				}
			}
		}
		return { cells, heads };
	});

	// Ask for months within ~2 screens that are not loaded (or changed since), nearest first.
	$effect(() => {
		if (!onneed || !cell) return;
		const mid = scrollY - top0 + vh / 2;
		const y0 = Math.max(0, mid - vh * 2);
		const y1 = mid + vh * 2;
		const near: [number, string][] = [];
		for (let i = search(layout.tops, y0); i < sections.length && layout.tops[i] < y1; i++) {
			if (!sections[i].items || sections[i].stale) near.push([Math.abs((layout.tops[i] + layout.tops[i + 1]) / 2 - mid), sections[i].key]);
		}
		onneed(near.sort((a, b) => a[0] - b[0]).map((n) => n[1]));
	});

	// ---- Density --------------------------------------------------------------

	let anchor = -1;
	export function zoom(delta: number) {
		anchor = flatAtY(scrollY - top0 + STICKY);
		setDensity(prefs.density + delta);
	}
	$effect(() => {
		void cols;
		if (anchor >= 0) {
			scrollToY(top0 + posOf(anchor).y - STICKY);
			anchor = -1;
		}
	});

	$effect(() => {
		let lastWheel = 0;
		let pinch = 0;
		const dist = (t: TouchList) => Math.hypot(t[0].clientX - t[1].clientX, t[0].clientY - t[1].clientY);
		const wheel = (e: WheelEvent) => {
			if (!e.ctrlKey) return;
			e.preventDefault();
			if (e.timeStamp - lastWheel < 140) return;
			lastWheel = e.timeStamp;
			zoom(e.deltaY > 0 ? 1 : -1);
		};
		const tstart = (e: TouchEvent) => {
			pinch = e.touches.length === 2 ? dist(e.touches) : 0;
		};
		const tmove = (e: TouchEvent) => {
			if (drag) {
				e.preventDefault();
				return;
			}
			if (!pinch || e.touches.length !== 2) return;
			e.preventDefault();
			const ratio = dist(e.touches) / pinch;
			if (ratio > 1.3 || ratio < 0.77) {
				zoom(ratio > 1 ? -1 : 1);
				pinch = dist(e.touches);
			}
		};
		el.addEventListener('wheel', wheel, { passive: false });
		el.addEventListener('touchstart', tstart, { passive: true });
		el.addEventListener('touchmove', tmove, { passive: false });
		return () => {
			el.removeEventListener('wheel', wheel);
			el.removeEventListener('touchstart', tstart);
			el.removeEventListener('touchmove', tmove);
		};
	});

	// ---- Selection ------------------------------------------------------------

	/** One end of a range: its photo (or, where that isn't loaded, its place in the section). Never a position
	 * in the whole grid: loading a section can change its count and move everything after it. */
	type End = { key: string; j: number; uid?: string };
	let lastClicked: End | null = null;
	let suppressClick = false;
	let press: { f: number; x: number; y: number; timer: number } | null = null;
	let drag: {
		anchor: number;
		lo: number;
		hi: number;
		from: End;
		to: End;
		add: boolean;
		base: Map<string, ItemSummary | undefined>;
	} | null = null;
	/** Set while the sections inside a range are being loaded; aborting it leaves the selection as it is. */
	let filling = $state.raw<AbortController | null>(null);

	/** Is a range being loaded, to be selected once all of it is there? */
	export const busy = () => !!filling;
	/** Gives up on a range that's being loaded. */
	export function stop() {
		filling?.abort();
		filling = null;
	}
	$effect(() => stop);

	function toggle(it: ItemSummary) {
		if (selection.has(it.uid)) selection.delete(it.uid);
		else selection.set(it.uid, it);
	}

	function endAt(f: number): End {
		const i = search(layout.starts, f);
		const j = f - layout.starts[i];
		return { key: sections[i].key, j, uid: sections[i].items?.[j]?.uid };
	}

	/** Where an end is now; -1 when its photo is gone. */
	function flatOf(e: End) {
		const place = (s: Section) => (e.uid ? (s.items?.findIndex((it) => it.uid === e.uid) ?? -1) : Math.min(e.j, sectionCount(s) - 1));
		let i = sections.findIndex((s) => s.key === e.key);
		if (e.uid && (i < 0 || place(sections[i]) < 0)) i = sections.findIndex((s) => place(s) >= 0);
		return i < 0 || place(sections[i]) < 0 ? -1 : layout.starts[i] + place(sections[i]);
	}

	/** Selects (or lets go of) everything from one end to the other. Sections in between that aren't loaded, or
	 * changed since, are loaded first; until all of them are there, nothing changes. */
	async function pickRange(from: End, to: End, add = true) {
		stop();
		const ctl = new AbortController();
		for (;;) {
			const [lo, hi] = [flatOf(from), flatOf(to)].sort((a, b) => a - b);
			const between = lo < 0 ? [] : sections.slice(search(layout.starts, lo), search(layout.starts, hi) + 1);
			const gaps = between.filter((s) => !s.items || s.stale).map((s) => s.key);
			if (lo >= 0 && !gaps.length) {
				for (let f = lo; f <= hi; f++) {
					const it = itemAt(f)!;
					if (add) selection.set(it.uid, it);
					else selection.delete(it.uid);
				}
				filling = null;
				return true;
			}
			filling = ctl;
			const there = lo >= 0 && !!(await load?.(gaps, ctl.signal));
			if (ctl.signal.aborted) return false;
			if (there) continue;
			filling = null;
			toast("Couldn't load all the photos in between, so your selection stays as it was. Try again.", { kind: 'error' });
			return false;
		}
	}

	function selectSection(i: number) {
		stop();
		const items = sections[i].items ?? [];
		const all = items.length > 0 && items.every((it) => selection.has(it.uid));
		for (const it of items) {
			if (all) selection.delete(it.uid);
			else selection.set(it.uid, it);
		}
	}

	function startDrag(f: number) {
		const it = itemAt(f);
		if (!it) return;
		stop();
		const from = endAt(f);
		drag = { anchor: f, lo: f, hi: f, from, to: from, add: !selection.has(it.uid), base: new Map() };
		mark(f);
	}

	function mark(f: number) {
		const it = itemAt(f);
		if (!it || !drag) return;
		if (!drag.base.has(it.uid)) drag.base.set(it.uid, selection.get(it.uid));
		if (drag.add) selection.set(it.uid, it);
		else selection.delete(it.uid);
	}

	function unmark(f: number) {
		const it = itemAt(f);
		if (!it || !drag?.base.has(it.uid)) return;
		const prev = drag.base.get(it.uid);
		if (prev) selection.set(it.uid, prev);
		else selection.delete(it.uid);
	}

	function extendDrag(f: number) {
		if (!drag) return;
		const lo = Math.min(drag.anchor, f);
		const hi = Math.max(drag.anchor, f);
		for (let k = drag.lo; k <= drag.hi; k++) if (k < lo || k > hi) unmark(k);
		for (let k = lo; k <= hi; k++) mark(k);
		drag.lo = lo;
		drag.hi = hi;
		drag.to = endAt(f);
	}

	function pointerdown(e: PointerEvent) {
		if (e.button !== 0 || (e.target as Element).closest('.sec-head')) return;
		const f = flatAt(e.clientX, e.clientY);
		if (f < 0) return;
		press = { f, x: e.clientX, y: e.clientY, timer: 0 };
		if (e.pointerType === 'touch') {
			press.timer = window.setTimeout(() => {
				if (!press) return;
				startDrag(press.f);
				lastClicked = endAt(press.f);
				navigator.vibrate?.(10);
			}, 450);
		}
	}

	function pointermove(e: PointerEvent) {
		if (!press) return;
		const moved = Math.hypot(e.clientX - press.x, e.clientY - press.y);
		if (!drag) {
			if (e.pointerType === 'touch') {
				if (moved > 10) {
					clearTimeout(press.timer);
					press = null; // a scroll, not a press
				}
				return;
			}
			if (!selecting || moved < 6) return;
			startDrag(press.f);
			el.setPointerCapture(e.pointerId);
		}
		const f = flatAt(e.clientX, e.clientY);
		if (f >= 0) extendDrag(f);
	}

	function pointerup() {
		if (press) clearTimeout(press.timer);
		if (drag) {
			// The click that follows a drag or long-press must not toggle again.
			suppressClick = true;
			setTimeout(() => (suppressClick = false), 400);
			// What it marked on the way was a preview, without whatever wasn't loaded: now the whole range.
			for (const [uid, it] of drag.base) {
				if (it) selection.set(uid, it);
				else selection.delete(uid);
			}
			pickRange(drag.from, drag.to, drag.add);
		}
		drag = null;
		press = null;
	}

	async function click(e: MouseEvent, c: Cell) {
		if (suppressClick) {
			suppressClick = false;
			return;
		}
		stop();
		if (!c.it) return;
		const here = endAt(c.f);
		if (e.shiftKey && lastClicked && selecting && flatOf(lastClicked) >= 0) {
			if (!(await pickRange(lastClicked, here))) return;
		} else if (selecting || (e.target as Element).closest('.chk')) toggle(c.it);
		else onopen?.(c.f);
		lastClicked = here;
	}

	// ---- Keyboard -------------------------------------------------------------

	let focusF = $state(-1);
	let wantFocus = false;
	const tabF = $derived(view.cells.some((c) => c.f === focusF) ? focusF : (view.cells.find((c) => c.y + cell > scrollY - top0)?.f ?? -1));

	function vertical(f: number, dir: 1 | -1) {
		const i = search(layout.starts, f);
		const j = f - layout.starts[i];
		const n = sectionCount(sections[i]);
		const col = j % cols;
		if (dir > 0) {
			if (j + cols < n) return f + cols;
			if (Math.floor(j / cols) < Math.floor((n - 1) / cols)) return layout.starts[i] + n - 1;
			if (i + 1 >= sections.length) return -1;
			return layout.starts[i + 1] + Math.min(col, sectionCount(sections[i + 1]) - 1);
		}
		if (j - cols >= 0) return f - cols;
		if (i === 0) return -1;
		const pn = sectionCount(sections[i - 1]);
		return layout.starts[i - 1] + Math.min(Math.floor((pn - 1) / cols) * cols + col, pn - 1);
	}

	function keydown(e: KeyboardEvent) {
		const f = Number((e.target as HTMLElement).dataset?.f);
		if (Number.isNaN(f)) return;
		let t = -1;
		if (e.key === 'ArrowRight') t = f + 1;
		else if (e.key === 'ArrowLeft') t = f - 1;
		else if (e.key === 'ArrowDown') t = vertical(f, 1);
		else if (e.key === 'ArrowUp') t = vertical(f, -1);
		else if (e.key === 'Home') t = 0;
		else if (e.key === 'End') t = layout.total - 1;
		else if (e.key === ' ' || e.key === 'x') {
			const it = itemAt(f);
			stop();
			if (it) toggle(it);
			lastClicked = endAt(f);
			e.preventDefault();
			return;
		} else return;
		e.preventDefault();
		if (t >= 0 && t < layout.total) reveal(t);
	}

	// ---- Scrubber -------------------------------------------------------------

	let trackH = $state(0);
	let hover = $state<number | null>(null);
	let dragging = $state(false);
	let active = $state(false);
	let activeTimer = 0;
	const maxScroll = $derived(Math.max(1, layout.height - vh + STICKY));
	const frac = $derived(Math.min(1, Math.max(0, (scrollY - top0 + STICKY) / maxScroll)));
	const years = $derived.by(() => {
		const out: { year: string; at: number }[] = [];
		let last = '';
		let lastAt = -1;
		for (let i = 0; i < sections.length; i++) {
			const y = sections[i].key.slice(0, 4);
			if (y === last) continue;
			last = y;
			const at = Math.min(1, layout.tops[i] / maxScroll);
			if (lastAt < 0 || (at - lastAt) * trackH > 18) {
				out.push({ year: y, at });
				lastAt = at;
			}
		}
		return out;
	});
	const titleAt = (p: number) => sections[search(layout.tops, p * maxScroll)]?.title ?? '';

	$effect(() => {
		if (!scrubber) return;
		document.documentElement.classList.add('no-scrollbar');
		return () => document.documentElement.classList.remove('no-scrollbar');
	});
	$effect(() => {
		void scrollY;
		active = true;
		clearTimeout(activeTimer);
		activeTimer = window.setTimeout(() => (active = dragging), 1200);
	});

	function scrubTo(e: PointerEvent) {
		const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
		const p = Math.min(1, Math.max(0, (e.clientY - r.top) / r.height));
		hover = p;
		if (dragging) scrollToY(top0 + p * maxScroll - STICKY);
	}

	function scrubKey(e: KeyboardEvent) {
		const i = search(layout.tops, scrollY - top0 + STICKY + 1);
		const year = sections[i]?.key.slice(0, 4);
		let t = -1;
		if (e.key === 'ArrowDown') t = i + 1;
		else if (e.key === 'ArrowUp') t = i - 1;
		else if (e.key === 'PageDown') t = sections.findIndex((s, k) => k > i && s.key.slice(0, 4) !== year);
		else if (e.key === 'PageUp') {
			const prevYear = sections.findLast((s, k) => k < i && s.key.slice(0, 4) !== year)?.key.slice(0, 4);
			t = sections.findIndex((s) => s.key.slice(0, 4) === prevYear);
		} else if (e.key === 'Home') t = 0;
		else if (e.key === 'End') t = sections.length - 1;
		else return;
		e.preventDefault();
		if (t >= 0 && t < sections.length) scrollToY(top0 + layout.tops[t] - STICKY);
	}
</script>

<svelte:window
	onkeydowncapture={(e) => {
		// Escape ends only this: the selection stays, and so does a dialog the grid is in.
		if (e.key !== 'Escape' || !filling) return;
		e.preventDefault();
		e.stopPropagation();
		stop();
	}}
/>

<!-- The cells are the interactive elements; the container only delegates drag-select and arrow keys. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
	bind:this={el}
	bind:clientWidth={width}
	class="grid-root relative select-none"
	class:selecting
	style:height="{layout.height}px"
	role="group"
	aria-label={label}
	onpointerdown={pointerdown}
	onpointermove={pointermove}
	onpointerup={pointerup}
	onpointercancel={pointerup}
	onkeydown={keydown}
	oncontextmenu={(e) => {
		if (press || drag) e.preventDefault();
	}}
>
	{#each view.heads as h (h.s.key)}
		{@const items = h.s.items}
		{@const all = !!items?.length && items.every((it) => selection.has(it.uid))}
		<div class="sec-head absolute inset-x-0 flex items-end gap-2 pb-2 pl-1" style:height="{HEAD}px" style:transform="translateY({h.y}px)">
			<button
				type="button"
				class="sec-chk"
				class:on={all}
				aria-label="{all ? 'Deselect' : 'Select'} all of {h.s.title}"
				disabled={!items}
				onclick={() => selectSection(h.i)}
			>
				<Icon name="check" size={14} />
			</button>
			<h2 class="text-label font-semibold text-text">{h.s.title}</h2>
		</div>
	{/each}

	{#each view.cells as c (c.id)}
		{@const sel = !!c.it && selection.has(c.it.uid)}
		<button
			type="button"
			class="cell"
			class:sel
			data-f={c.f}
			tabindex={c.f === tabF ? 0 : -1}
			aria-label={c.it
				? `${c.it.kind === 'video' ? `Video, ${fmtDuration(c.it.duration_ms)}` : 'Photo'}, ${fmtDate(c.it.taken_at, c.it.tz)}`
				: 'Loading'}
			aria-pressed={selecting && c.it ? sel : undefined}
			style:transform="translate({c.x}px,{c.y}px)"
			style:width="{cell}px"
			style:height="{cell}px"
			onclick={(e) => click(e, c)}
			{@attach (node) => {
				if (c.f === focusF && wantFocus) {
					wantFocus = false;
					node.focus({ preventScroll: true });
				}
			}}
		>
			{#if c.it}
				<span class="inner">
					<Thumb uid={c.it.uid} v={c.it.thumb_v} hash={c.it.thumbhash} load={!fast} />
					{#if c.it.kind === 'video'}
						<span class="badge-r"><Icon name="play" size={11} filled />{fmtDuration(c.it.duration_ms)}</span>
					{/if}
					{#if isFav(c.it)}<span class="badge-l"><Icon name="heart" size={14} filled /></span>{/if}
				</span>
				<span class="chk" aria-hidden="true"><Icon name="check" size={14} /></span>
			{:else}
				<span class="skeleton absolute inset-0"></span>
			{/if}
		</button>
	{/each}
</div>

{#if scrubber && layout.height > vh * 1.5}
	<div
		class="scrub"
		class:active={active || dragging || hover !== null}
		style:top="{Math.max(STICKY + 8, top0 - scrollY)}px"
		bind:clientHeight={trackH}
		role="slider"
		tabindex="0"
		aria-label="Jump to a date"
		aria-orientation="vertical"
		aria-valuemin={0}
		aria-valuemax={100}
		aria-valuenow={Math.round(frac * 100)}
		aria-valuetext={titleAt(frac)}
		onpointerdown={(e) => {
			dragging = true;
			fast = true;
			(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
			scrubTo(e);
		}}
		onpointermove={scrubTo}
		onpointerup={() => {
			dragging = false;
			fast = false;
		}}
		onpointercancel={() => {
			dragging = false;
			fast = false;
		}}
		onpointerleave={() => {
			if (!dragging) hover = null;
		}}
		onkeydown={scrubKey}
	>
		{#each years as y (y.year)}
			<span class="yr" style:top="{y.at * 100}%">{y.year}</span>
		{/each}
		<span class="pos" style:top="{frac * 100}%"></span>
		{#if hover !== null || dragging}
			<span class="bubble" style:top="{(dragging ? frac : (hover ?? 0)) * 100}%">{titleAt(dragging ? frac : (hover ?? 0))}</span>
		{/if}
	</div>
{/if}

<style>
	.grid-root {
		touch-action: pan-y;
		-webkit-touch-callout: none;
		contain: layout size style;
	}
	.cell {
		position: absolute;
		top: 0;
		left: 0;
		padding: 0;
		overflow: hidden;
		background: var(--c-surface2);
		outline-offset: -3px;
		contain: strict;
	}
	.inner {
		position: absolute;
		inset: 0;
		transition:
			transform var(--m-fast) var(--ease-standard),
			border-radius var(--m-fast);
	}
	.cell:hover .inner {
		filter: brightness(1.08);
	}
	.cell:active .inner {
		filter: brightness(0.85);
	}
	.cell.sel .inner {
		transform: scale(0.86);
		border-radius: var(--r-md);
		overflow: hidden;
	}
	.cell.sel {
		background: var(--c-primary-container);
	}
	.badge-r,
	.badge-l {
		position: absolute;
		bottom: 0.25rem;
		display: inline-flex;
		align-items: center;
		gap: 0.2rem;
		padding: 0.05rem 0.35rem;
		border-radius: var(--r-sm);
		font-size: 0.6875rem;
		font-weight: 600;
		color: #fff;
		background: rgb(0 0 0 / 0.5);
	}
	.badge-r {
		right: 0.25rem;
	}
	.badge-l {
		left: 0.25rem;
		background: transparent;
		filter: drop-shadow(0 1px 2px rgb(0 0 0 / 0.6));
	}
	.chk,
	.sec-chk {
		display: grid;
		place-items: center;
		width: 1.5rem;
		height: 1.5rem;
		border-radius: 50%;
		border: 2px solid rgb(255 255 255 / 0.9);
		background: rgb(0 0 0 / 0.25);
		color: transparent;
		transition:
			opacity var(--m-fast),
			background-color var(--m-fast);
	}
	.chk {
		position: absolute;
		top: 0.375rem;
		left: 0.375rem;
		opacity: 0;
	}
	.cell:hover .chk,
	.cell:focus-visible .chk,
	.selecting .chk {
		opacity: 1;
	}
	.chk:hover {
		background: rgb(0 0 0 / 0.5);
	}
	.cell.sel .chk,
	.sec-chk.on {
		background: var(--c-primary);
		border-color: var(--c-primary);
		color: var(--c-on-primary);
	}
	.sec-chk {
		border-color: var(--c-outline-strong);
		background: transparent;
		opacity: 0;
	}
	.sec-head:hover .sec-chk,
	.selecting .sec-chk,
	.sec-chk:focus-visible {
		opacity: 1;
	}
	.sec-chk:hover {
		border-color: var(--c-primary);
	}
	.sec-chk:disabled {
		opacity: 0 !important;
	}
	@media (hover: none) {
		.chk {
			display: none;
		}
		.selecting .chk {
			display: grid;
		}
	}

	.scrub {
		position: fixed;
		z-index: 15;
		right: 0;
		top: 4.5rem;
		bottom: calc(4.75rem + env(safe-area-inset-bottom));
		width: 3.25rem;
		touch-action: none;
		cursor: ns-resize;
	}
	@media (min-width: 768px) {
		.scrub {
			bottom: 1rem;
		}
	}
	.yr {
		position: absolute;
		right: 0.625rem;
		transform: translateY(-50%);
		font-size: 0.6875rem;
		font-weight: 600;
		color: var(--c-text-muted);
		opacity: 0;
		transition: opacity var(--m-base);
		pointer-events: none;
	}
	.pos {
		position: absolute;
		right: 0.25rem;
		width: 0.25rem;
		height: 2.5rem;
		border-radius: var(--r-full);
		background: var(--c-primary);
		transform: translateY(-50%);
		opacity: 0;
		transition: opacity var(--m-base);
		pointer-events: none;
	}
	.scrub.active .yr,
	.scrub.active .pos,
	.scrub:focus-visible .yr,
	.scrub:focus-visible .pos {
		opacity: 1;
	}
	@media (hover: hover) and (min-width: 768px) {
		.yr {
			opacity: 0.75;
		}
		.pos {
			opacity: 0.6;
		}
	}
	.bubble {
		position: absolute;
		right: 3.5rem;
		transform: translateY(-50%);
		padding: 0.375rem 0.75rem;
		border-radius: var(--r-full);
		background: var(--c-surface3);
		border: 1px solid var(--c-outline-strong);
		box-shadow: var(--shadow-overlay);
		font-size: var(--text-label);
		font-weight: 600;
		white-space: nowrap;
		pointer-events: none;
	}
</style>
