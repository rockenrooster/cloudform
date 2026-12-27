<script lang="ts">
	// Grid + viewer + selection action bar: the photo surface every gallery page shares.
	import type { Snippet } from 'svelte';
	import { SvelteMap } from 'svelte/reactivity';
	import { originalUrl } from '#lib/api.ts';
	import { canRotate, download, isWritable, rotateItems, setFavorite, trashItems } from '#lib/actions.ts';
	import { fmtNum } from '#lib/format.ts';
	import { isFav, latest } from '#lib/state.svelte.ts';
	import { sectionCount, type Section } from '#lib/timeline.svelte.ts';
	import type { ItemSummary } from '#lib/types.ts';
	import MediaGrid from '#lib/components/MediaGrid.svelte';
	import Viewer from '#lib/components/Viewer.svelte';
	import ShareSheet from '#lib/components/ShareSheet.svelte';
	import AddToAlbum from '#lib/components/AddToAlbum.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let {
		sections,
		onneed,
		load,
		needFlat,
		scrubber = false,
		headers = true,
		label = 'Photos',
		actions,
		onselect
	}: {
		sections: Section[];
		onneed?: (keys: string[]) => void;
		/** Loads all of these sections (pages that load as you scroll). */
		load?: (keys: string[], signal: AbortSignal) => Promise<boolean>;
		needFlat?: (f: number) => void;
		scrubber?: boolean;
		headers?: boolean;
		label?: string;
		/** Extra selection actions, e.g. "Remove from album". Gets the items and a clear() callback. */
		actions?: Snippet<[ItemSummary[], () => void]>;
		/** Told how many are selected whenever that changes. */
		onselect?: (n: number) => void;
	} = $props();

	const selection = new SvelteMap<string, ItemSummary>();
	let grid = $state<ReturnType<typeof MediaGrid>>();
	let viewer = $state<ReturnType<typeof Viewer>>();
	let shareOpen = $state(false);
	let albumOpen = $state(false);
	const total = $derived(sections.reduce((n, s) => n + sectionCount(s), 0));
	const selected = $derived([...selection.values()]);
	const allFav = $derived(selected.length > 0 && selected.every(isFav));
	const canDelete = $derived(selected.some((it) => isWritable(it.library_id)));
	const turnable = $derived(selected.some(canRotate));
	let rotating = $state(false);
	async function rotateSelected(degrees: number) {
		rotating = true;
		try {
			await rotateItems(selected.map(latest), degrees);
		} finally {
			rotating = false;
		}
	}
	/** A long range is being loaded; what's selected changes once it's there. */
	const filling = $derived(!!grid?.busy());
	function clear() {
		grid?.stop();
		selection.clear();
	}

	export const zoom = (d: number) => grid?.zoom(d);
	export const clearSelection = clear;

	$effect(() => {
		onselect?.(selection.size);
	});

	// Drop selected items that vanished (deleted, moved out of an album).
	$effect(() => {
		if (!selection.size || !sections.every((s) => s.items)) return;
		const live = new Set(sections.flatMap((s) => s.items!.map((i) => i.uid)));
		for (const uid of selection.keys()) if (!live.has(uid)) selection.delete(uid);
	});
</script>

<svelte:window
	onkeydown={(e) => {
		if (e.key === 'Escape' && selection.size && !document.querySelector('dialog[open], .pswp')) clear();
	}}
/>

{#if selection.size || filling}
	<div class="selbar" role="toolbar" aria-label="Selected items">
		{#if filling}
			<button type="button" class="icon-btn" aria-label="Stop loading" title="Stop loading (Esc)" onclick={() => grid?.stop()}><Icon name="x" /></button>
			<span class="spinner shrink-0"></span>
			<span class="truncate font-semibold" role="status">Loading the photos in between…</span>
		{:else}
			<button type="button" class="icon-btn" aria-label="Clear selection" onclick={clear}><Icon name="x" /></button>
			<span class="font-semibold whitespace-nowrap">{fmtNum(selection.size)} selected</span>
		{/if}
		<span class="flex-1"></span>
		<!-- Nothing acts on half a range. -->
		<fieldset class="contents" disabled={filling}>
			{@render actions?.(selected, clear)}
			<button type="button" class="btn btn-ghost px-2.5 lg:px-3" aria-label="Add to album" title="Add to album" onclick={() => (albumOpen = true)}>
				<Icon name="image-plus" /><span class="max-lg:hidden">Add to album</span>
			</button>
			<button type="button" class="btn btn-ghost px-2.5 lg:px-3" aria-label="Share" title="Share" onclick={() => (shareOpen = true)}>
				<Icon name="share" /><span class="max-lg:hidden">Share</span>
			</button>
			<button
				type="button"
				class="btn btn-ghost px-2.5 lg:px-3"
				aria-label={allFav ? 'Remove from favorites' : 'Add to favorites'}
				title={allFav ? 'Remove from favorites' : 'Add to favorites'}
				onclick={() => setFavorite(selected, !allFav)}
			>
				<Icon name="heart" filled={allFav} /><span class="max-lg:hidden">{allFav ? 'Unfavorite' : 'Favorite'}</span>
			</button>
			{#if turnable}
				<button type="button" class="btn btn-ghost px-2.5" aria-label="Rotate left" title="Rotate left" disabled={rotating} onclick={() => rotateSelected(270)}>
					<Icon name="rotate-ccw" />
				</button>
				<button type="button" class="btn btn-ghost px-2.5" aria-label="Rotate right" title="Rotate right" disabled={rotating} onclick={() => rotateSelected(90)}>
					<Icon name="rotate-cw" />
				</button>
			{/if}
			<button
				type="button"
				class="btn btn-ghost px-2.5 lg:px-3"
				aria-label="Download"
				title="Download originals"
				onclick={() => download(selected.map((it) => originalUrl(it.uid, true, latest(it).thumb_v)))}
			>
				<Icon name="download" /><span class="max-lg:hidden">Download</span>
			</button>
			{#if canDelete}
				<span class="mx-1 h-6 w-px shrink-0 bg-outline lg:mx-2" aria-hidden="true"></span>
				<button
					type="button"
					class="btn btn-ghost px-2.5 text-danger lg:px-3"
					aria-label="Move to Trash"
					title="Move to Trash"
					onclick={async () => {
						if (await trashItems(selected)) clear();
					}}
				>
					<Icon name="trash" /><span class="max-lg:hidden">Delete</span>
				</button>
			{/if}
		</fieldset>
	</div>
{/if}

<div class={scrubber ? 'sm:pr-12' : ''}>
	<MediaGrid
		bind:this={grid}
		{sections}
		{selection}
		{onneed}
		{load}
		{headers}
		{scrubber}
		{label}
		onopen={(f) => viewer?.open(f)}
	/>
</div>

<Viewer
	bind:this={viewer}
	count={total}
	itemAt={(f) => grid?.itemAt(f)}
	need={needFlat}
	cellEl={(f) => grid?.rectOf(f) ?? null}
	onclose={(f) => grid?.reveal(f)}
	refresh={sections}
/>
<ShareSheet bind:open={shareOpen} target={{ type: 'items', uids: selected.map((it) => it.uid) }} />
<AddToAlbum bind:open={albumOpen} items={selected} />

<style>
	.selbar {
		position: fixed;
		z-index: 40;
		top: 0;
		left: var(--nav-w, 0);
		right: 0;
		display: flex;
		align-items: center;
		gap: 0.25rem;
		min-height: 3.5rem;
		padding: env(safe-area-inset-top) 0.5rem 0 0.5rem;
		background: var(--c-primary-container);
		color: var(--c-on-primary-container);
		box-shadow: var(--shadow-card);
		animation: bar-in var(--m-fast) var(--ease-standard);
	}
	@keyframes bar-in {
		from {
			transform: translateY(-100%);
		}
	}
</style>
