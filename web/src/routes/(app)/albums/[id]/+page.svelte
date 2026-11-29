<script lang="ts">
	import { goto, invalidateAll } from '$app/navigation';
	import { api } from '#lib/api.ts';
	import { fmtRange, plural } from '#lib/format.ts';
	import { confirmDialog, promptDialog, report, toast } from '#lib/state.svelte.ts';
	import { groupByMonth } from '#lib/timeline.svelte.ts';
	import type { ItemSummary } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Gallery from '#lib/components/Gallery.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import ShareSheet from '#lib/components/ShareSheet.svelte';
	import PhotoPicker from '#lib/components/PhotoPicker.svelte';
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
			title: `Delete “${album.name}”?`,
			body: folder
				? `Its photos move back to their year folders and the empty “${album.dir}” folder is removed. No photo is deleted.`
				: 'Only the album goes away. Its photos stay exactly where they are.',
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

	async function takeOut(items: ItemSummary[], clear: () => void) {
		if (
			folder &&
			!(await confirmDialog({
				title: `Move ${plural(items.length, 'photo')} out of this album?`,
				body: 'They move back to their year folders. Nothing is deleted.',
				confirm: 'Move out'
			}))
		)
			return;
		clear();
		await act(() => api.albumItems(album.id, { remove: items.map((i) => i.uid) }), `Removed ${plural(items.length, 'photo')}`);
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
	{#if album.editable}
		<button type="button" class="icon-btn" aria-label="Rename" title="Rename" onclick={rename}><Icon name="pencil" /></button>
		<button
			type="button"
			class="icon-btn"
			aria-label={folder ? 'Turn into a curated album' : 'Move into a folder'}
			title={folder ? 'Turn into a curated album' : 'Move into a folder'}
			onclick={convert}
		>
			<Icon name={folder ? 'album' : 'folder-move'} />
		</button>
		<button type="button" class="icon-btn text-danger" aria-label="Delete album" title="Delete album" onclick={remove}><Icon name="trash" /></button>
	{/if}
</PageHeader>

{#if !data.detail.items.length}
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
