<script lang="ts">
	import { goto, invalidateAll } from '$app/navigation';
	import { api, zipUrl } from '#lib/api.ts';
	import { download, downloadItems } from '#lib/actions.ts';
	import { fmtRange, plural } from '#lib/format.ts';
	import { confirmDialog, promptDialog, report, toast } from '#lib/state.svelte.ts';
	import { groupByMonth } from '#lib/timeline.svelte.ts';
	import type { ItemSummary } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Gallery from '#lib/components/Gallery.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import ShareSheet from '#lib/components/ShareSheet.svelte';
	import PhotoPicker from '#lib/components/PhotoPicker.svelte';
	import Thumb from '#lib/components/Thumb.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();
	const album = $derived(data.detail.album);
	const folder = $derived(album.kind === 'folder');
	const sections = $derived(groupByMonth(data.detail.items));
	let shareOpen = $state(false);
	let picking = $state(false);

	const href = (id: string) => `/albums/${encodeURIComponent(id)}`;

	async function act(fn: () => Promise<unknown>, done?: string) {
		try {
			await fn();
			if (done) toast(done);
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	async function rename() {
		const name = await promptDialog({
			title: 'Rename album',
			input: { label: 'Name', value: album.name, hint: folder ? 'This also renames its folder on the PC.' : undefined },
			confirm: 'Rename'
		});
		if (!name || name === album.name) return;
		try {
			const a = await api.patchAlbum(album.id, { name });
			if (a.id !== album.id) await goto(href(a.id), { replace: true });
			else await invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	async function convert() {
		const ok = await confirmDialog(
			folder
				? {
						title: 'Turn into a curated album?',
						body: `The photos move back to their year folders and the “${album.dir}” folder is removed. The album keeps listing them, and no photo is deleted.`,
						confirm: 'Turn into curated'
					}
				: {
						title: 'Turn into a folder album?',
						body: `The ${plural(album.count, 'photo')} move into a new folder named “${album.name}” inside the year folder of the oldest one. Photos in read-only folders stay where they are.`,
						confirm: 'Move into a folder'
					}
		);
		if (!ok) return;
		try {
			const a = await api.convertAlbum(album.id, { to: folder ? 'curated' : 'folder' });
			toast(folder ? 'Now a curated album' : 'Now a folder album');
			await goto(href(a.id), { replace: true });
		} catch (e) {
			report(e);
		}
	}

	async function remove() {
		const ok = await confirmDialog({
			title: `Delete the album “${album.name}”?`,
			body: folder
				? `Its ${plural(album.count, 'photo')} move back to their year folders and the empty “${album.dir}” folder is removed. No photo is deleted.`
				: `The album and its list of ${plural(album.count, 'photo')} go away, and this can't be undone. The photos themselves stay exactly where they are.`,
			confirm: 'Delete album',
			danger: true
		});
		if (!ok) return;
		try {
			await api.deleteAlbum(album.id);
			toast(`Deleted “${album.name}”`);
			await goto('/albums', { replace: true });
		} catch (e) {
			report(e);
		}
	}

	async function unlink() {
		const ok = await confirmDialog({
			title: `Remove “${album.name}” from Albums?`,
			body: 'Only the album goes. The folder and its photos stay exactly as they are, in Files.',
			confirm: 'Remove from Albums',
			danger: true
		});
		if (!ok) return;
		try {
			await api.deleteAlbum(album.id);
			toast(`“${album.name}” is out of Albums`);
			await goto('/albums', { replace: true });
		} catch (e) {
			report(e);
		}
	}

	async function takeOut(items: ItemSummary[], clear: () => void) {
		const ok = await confirmDialog({
			title: `Remove ${plural(items.length, 'photo')} from this album?`,
			body: folder ? 'They move back to their year folders. Nothing is deleted.' : 'They stay in your library. Only the album stops listing them.',
			items: items.map((it) => ({ name: it.path.split('/').pop() ?? it.path, uid: it.uid, v: it.thumb_v })),
			confirm: `Remove ${plural(items.length, 'photo')}`,
			danger: true
		});
		if (!ok) return;
		clear();
		const uids = items.map((i) => i.uid);
		try {
			await api.albumItems(album.id, { remove: uids });
			toast(`Removed ${plural(uids.length, 'photo')} from the album`, {
				ms: 12_000,
				action: { label: 'Undo', run: () => act(() => api.albumItems(album.id, { add: uids }), `Put back ${plural(uids.length, 'photo')}`) }
			});
		} catch (e) {
			report(e);
		}
		await invalidateAll();
	}

	/** All of it as one zip; with albums inside, the folder's own, which has them in folders. */
	function downloadAlbum() {
		if (data.detail.subalbums?.length) download(zipUrl(album.library_id!, album.dir!));
		else downloadItems(data.detail.items, album.name);
	}

	async function addPhotos(items: ItemSummary[]) {
		const have = new Set(data.detail.items.map((i) => i.uid));
		const add = items.filter((i) => !have.has(i.uid)).map((i) => i.uid);
		if (add.length) await act(() => api.albumItems(album.id, { add }), `Added ${plural(add.length, 'photo')}`);
	}
</script>

<PageHeader
	title={album.name}
	subtitle={[plural(album.count, 'item'), fmtRange(album.start, album.end), folder ? `Folder ${album.dir}` : album.owner ? `By ${album.owner}` : '']
		.filter(Boolean)
		.join(' · ')}
	back="/albums"
>
	{#if album.editable}
		<button type="button" class="btn btn-ghost max-sm:px-2.5" onclick={() => (picking = true)} aria-label="Add photos" title="Add photos">
			<Icon name="image-plus" /><span class="max-md:hidden">Add photos</span>
		</button>
	{/if}
	<button type="button" class="icon-btn" aria-label="Share album" title="Share album" onclick={() => (shareOpen = true)}><Icon name="share" /></button>
	{#if album.count}
		<!-- Not on a phone, where it would take what's left of the title's room (a selection downloads there too). -->
		<button type="button" class="icon-btn max-sm:hidden" aria-label="Download album" title="Download album" onclick={downloadAlbum}><Icon name="download" /></button>
	{/if}
	{#if album.editable}
		<button type="button" class="icon-btn" aria-label="Rename" title="Rename" onclick={rename}><Icon name="pencil" /></button>
	{/if}
	{#if album.editable && album.removable}
		<button
			type="button"
			class="icon-btn"
			aria-label={folder ? 'Turn into a curated album' : 'Move into a folder'}
			title={folder ? 'Turn into a curated album' : 'Move into a folder'}
			onclick={convert}
		>
			<Icon name={folder ? 'album' : 'folder-move'} />
		</button>
		<span class="mx-1 h-6 w-px shrink-0 bg-outline" aria-hidden="true"></span>
		<button type="button" class="icon-btn text-danger" aria-label="Delete album" title="Delete album" onclick={remove}><Icon name="trash" /></button>
	{/if}
	{#if album.linked}
		<span class="mx-1 h-6 w-px shrink-0 bg-outline" aria-hidden="true"></span>
		<button type="button" class="icon-btn text-danger" aria-label="Remove from Albums" title="Remove from Albums" onclick={unlink}><Icon name="x-circle" /></button>
	{/if}
</PageHeader>

{#if data.detail.subalbums?.length}
	<section class="px-3 pt-3 sm:px-5" aria-label="Albums inside">
		<h2 class="pb-2 text-label font-semibold text-muted">Albums inside</h2>
		<ul class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-5">
			{#each data.detail.subalbums as s (s.id)}
				<li>
					<a href={href(s.id)} class="sub card block overflow-hidden">
						<span class="block aspect-square bg-surface2">
							{#if s.cover}<Thumb uid={s.cover} v={s.cover_thumb_v} />{:else}<span class="grid size-full place-items-center text-muted"><Icon name="folder" /></span>{/if}
						</span>
						<span class="block truncate px-3 pt-2 font-semibold">{s.name}</span>
						<span class="hint block px-3 pb-2">{plural(s.count, 'item')}</span>
					</a>
				</li>
			{/each}
		</ul>
		{#if data.detail.items.length}<h2 class="pt-5 text-label font-semibold text-muted">Photos and videos here</h2>{/if}
	</section>
{/if}

{#if !data.detail.items.length && !data.detail.subalbums?.length}
	<EmptyState icon="album" title="This album is empty" body={folder ? 'Add photos and they move into this folder.' : 'Add photos from anywhere in your library. They stay where they are.'}>
		{#if album.editable}<button type="button" class="btn btn-primary" onclick={() => (picking = true)}><Icon name="image-plus" size={18} /> Add photos</button>{/if}
	</EmptyState>
{:else}
	<div class="px-0.5 pt-1 sm:px-3">
		<Gallery {sections} label={album.name}>
			{#snippet actions(items, clear)}
				{#if album.editable}
					{#if items.length === 1}
						<button
							type="button"
							class="btn btn-ghost px-2.5 lg:px-3"
							aria-label="Use as cover"
							title="Use as cover"
							onclick={() => {
								clear();
								act(() => api.patchAlbum(album.id, { cover: items[0].uid }), 'Cover changed');
							}}><Icon name="image" /><span class="max-lg:hidden">Use as cover</span></button
						>
					{/if}
					<button
						type="button"
						class="btn btn-ghost px-2.5 lg:px-3"
						aria-label="Remove from album"
						title="Remove from album"
						onclick={() => takeOut(items, clear)}><Icon name="minus" /><span class="max-lg:hidden">Remove</span></button
					>
				{/if}
			{/snippet}
		</Gallery>
	</div>
{/if}

<ShareSheet bind:open={shareOpen} target={{ type: 'album', album_id: album.id }} title={album.name} />
<PhotoPicker bind:open={picking} onpick={addPhotos} />

<style>
	.sub {
		transition: border-color var(--m-fast), background-color var(--m-fast);
	}
	.sub:hover {
		border-color: var(--c-primary);
		background: var(--c-surface2);
	}
	.sub:active {
		transform: scale(0.99);
	}
</style>
