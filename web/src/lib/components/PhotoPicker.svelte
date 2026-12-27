<script lang="ts">
	// Full-screen timeline in pick mode, for choosing photos for an album.
	import { untrack } from 'svelte';
	import { SvelteMap } from 'svelte/reactivity';
	import { api } from '#lib/api.ts';
	import { plural } from '#lib/format.ts';
	import { TimelineSource } from '#lib/timeline.svelte.ts';
	import type { ItemSummary } from '#lib/types.ts';
	import Dialog from '#lib/components/Dialog.svelte';
	import MediaGrid from '#lib/components/MediaGrid.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';

	let {
		open = $bindable(false),
		initial = [],
		onpick
	}: { open?: boolean; initial?: ItemSummary[]; onpick: (items: ItemSummary[]) => void } = $props();

	const tl = new TimelineSource();
	const selection = new SvelteMap<string, ItemSummary>();
	let scroller = $state<HTMLElement | null>(null);
	let grid = $state<ReturnType<typeof MediaGrid>>();
	const filling = $derived(!!grid?.busy());
	let phase = $state<'loading' | 'ready' | 'empty' | 'error'>('loading');
	let err = $state('');

	$effect(() => {
		if (open) untrack(load);
	});

	async function load() {
		selection.clear();
		for (const it of initial) selection.set(it.uid, it);
		phase = 'loading';
		try {
			const { buckets } = await api.buckets({});
			tl.reset(buckets, {});
			phase = buckets.length ? 'ready' : 'empty';
		} catch (e) {
			err = (e as Error).message;
			phase = 'error';
		}
	}
</script>

<Dialog bind:open title="Pick photos" size="full">
	<div class="relative min-h-0 flex-1 overflow-y-auto overscroll-contain px-1" bind:this={scroller}>
		{#if phase === 'loading'}
			<div class="grid place-items-center py-24"><span class="spinner text-primary"></span></div>
		{:else if phase === 'error'}
			<EmptyState icon="wifi-off" tone="error" title="Couldn't load your photos" body={err}>
				<button type="button" class="btn" onclick={load}>Try again</button>
			</EmptyState>
		{:else if phase === 'empty'}
			<EmptyState icon="images" title="No photos yet" body="Photos show up here after a phone backs up or you add a library folder." />
		{:else if scroller}
			<MediaGrid bind:this={grid} sections={tl.sections} onneed={tl.need} load={tl.load} {selection} {scroller} pick label="Pick photos" />
		{/if}
	</div>
	{#snippet footer()}
		<p class="mr-auto self-center text-muted">
			{filling ? 'Loading the photos in between…' : selection.size ? plural(selection.size, 'photo') + ' picked' : 'Tap photos to pick them'}
		</p>
		<button type="button" class="btn btn-ghost" onclick={() => (open = false)}>Cancel</button>
		<button
			type="button"
			class="btn btn-primary"
			disabled={filling}
			onclick={() => {
				onpick([...selection.values()]);
				open = false;
			}}>Done</button
		>
	{/snippet}
</Dialog>
