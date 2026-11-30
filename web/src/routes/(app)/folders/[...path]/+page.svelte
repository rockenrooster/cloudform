<script lang="ts" module>
	// Remembered while the app is open.
	let sortPref = $state<'name' | 'date'>('name');
</script>

<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '#lib/api.ts';
	import { report, toast } from '#lib/state.svelte.ts';
	import { encPath, fmtDay, plural } from '#lib/format.ts';
	import type { DirSummary } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Gallery from '#lib/components/Gallery.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import ShareSheet from '#lib/components/ShareSheet.svelte';
	import Thumb from '#lib/components/Thumb.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();
	const L = $derived(data.listing);
	const root = $derived(L.library_id == null);
	let shareOpen = $state(false);

	// The root listing returns libraries as dirs; cf-proto has no library_id there yet, so fall back to the name.
	const libOf = (d: DirSummary) => d.library_id ?? page.data.me?.libraries.find((l) => l.name === d.name)?.id;
	const hrefOf = (d: DirSummary) => (root ? `/folders/${libOf(d)}` : `/folders/${L.library_id}/${encPath(d.dir)}`);
	const crumbHref = (dir: string) => `/folders/${L.library_id}${dir ? '/' + encPath(dir) : ''}`;

	const dirs = $derived(
		[...L.dirs].sort((a, b) => (sortPref === 'name' ? a.name.localeCompare(b.name, undefined, { numeric: true }) : (b.latest ?? 0) - (a.latest ?? 0)))
	);
	const items = $derived(
		sortPref === 'name' ? [...L.items].sort((a, b) => a.path.localeCompare(b.path, undefined, { numeric: true })) : L.items
	);
	const sections = $derived(items.length ? [{ key: L.dir || 'root', title: '', count: items.length, items }] : []);
	const title = $derived(root ? 'Folders' : (L.crumbs.at(-1)?.name ?? 'Folder'));
	const back = $derived(root ? undefined : L.crumbs.length > 1 ? crumbHref(L.crumbs.at(-2)!.dir) : '/folders');

	/** Shows this folder in Albums as it is; its subfolders become sub-albums. Nothing on the PC changes. */
	async function showInAlbums() {
		try {
			const a = await api.linkFolder({ library_id: L.library_id!, dir: L.dir });
			toast(`“${a.name}” is in Albums now`, { action: { label: 'Open', run: () => goto(`/albums/${encodeURIComponent(a.id)}`) } });
		} catch (e) {
			report(e);
		}
	}
</script>

<PageHeader
	{title}
	subtitle={root ? 'Your library folders, as they are on the PC' : [plural(dirs.length, 'folder'), plural(items.length, 'item')].join(' · ')}
	{back}
>
	<div class="flex rounded-full border border-outline-strong p-0.5" role="group" aria-label="Sort by">
		<button type="button" class="chip min-h-7 border-0" aria-pressed={sortPref === 'name'} onclick={() => (sortPref = 'name')}>Name</button>
		<button type="button" class="chip min-h-7 border-0" aria-pressed={sortPref === 'date'} onclick={() => (sortPref = 'date')}>Date</button>
	</div>
	{#if !root}
		<a class="icon-btn" href="/files/{L.library_id}/{encPath(L.dir)}" aria-label="Open in Files" title="Open in Files"><Icon name="hard-drive" /></a>
		<button type="button" class="icon-btn" aria-label="Show in Albums" title="Show in Albums" onclick={showInAlbums}>
			<Icon name="album" />
		</button>
		<button type="button" class="icon-btn" aria-label="Share this folder" title="Share this folder" onclick={() => (shareOpen = true)}>
			<Icon name="share" />
		</button>
	{/if}
	{#snippet below()}
		{#if !root}
			<nav aria-label="Folder path" class="overflow-x-auto px-3 pb-2 sm:px-5">
				<ol class="flex items-center gap-1 text-label whitespace-nowrap text-muted">
					<li><a class="rounded-sm px-1 hover:text-text hover:underline" href="/folders">Folders</a></li>
					{#each L.crumbs as c, i (c.dir)}
						<li class="flex items-center gap-1">
							<Icon name="chevron-right" size={14} class="text-faint" />
							{#if i === L.crumbs.length - 1}
								<span class="px-1 font-semibold text-text" aria-current="page">{c.name}</span>
							{:else}
								<a class="rounded-sm px-1 hover:text-text hover:underline" href={crumbHref(c.dir)}>{c.name}</a>
							{/if}
						</li>
					{/each}
				</ol>
			</nav>
		{/if}
	{/snippet}
</PageHeader>

<div class="px-3 py-4 sm:px-5">
	{#if dirs.length}
		<ul class="grid grid-cols-[repeat(auto-fill,minmax(9.5rem,1fr))] gap-x-3 gap-y-4 {root ? 'sm:grid-cols-[repeat(auto-fill,minmax(15rem,1fr))]' : ''}">
			{#each dirs as d (d.dir + d.name)}
				<li>
					<a href={hrefOf(d)} class="folder group block rounded-lg">
						<span class="relative block aspect-square overflow-hidden rounded-lg bg-surface2 {root ? 'sm:aspect-[4/3]' : ''}">
							{#if d.cover}
								<Thumb uid={d.cover} v={d.cover_thumb_v} class="transition-transform duration-200 group-hover:scale-[1.03]" />
							{:else}
								<span class="grid h-full place-items-center text-faint"><Icon name={root ? 'hard-drive' : 'folder'} size={36} /></span>
							{/if}
							<span class="absolute top-2 left-2 grid size-8 place-items-center rounded-md bg-black/45 text-white">
								<Icon name={root ? 'hard-drive' : 'folder'} size={16} />
							</span>
						</span>
						<span class="mt-2 block truncate font-semibold">{d.name}</span>
						<span class="hint block truncate">
							{plural(d.count, 'item')}{d.latest ? ` · ${fmtDay(d.latest)}` : ''}
						</span>
					</a>
				</li>
			{/each}
		</ul>
	{/if}

	{#if items.length}
		{#if dirs.length}<h2 class="mt-8 mb-2 text-label font-semibold text-muted">In this folder</h2>{/if}
		<Gallery {sections} headers={false} label="Photos in {title}" />
	{/if}

	{#if !dirs.length && !items.length}
		<EmptyState
			icon="folder"
			title={root ? 'No library folders yet' : 'No photos here'}
			body={root
				? 'An admin adds the folders that hold your photos in Settings → Libraries.'
				: 'This folder has no photos or videos. Other files show up in Files.'}
		>
			{#if root && page.data.me?.user.is_admin}<a class="btn btn-primary" href="/settings/libraries">Add a folder</a>{/if}
			{#if !root}<a class="btn" href="/files/{L.library_id}/{encPath(L.dir)}">Open in Files</a>{/if}
		</EmptyState>
	{/if}
</div>

{#if !root}
	<ShareSheet bind:open={shareOpen} target={{ type: 'folder', library_id: L.library_id!, dir: L.dir }} title={title} />
{/if}

<style>
	.folder:hover .font-semibold {
		color: var(--c-primary);
	}
	.folder:active {
		transform: scale(0.98);
	}
</style>
