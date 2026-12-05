<script lang="ts" module>
	export type ViewFile = { name: string; path: string; size: number; modified_at: number; uid: string | null; video: boolean };
</script>

<script lang="ts">
	// Full-screen viewer for photos and videos browsed in Files: arrows, swipe, Escape, open and
	// download. Photos the gallery knows use its previews; any other picture is drawn on request.
	import { fileOpenUrl, fileThumbUrl, fileUrl, previewSize, previewUrl } from '#lib/api.ts';
	import { fmtBytes } from '#lib/format.ts';
	import Icon from '#lib/components/Icon.svelte';

	let { libraryId, files }: { libraryId: number; files: ViewFile[] } = $props();

	let index = $state(-1);
	let loaded = $state(false);
	let failed = $state(false);
	let closeBtn = $state<HTMLButtonElement>();
	let opener: Element | null = null;
	const cur = $derived(index >= 0 ? files[index] : undefined);
	const size = previewSize();

	const src = (f: ViewFile) => (f.uid ? previewUrl(f.uid, size, f.modified_at) : fileThumbUrl(libraryId, f.path, f.modified_at, size));

	export function open(i: number) {
		opener = document.activeElement;
		index = i;
	}

	function close() {
		index = -1;
		(opener as HTMLElement | null)?.focus?.();
	}

	function go(d: number) {
		if (files.length > 1) index = (index + d + files.length) % files.length;
	}

	// A new picture: show the spinner until it arrives, and fetch its neighbours ahead.
	$effect(() => {
		if (!cur) return;
		loaded = false;
		failed = false;
		for (const d of [1, -1]) {
			const n = files[(index + d + files.length) % files.length];
			if (n && !n.video) new Image().src = src(n);
		}
	});

	// Locks the page behind and moves focus in while open.
	$effect(() => {
		if (!cur) return;
		const prev = document.body.style.overflow;
		document.body.style.overflow = 'hidden';
		closeBtn?.focus();
		return () => {
			document.body.style.overflow = prev;
		};
	});

	// Files that vanish (deleted, moved) close the viewer instead of showing the wrong one.
	$effect(() => {
		if (index >= files.length) index = -1;
	});

	let startX = 0;
	let startY = 0;
	function down(e: PointerEvent) {
		[startX, startY] = [e.clientX, e.clientY];
	}
	function up(e: PointerEvent) {
		const dx = e.clientX - startX;
		if (Math.abs(dx) > 60 && Math.abs(dx) > Math.abs(e.clientY - startY) * 1.5) go(dx < 0 ? 1 : -1);
	}
</script>

<svelte:window
	onkeydown={(e) => {
		if (!cur) return;
		if (e.key === 'Escape') close();
		else if (e.key === 'ArrowRight') go(1);
		else if (e.key === 'ArrowLeft') go(-1);
		else return;
		e.preventDefault();
	}}
/>

{#if cur}
	<div class="viewer" role="dialog" aria-modal="true" aria-label={cur.name}>
		<div class="bar">
			<div class="min-w-0 flex-1">
				<p class="truncate font-semibold">{cur.name}</p>
				<p class="truncate text-label opacity-80">{index + 1} of {files.length} · {fmtBytes(cur.size)}</p>
			</div>
			<a class="vbtn" href={fileOpenUrl(libraryId, cur.path)} target="_blank" rel="noopener" aria-label="Open original in a new tab" title="Open original">
				<Icon name="external" />
			</a>
			<a class="vbtn" href={fileUrl(libraryId, cur.path)} download aria-label="Download" title="Download"><Icon name="download" /></a>
			<button bind:this={closeBtn} type="button" class="vbtn" aria-label="Close" title="Close (Esc)" onclick={close}><Icon name="x" /></button>
		</div>

		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div class="stage" onpointerdown={down} onpointerup={up}>
			{#key cur.path}
				{#if cur.video}
					<!-- svelte-ignore a11y_media_has_caption -->
					<video src={fileOpenUrl(libraryId, cur.path)} poster={src(cur)} controls autoplay playsinline preload="metadata"></video>
				{:else if failed}
					<div class="note">
						<Icon name="image" size={40} />
						<p>This picture can't be shown here.</p>
						<a class="btn" href={fileUrl(libraryId, cur.path)} download>Download it</a>
					</div>
				{:else}
					{#if !loaded}<span class="spinner" aria-hidden="true"></span>{/if}
					<img src={src(cur)} alt={cur.name} class:shown={loaded} onload={() => (loaded = true)} onerror={() => (failed = true)} draggable="false" />
				{/if}
			{/key}
		</div>

		{#if files.length > 1}
			<button type="button" class="vbtn nav prev" aria-label="Previous" title="Previous (←)" onclick={() => go(-1)}><Icon name="chevron-left" /></button>
			<button type="button" class="vbtn nav next" aria-label="Next" title="Next (→)" onclick={() => go(1)}><Icon name="chevron-right" /></button>
		{/if}
	</div>
{/if}

<style>
	.viewer {
		position: fixed;
		inset: 0;
		z-index: 70;
		background: #000;
		color: #fff;
		animation: fade var(--m-fast) var(--ease-standard);
	}
	@keyframes fade {
		from {
			opacity: 0;
		}
	}
	.bar {
		position: absolute;
		z-index: 2;
		inset: 0 0 auto;
		display: flex;
		align-items: center;
		gap: 0.25rem;
		padding: calc(env(safe-area-inset-top) + 0.5rem) 0.75rem 1.5rem;
		background: linear-gradient(#000000b0, transparent);
	}
	.stage {
		position: absolute;
		inset: 0;
		display: grid;
		place-items: center;
		touch-action: pan-y;
	}
	.stage img,
	.stage video {
		max-width: 100%;
		max-height: 100%;
		object-fit: contain;
		user-select: none;
	}
	.stage img {
		opacity: 0;
		transition: opacity var(--m-base) var(--ease-standard);
	}
	.stage img.shown {
		opacity: 1;
	}
	.note {
		display: grid;
		justify-items: center;
		gap: 0.75rem;
		color: #ffffffcc;
	}
	.vbtn {
		display: inline-grid;
		place-items: center;
		width: 2.75rem;
		height: 2.75rem;
		flex: none;
		border-radius: 999px;
		background: #0000008c;
		box-shadow: 0 0 0 1px #ffffff2e;
		color: #fff;
		transition: background-color var(--m-fast);
	}
	.vbtn:hover {
		background: #000000c0;
		box-shadow: 0 0 0 1px #ffffff66;
	}
	.vbtn:active {
		background: #000;
		transform: scale(0.94);
	}
	.vbtn:focus-visible {
		outline: 2px solid #fff;
		outline-offset: 2px;
	}
	.nav {
		position: absolute;
		z-index: 2;
		top: 50%;
		transform: translateY(-50%);
	}
	.nav:active {
		transform: translateY(-50%) scale(0.94);
	}
	.prev {
		left: 0.75rem;
	}
	.next {
		right: 0.75rem;
	}
	.spinner {
		position: absolute;
		width: 2.5rem;
		height: 2.5rem;
		border: 3px solid #ffffff40;
		border-top-color: #fff;
		border-radius: 999px;
		animation: spin 0.8s linear infinite;
	}
	@keyframes spin {
		to {
			transform: rotate(360deg);
		}
	}
</style>
