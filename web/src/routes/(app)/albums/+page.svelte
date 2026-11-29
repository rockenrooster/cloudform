<script lang="ts">
	import { fmtRange, plural } from '#lib/format.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import CreateAlbum from '#lib/components/CreateAlbum.svelte';
	import Thumb from '#lib/components/Thumb.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();
	let creating = $state(false);
	let kind = $state<'all' | 'curated' | 'folder'>('all');
	const shown = $derived(
		data.albums.filter((a) => kind === 'all' || a.kind === kind).sort((a, b) => (b.end ?? 0) - (a.end ?? 0))
	);
</script>

<PageHeader title="Albums" subtitle={plural(data.albums.length, 'album')}>
	<button type="button" class="btn btn-primary" onclick={() => (creating = true)}><Icon name="plus" size={18} /> New album</button>
	{#snippet below()}
		{#if data.albums.length}
			<div class="flex gap-1.5 px-3 pb-2.5 sm:px-5" role="group" aria-label="Show">
				<button type="button" class="chip" aria-pressed={kind === 'all'} onclick={() => (kind = 'all')}>All</button>
				<button type="button" class="chip" aria-pressed={kind === 'curated'} onclick={() => (kind = 'curated')}>Curated</button>
				<button type="button" class="chip" aria-pressed={kind === 'folder'} onclick={() => (kind = 'folder')}><Icon name="folder" size={14} /> Folders</button>
			</div>
		{/if}
	{/snippet}
</PageHeader>

{#if !data.albums.length}
	<EmptyState
		icon="album"
		title="No albums yet"
		body="Albums gather photos from anywhere in your library. Curated albums leave files where they are; folder albums are real folders, so they also show up in Explorer."
	>
		<button type="button" class="btn btn-primary" onclick={() => (creating = true)}><Icon name="plus" size={18} /> New album</button>
	</EmptyState>
{:else}
	<ul class="grid grid-cols-[repeat(auto-fill,minmax(10rem,1fr))] gap-x-3 gap-y-5 px-3 py-4 sm:grid-cols-[repeat(auto-fill,minmax(12rem,1fr))] sm:px-5">
		{#each shown as a (a.id)}
			<li>
				<a href="/albums/{encodeURIComponent(a.id)}" class="album group block rounded-lg">
					<span class="relative block aspect-square overflow-hidden rounded-lg bg-surface2">
						{#if a.cover}
							<Thumb uid={a.cover} v={a.cover_thumb_v} class="transition-transform duration-200 group-hover:scale-[1.03]" />
						{:else}
							<span class="grid h-full place-items-center text-faint"><Icon name="album" size={36} /></span>
						{/if}
						{#if a.kind === 'folder'}
							<span class="absolute top-2 left-2 inline-flex items-center gap-1 rounded-md bg-black/55 px-1.5 py-0.5 text-caption font-semibold text-white">
								<Icon name="folder" size={12} /> Folder
							</span>
						{/if}
					</span>
					<span class="mt-2 block truncate font-semibold">{a.name}</span>
					<span class="hint block truncate">{[plural(a.count, 'item'), fmtRange(a.start, a.end)].filter(Boolean).join(' · ')}</span>
				</a>
			</li>
		{:else}
			<li class="col-span-full"><p class="py-10 text-center text-muted">No {kind === 'folder' ? 'folder' : 'curated'} albums yet.</p></li>
		{/each}
	</ul>
{/if}

<CreateAlbum bind:open={creating} />

<style>
	.album:hover .font-semibold {
		color: var(--c-primary);
	}
	.album:active {
		transform: scale(0.98);
	}
</style>
