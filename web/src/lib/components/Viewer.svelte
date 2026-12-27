<script lang="ts">
	// PhotoSwipe over the grid: grows from the cell, swipe/arrow navigation, zoom, videos from the
	// original, and our own chrome (top bar, info panel, share/album dialogs) portaled into its root
	// so PhotoSwipe's focus trap keeps working.
	import 'photoswipe/style.css';
	import { untrack } from 'svelte';
	import { MediaQuery } from 'svelte/reactivity';
	import { goto, pushState } from '$app/navigation';
	import { page } from '$app/state';
	import type PhotoSwipe from 'photoswipe';
	import type { SlideData } from 'photoswipe';
	import { api, originalUrl, previewSize, previewUrl, thumbUrl } from '#lib/api.ts';
	import { canRotate, isWritable, rotate, setFavorite, trashItems } from '#lib/actions.ts';
	import { basename, dirname, encPath, fmtBytes, fmtDate, fmtDuration, fmtTz, plural } from '#lib/format.ts';
	import { isFav, latest, report } from '#lib/state.svelte.ts';
	import type { AlbumSummary, ItemDetail, ItemSummary } from '#lib/types.ts';
	import Icon from '#lib/components/Icon.svelte';
	import ShareSheet from '#lib/components/ShareSheet.svelte';
	import AddToAlbum from '#lib/components/AddToAlbum.svelte';

	let {
		count,
		itemAt,
		need,
		cellEl,
		onclose,
		refresh
	}: {
		count: number;
		itemAt: (f: number) => ItemSummary | undefined;
		/** Ask the page to load the section holding flat index `f`. */
		need?: (f: number) => void;
		/** Grid cell for the zoom animation, when rendered. */
		cellEl?: (f: number) => HTMLElement | null;
		onclose?: (f: number) => void;
		/** Changes whenever sections load, so pending slides can fill in. */
		refresh?: unknown;
	} = $props();

	let pswp = $state.raw<PhotoSwipe | null>(null);
	let root = $state.raw<HTMLElement | null>(null);
	let index = $state(0);
	let info = $state(false);
	let shareOpen = $state(false);
	let albumOpen = $state(false);
	let detail = $state.raw<ItemDetail | null>(null);
	let albums = $state.raw<AlbumSummary[] | null>(null);
	let originals = $state(new Set<string>());
	let pushed = false;
	let size = 1600;
	const wide = new MediaQuery('(min-width: 900px)');
	const WEB_IMAGES = ['image/jpeg', 'image/png', 'image/webp', 'image/gif', 'image/avif'];

	/** Item `i` as it is now (turned here since its page loaded, say). */
	const at = (i: number) => {
		const it = itemAt(i);
		return it && latest(it);
	};

	const current = $derived.by(() => {
		void refresh;
		return pswp ? at(index) : undefined;
	});

	const pending = '<div class="cf-pending"><span class="spinner"></span></div>';

	/** What a photo's slide shows: the preview, or the original once asked for. */
	const imageSrc = (it: ItemSummary) => (originals.has(it.uid) ? originalUrl(it.uid, false, it.thumb_v) : previewUrl(it.uid, size, it.thumb_v));

	function slide(i: number): SlideData {
		const it = at(i);
		if (!it) {
			need?.(i);
			return { html: pending, pending: true, width: innerWidth, height: innerHeight };
		}
		const base = { uid: it.uid, v: it.thumb_v, width: it.width || 1600, height: it.height || 1200, alt: basename(it.path), thumbCropped: true };
		if (it.kind === 'video') return { ...base, type: 'video', poster: previewUrl(it.uid, size, it.thumb_v) };
		return { ...base, src: imageSrc(it), msrc: thumbUrl(it.uid, it.thumb_v) };
	}

	function videoElement(data: SlideData) {
		const wrap = document.createElement('div');
		wrap.className = 'pswp__content cf-video';
		const v = document.createElement('video');
		Object.assign(v, { src: originalUrl(data.uid, false, data.v), poster: data.poster, controls: true, playsInline: true, preload: 'metadata' });
		v.onerror = () => {
			const box = document.createElement('div');
			box.className = 'cf-video-error';
			const p = document.createElement('p');
			p.textContent = "This video can't play in this browser. Download it to watch it in full quality.";
			const a = Object.assign(document.createElement('a'), { className: 'btn btn-primary', href: originalUrl(data.uid, true), download: '', textContent: 'Download video' });
			box.append(p, a);
			wrap.replaceChildren(box);
		};
		wrap.append(v);
		return wrap;
	}

	export async function open(f: number) {
		if (pswp) return;
		const { default: PS } = await import('photoswipe');
		size = previewSize();
		const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
		const p = new PS({
			index: f,
			bgOpacity: 1,
			spacing: 0.08,
			showHideAnimationType: reduce ? 'none' : 'zoom',
			showAnimationDuration: 260,
			hideAnimationDuration: 220,
			zoom: false,
			close: false,
			counter: false,
			preload: [1, 2],
			errorMsg: "This photo couldn't load. Check your connection and try again.",
			arrowPrevTitle: 'Previous',
			arrowNextTitle: 'Next',
			mainClass: 'cf-pswp',
			paddingFn: (vp) => ({ top: 0, bottom: 0, left: 0, right: info && vp.x >= 900 ? 360 : 0 })
		});
		p.addFilter('numItems', () => count);
		p.addFilter('itemData', (_d, i) => slide(i));
		p.addFilter('thumbEl', (el, _d, i) => (cellEl?.(i) ?? el) as HTMLElement);
		p.addFilter('placeholderSrc', (src, content) => content.data.msrc || src);
		p.on('contentLoad', (e) => {
			if (e.content.type !== 'video') return;
			e.preventDefault();
			e.content.element = videoElement(e.content.data);
		});
		p.on('contentActivate', ({ content }) => content.element?.querySelector('video')?.play().catch(() => {}));
		p.on('contentDeactivate', ({ content }) => content.element?.querySelector('video')?.pause());
		p.on('change', () => {
			// Turns of the photo left behind go now rather than after their pause.
			const was = at(index)?.uid;
			if (was && was !== at(p.currIndex)?.uid) send(was);
			index = p.currIndex;
			for (const d of [-2, 2, 4]) if (!itemAt(p.currIndex + d)) need?.(p.currIndex + d);
		});
		// Leave video controls, our chrome and dialogs to the browser.
		p.on('pointerDown', (e) => {
			const v = (e.originalEvent.target as Element).closest?.('video');
			if (!v) return;
			const r = v.getBoundingClientRect();
			if (e.originalEvent.clientY > r.bottom - Math.max(64, r.height * 0.25)) e.preventDefault();
		});
		p.on('keydown', (e) => {
			const t = e.originalEvent.target as Element;
			if (t?.closest?.('dialog, input, textarea, select')) return e.preventDefault();
			const k = e.originalEvent;
			if (k.ctrlKey || k.metaKey || k.altKey) return;
			if (k.key === 'i') {
				e.preventDefault();
				toggleInfo();
			} else if (k.key.toLowerCase() === 'r') {
				e.preventDefault();
				turn(k.shiftKey ? -1 : 1);
			}
		});
		p.on('wheel', (e) => {
			if ((e.originalEvent.target as Element).closest?.('.cf-info')) e.preventDefault();
		});
		p.on('close', () => {
			onclose?.(p.currIndex);
			if (pushed) {
				pushed = false;
				history.back();
			}
		});
		p.on('destroy', () => {
			for (const uid of [...turns.keys()]) send(uid);
			pswp = null;
			root = null;
			info = false;
			detail = null;
		});
		index = f;
		p.init();
		pswp = p;
		root = p.element ?? null;
		pushed = true;
		pushState('', { viewer: true });
	}

	// Back button closes the viewer.
	$effect(() => {
		if (!page.state.viewer && pushed) {
			pushed = false;
			untrack(() => pswp)?.close();
		}
	});

	// Fill in slides that were waiting for their month to load.
	$effect(() => {
		void refresh;
		const p = untrack(() => pswp);
		if (!p) return;
		for (const h of p.mainScroll.itemHolders) {
			const s = h.slide;
			if (s?.data.pending && itemAt(s.index)) p.refreshSlideContent(s.index);
		}
	});

	$effect(() => () => untrack(() => pswp)?.destroy());
	$effect(() => {
		root?.classList.toggle('cf-info-open', info && wide.current);
	});

	// ---- Info panel -----------------------------------------------------------

	function toggleInfo() {
		info = !info;
		setTimeout(() => pswp?.updateSize(true));
	}

	$effect(() => {
		const uid = current?.uid;
		if (!info || !uid) return;
		untrack(() => {
			if (detail?.item.uid === uid) return;
			detail = null;
			api.item(uid).then((d) => {
				if (current?.uid === uid) detail = d;
			}, () => {});
			if (!albums) api.albums().then((a) => (albums = a), () => {});
		});
	});

	const dateSource: Record<string, string> = {
		exif: 'From the camera',
		video: 'From the video',
		filename: 'From the file name',
		file: "From the file's date"
	};

	/** Leave the viewer for another page without leaving a dead history entry behind. */
	function leaveTo(href: string) {
		pushed = false;
		pswp?.destroy();
		goto(href, { replace: true });
	}

	/** Moves what's shown to the Trash, once that's confirmed, and goes back to the grid. */
	async function trash() {
		if (!current) return;
		await trashItems([current], async (went) => {
			const p = pswp;
			if (!went.length || !p) return;
			// Its place in the grid is about to be another photo's: it fades instead of flying there.
			if (p.options.showHideAnimationType === 'zoom') p.options.showHideAnimationType = 'fade';
			// Closing takes a step back in the history, and a page that's read again before that step is over stays as it was.
			const back = pushed && new Promise((over) => addEventListener('popstate', over, { once: true }));
			p.close();
			await back;
		});
	}

	function original() {
		if (!current || !pswp) return;
		originals = new Set([...originals, current.uid]);
		pswp.refreshSlideContent(index);
	}

	// ---- Turning --------------------------------------------------------------
	// A press turns the picture on screen at once; presses in a row add up, and the PC is asked
	// once they stop, for the total. Its answer (the turned file's new preview) then takes over.

	/** Per item being turned: degrees shown on screen (relative to its slide as loaded), and
	 * quarter turns not sent yet. */
	type Turn = { it: ItemSummary; shown: number; queued: number; busy: boolean; timer?: ReturnType<typeof setTimeout> };
	const turns = new Map<string, Turn>();

	function turn(by: 1 | -1) {
		const it = current;
		if (!it || !canRotate(it)) return;
		let t = turns.get(it.uid);
		if (!t) turns.set(it.uid, (t = { it, shown: 0, queued: 0, busy: false }));
		t.shown += 90 * by;
		t.queued += by;
		paint(it.uid, true);
		clearTimeout(t.timer);
		t.timer = setTimeout(() => send(it.uid), 700);
	}

	/** The slide's picture element for `uid`, when it's loaded. */
	function pictureOf(uid: string) {
		for (const h of pswp?.mainScroll.itemHolders ?? []) {
			if (h.slide?.data.uid === uid) return { el: h.slide.content?.element as HTMLElement | undefined, index: h.slide.index };
		}
		return null;
	}

	/** Shows an item's turn on screen, fitted to it. */
	function paint(uid: string, animate: boolean) {
		const el = pictureOf(uid)?.el;
		if (!el || !pswp) return;
		const shown = turns.get(uid)?.shown ?? 0;
		const odd = Math.abs(shown / 90) % 2 === 1;
		const { x, y } = pswp.viewportSize;
		const s = odd ? Math.min(x / el.offsetHeight, y / el.offsetWidth) : 1;
		el.style.transition = animate ? 'transform 220ms var(--ease-standard, ease)' : 'none';
		el.style.transform = shown % 360 ? `rotate(${shown}deg) scale(${s})` : '';
	}

	async function send(uid: string) {
		const t = turns.get(uid);
		if (!t || t.busy) return;
		clearTimeout(t.timer);
		const q = ((t.queued % 4) + 4) % 4;
		if (q === 0) {
			// Round to where it started: nothing to change.
			turns.delete(uid);
			paint(uid, false);
			return;
		}
		t.busy = true;
		t.queued -= q;
		try {
			t.it = await rotate(t.it, q * 90);
			// The new picture, fetched before it replaces the turned old one (no flash).
			if (t.it.kind === 'image') {
				const img = new Image();
				img.src = imageSrc(t.it);
				await img.decode().catch(() => {});
			}
			t.shown -= q * 90;
			const p = pictureOf(uid);
			if (p) pswp?.refreshSlideContent(p.index);
			paint(uid, false);
		} catch (e) {
			report(e);
			t.shown = 0;
			t.queued = 0;
			paint(uid, true);
		} finally {
			t.busy = false;
		}
		if (t.queued) send(uid);
		else if (t.shown % 360 === 0) turns.delete(uid);
	}

	const portal = (target: HTMLElement) => (node: HTMLElement) => {
		target.append(node);
		return () => node.remove();
	};
</script>

{#if root && current}
	{@const fav = isFav(current)}
	<div class="cf-chrome" {@attach portal(root)}>
		<div class="cf-bar" style:right={info && wide.current ? '360px' : '0'}>
			<button type="button" class="icon-btn" aria-label="Close" onclick={() => pswp?.close()}>
				<Icon name="arrow-left" />
			</button>
			<div class="min-w-0 flex-1 px-1 max-sm:hidden">
				<p class="truncate text-label font-semibold">{fmtDate(current.taken_at, current.tz, true)}</p>
				<p class="truncate text-caption opacity-75">{basename(current.path)}</p>
			</div>
			<span class="flex-1 sm:hidden"></span>
			<button type="button" class="icon-btn" aria-label={fav ? 'Remove from favorites' : 'Add to favorites'} aria-pressed={fav} onclick={() => setFavorite([current], !fav)}>
				<Icon name="heart" filled={fav} class={fav ? 'text-accent' : ''} />
			</button>
			<button type="button" class="icon-btn" aria-label="Share" onclick={() => (shareOpen = true)}><Icon name="share" /></button>
			<button type="button" class="icon-btn" aria-label="Add to album" onclick={() => (albumOpen = true)}><Icon name="image-plus" /></button>
			{#if canRotate(current)}
				<button type="button" class="icon-btn max-xs:hidden" aria-label="Rotate left" title="Rotate left (Shift+R)" onclick={() => turn(-1)}>
					<Icon name="rotate-ccw" />
				</button>
				<button type="button" class="icon-btn" aria-label="Rotate right" title="Rotate right (R)" onclick={() => turn(1)}>
					<Icon name="rotate-cw" />
				</button>
			{/if}
			<a class="icon-btn" href={originalUrl(current.uid, true, current.thumb_v)} download aria-label="Download original"><Icon name="download" /></a>
			{#if current.kind === 'image' && WEB_IMAGES.includes(current.mime) && !originals.has(current.uid)}
				<button type="button" class="icon-btn max-xs:hidden" aria-label="Show the original" title="Show the original" onclick={original}>
					<Icon name="expand" />
				</button>
			{/if}
			<button type="button" class="icon-btn" aria-label="Details" title="Details (I)" aria-pressed={info} onclick={toggleInfo}>
				<Icon name="info" />
			</button>
			{#if isWritable(current.library_id)}
				<span class="mx-1 h-6 w-px shrink-0 bg-white/40" aria-hidden="true"></span>
				<button type="button" class="icon-btn" aria-label="Move to Trash" title="Move to Trash" onclick={trash}>
					<Icon name="trash" />
				</button>
			{/if}
		</div>

		{#if info}
			<aside class="cf-info" class:wide={wide.current} aria-label="Details">
				<header class="flex items-center gap-2 px-5 pt-4 pb-2">
					<h2 class="text-title flex-1">Details</h2>
					<button type="button" class="icon-btn -mr-2" aria-label="Close details" onclick={toggleInfo}><Icon name="x" /></button>
				</header>
				<dl class="space-y-4 px-5 pb-6">
					<div class="row">
						<Icon name="calendar" class="text-muted" />
						<div>
							<dt class="sr-only">Taken</dt>
							<dd>{fmtDate(current.taken_at, current.tz, true)}</dd>
							<dd class="hint">
								{[fmtTz(current.tz), detail ? dateSource[detail.date_source] : ''].filter(Boolean).join(' · ')}
							</dd>
						</div>
					</div>
					<div class="row">
						<Icon name={current.kind === 'video' ? 'video' : 'image'} class="text-muted" />
						<div class="min-w-0">
							<dt class="sr-only">File</dt>
							<dd class="break-all">{basename(current.path)}</dd>
							<dd class="hint">
								{current.width} × {current.height}{current.kind === 'image'
									? ` · ${((current.width * current.height) / 1e6).toFixed(1)} MP`
									: ` · ${fmtDuration(current.duration_ms)}`} · {fmtBytes(current.size)}
							</dd>
						</div>
					</div>
					{#if !detail}
						<div class="skeleton h-10 rounded-md"></div>
						<div class="skeleton h-10 rounded-md"></div>
					{:else}
						{#if detail.camera}
							<div class="row">
								<Icon name="camera" class="text-muted" />
								<div><dt class="sr-only">Camera</dt><dd>{detail.camera}</dd></div>
							</div>
						{/if}
						{#if detail.lat != null && detail.lon != null}
							<div class="row">
								<Icon name="pin" class="text-muted" />
								<div>
									<dt class="sr-only">Place</dt>
									<dd>{detail.lat.toFixed(5)}, {detail.lon.toFixed(5)}</dd>
									<dd>
										<a
											class="text-label font-semibold text-primary hover:underline"
											href="https://www.openstreetmap.org/?mlat={detail.lat}&mlon={detail.lon}#map=15/{detail.lat}/{detail.lon}"
											target="_blank"
											rel="noopener noreferrer">Open in a map <Icon name="external" size={12} class="inline" /></a
										>
									</dd>
								</div>
							</div>
						{/if}
						<div class="row">
							<Icon name="folder" class="text-muted" />
							<div class="min-w-0">
								<dt class="sr-only">Folder</dt>
								<dd>
									<a
										class="font-semibold text-primary hover:underline"
										href="/files/{current.library_id}/{encPath(dirname(current.path))}"
										onclick={(e) => {
											e.preventDefault();
											leaveTo(e.currentTarget.getAttribute('href')!);
										}}>{detail.library_name}{dirname(current.path) ? ' / ' + dirname(current.path) : ''}</a
									>
								</dd>
							</div>
						</div>
						{#if detail.origin_device_name}
							<div class="row">
								<Icon name="phone" class="text-muted" />
								<div><dt class="sr-only">Device</dt><dd>Backed up from {detail.origin_device_name}</dd></div>
							</div>
						{/if}
						{#if detail.album_ids.length}
							<div class="row">
								<Icon name="album" class="text-muted" />
								<div>
									<dt>{plural(detail.album_ids.length, 'album')}</dt>
									{#each detail.album_ids as id (id)}
										<dd>
											<a
												class="text-primary hover:underline"
												href="/albums/{encodeURIComponent(id)}"
												onclick={(e) => {
													e.preventDefault();
													leaveTo(e.currentTarget.getAttribute('href')!);
												}}>{albums?.find((a) => a.id === id)?.name ?? 'Album'}</a
											>
										</dd>
									{/each}
								</div>
							</div>
						{/if}
					{/if}
				</dl>
			</aside>
		{/if}

		<ShareSheet bind:open={shareOpen} target={{ type: 'items', uids: [current.uid] }} />
		<AddToAlbum bind:open={albumOpen} items={[current]} />
	</div>
{/if}

<style>
	:global(.cf-pswp) {
		--pswp-bg: #000;
		--pswp-placeholder-bg: #111;
		--pswp-root-z-index: 100;
		--pswp-icon-color: #fff;
		--pswp-icon-color-secondary: #000;
		--pswp-icon-stroke-color: #000;
		--pswp-error-text-color: #fff;
	}
	:global(.cf-pswp .pswp__button--arrow) {
		width: 4rem;
	}
	:global(.cf-pswp .pswp__button--arrow:hover .pswp__icn) {
		opacity: 1;
	}
	:global(.cf-info-open .pswp__button--arrow--next) {
		right: 360px;
	}
	:global(.cf-pending) {
		display: grid;
		place-items: center;
		width: 100%;
		height: 100%;
		color: #fff;
	}
	:global(.cf-video video) {
		width: 100%;
		height: 100%;
		object-fit: contain;
		background: #000;
	}
	:global(.cf-video-error) {
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		gap: 1rem;
		height: 100%;
		padding: 2rem;
		color: #fff;
		text-align: center;
		background: #111;
	}
	.cf-chrome {
		color: #fff;
	}
	.cf-bar {
		position: absolute;
		top: 0;
		left: 0;
		z-index: 20;
		display: flex;
		align-items: center;
		gap: 0.125rem;
		padding: max(0.5rem, env(safe-area-inset-top)) 0.5rem 1.5rem;
		background: linear-gradient(rgb(0 0 0 / 0.6), transparent);
		opacity: 0;
		pointer-events: none;
		transition: opacity var(--m-base);
	}
	:global(.pswp--ui-visible) .cf-bar {
		opacity: 1;
		pointer-events: auto;
	}
	.cf-info {
		position: absolute;
		z-index: 30;
		inset: auto 0 0 0;
		max-height: 60%;
		overflow-y: auto;
		overscroll-behavior: contain;
		background: var(--c-surface);
		color: var(--c-text);
		border-radius: var(--r-xl) var(--r-xl) 0 0;
		box-shadow: var(--shadow-overlay);
		animation: info-up var(--m-base) var(--ease-emphasized);
	}
	.cf-info.wide {
		inset: 0 0 0 auto;
		width: 360px;
		max-height: none;
		border-radius: 0;
		animation-name: info-in;
	}
	.row {
		display: flex;
		gap: 0.875rem;
		align-items: flex-start;
	}
	@keyframes info-up {
		from {
			transform: translateY(100%);
		}
	}
	@keyframes info-in {
		from {
			transform: translateX(100%);
		}
	}
</style>
