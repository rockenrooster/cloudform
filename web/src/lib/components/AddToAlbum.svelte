<script lang="ts">
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { api } from '#lib/api.ts';
	import { plural } from '#lib/format.ts';
	import { report, toast } from '#lib/state.svelte.ts';
	import type { AlbumSummary, ItemSummary } from '#lib/types.ts';
	import Dialog from '#lib/components/Dialog.svelte';
	import Thumb from '#lib/components/Thumb.svelte';
	import Icon from '#lib/components/Icon.svelte';
	import CreateAlbum from '#lib/components/CreateAlbum.svelte';

	let { open = $bindable(false), items }: { open?: boolean; items: ItemSummary[] } = $props();

	let albums = $state.raw<AlbumSummary[] | null>(null);
	let err = $state('');
	let q = $state('');
	let creating = $state(false);
	const shown = $derived((albums ?? []).filter((a) => a.name.toLowerCase().includes(q.trim().toLowerCase())));

	$effect(() => {
		if (open) untrack(load);
	});

	async function load() {
		albums = null;
		err = '';
		q = '';
		try {
			albums = (await api.albums()).filter((a) => a.editable);
		} catch (e) {
			err = (e as Error).message;
		}
	}

	async function add(a: AlbumSummary) {
		open = false;
		const uids = items.map((i) => i.uid);
		// Optimistic: say it's done, and correct it if the server disagrees.
		toast(`Added ${plural(uids.length, 'photo')} to “${a.name}”`, {
			action: { label: 'Open', run: () => goto(`/albums/${encodeURIComponent(a.id)}`) }
		});
		try {
			await api.albumItems(a.id, { add: uids });
		} catch (e) {
			report(e);
		}
	}
</script>

<Dialog bind:open title="Add to album" size="sm">
	<div class="space-y-3">
		<button type="button" class="row-link -mx-3 w-[calc(100%+1.5rem)]" onclick={() => (creating = true)}>
			<span class="grid size-12 place-items-center rounded-md bg-primary-container text-on-primary-container"><Icon name="plus" /></span>
			<span class="font-semibold">New album</span>
		</button>
		{#if albums && albums.length > 6}
			<input class="input" type="search" placeholder="Find an album" aria-label="Find an album" bind:value={q} />
		{/if}
		{#if err}
			<p class="field-error">{err}</p>
			<button type="button" class="btn" onclick={load}>Try again</button>
		{:else if !albums}
			{#each [0, 1, 2] as i (i)}<div class="skeleton h-14 rounded-md"></div>{/each}
		{:else}
			<ul class="-mx-3">
				{#each shown as a (a.id)}
					<li>
						<button type="button" class="row-link" onclick={() => add(a)}>
							<span class="relative size-12 shrink-0 overflow-hidden rounded-md bg-surface3">
								{#if a.cover}<Thumb uid={a.cover} v={a.cover_thumb_v} />{:else}<Icon name="album" class="m-3.5 text-muted" />{/if}
							</span>
							<span class="min-w-0 flex-1">
								<span class="block truncate font-semibold">{a.name}</span>
								<span class="hint">
									{plural(a.count, 'item')}{a.kind === 'folder' ? ' · Folder album: the files move into its folder' : ''}
								</span>
							</span>
						</button>
					</li>
				{:else}
					<li class="hint px-3 py-2">{q ? 'No album has that name.' : 'No albums yet.'}</li>
				{/each}
			</ul>
		{/if}
	</div>
</Dialog>

<CreateAlbum bind:open={creating} {items} oncreated={() => (open = false)} />
