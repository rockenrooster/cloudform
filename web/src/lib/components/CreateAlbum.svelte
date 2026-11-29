<script lang="ts">
	// Name it, pick photos, one "Move into a folder" switch.
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { api } from '#lib/api.ts';
	import { isWritable } from '#lib/actions.ts';
	import { plural } from '#lib/format.ts';
	import { toast } from '#lib/state.svelte.ts';
	import type { AlbumSummary, ItemSummary } from '#lib/types.ts';
	import Dialog from '#lib/components/Dialog.svelte';
	import Thumb from '#lib/components/Thumb.svelte';
	import PhotoPicker from '#lib/components/PhotoPicker.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let {
		open = $bindable(false),
		items = [],
		oncreated
	}: { open?: boolean; items?: ItemSummary[]; oncreated?: (a: AlbumSummary) => void } = $props();

	let name = $state('');
	let move = $state(false);
	let picked = $state.raw<ItemSummary[]>([]);
	let picking = $state(false);
	let busy = $state(false);
	let err = $state('');
	const stuck = $derived(move ? picked.filter((it) => !isWritable(it.library_id)).length : 0);

	$effect(() => {
		if (open)
			untrack(() => {
				name = '';
				move = false;
				err = '';
				picked = [...items];
			});
	});

	async function create(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		err = '';
		try {
			const a = await api.createAlbum({ name: name.trim(), items: picked.map((i) => i.uid), move_into_folder: move });
			open = false;
			toast(`Created “${a.name}”`);
			oncreated?.(a);
			goto(`/albums/${encodeURIComponent(a.id)}`);
		} catch (e) {
			err = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open title="New album" size="sm">
	<form class="space-y-5" onsubmit={create}>
		<label class="block">
			<span class="label">Name</span>
			<!-- svelte-ignore a11y_autofocus -->
			<input class="input" bind:value={name} required maxlength="120" placeholder="Beach trip" autofocus />
		</label>

		<div>
			<div class="mb-2 flex items-center justify-between">
				<span class="label mb-0">Photos</span>
				<button type="button" class="btn btn-sm" onclick={() => (picking = true)}>
					<Icon name="image-plus" size={16} />{picked.length ? 'Change' : 'Pick photos'}
				</button>
			</div>
			{#if picked.length}
				<div class="flex gap-1 overflow-hidden rounded-md">
					{#each picked.slice(0, 6) as it (it.uid)}
						<span class="relative size-12 shrink-0 overflow-hidden rounded-sm">
							<Thumb uid={it.uid} v={it.thumb_v} hash={it.thumbhash} />
						</span>
					{/each}
				</div>
				<p class="hint mt-1">{plural(picked.length, 'photo')}</p>
			{:else}
				<p class="hint">You can also add photos later.</p>
			{/if}
		</div>

		<label class="flex items-start gap-3">
			<span class="min-w-0 flex-1">
				<span class="block font-semibold">Move into a folder</span>
				<span class="hint">
					{move
						? 'The files move into a new folder inside their year folder, like 2026\\Beach trip.'
						: 'Off: photos stay where they are; the album only remembers them.'}
				</span>
			</span>
			<input type="checkbox" role="switch" class="switch" bind:checked={move} />
		</label>
		{#if stuck}
			<p class="hint text-warning">{plural(stuck, 'photo')} {stuck === 1 ? 'is' : 'are'} in a read-only folder and can't move.</p>
		{/if}

		{#if err}<p class="field-error" role="alert">{err}</p>{/if}
		<div class="flex justify-end gap-2">
			<button type="button" class="btn btn-ghost" onclick={() => (open = false)}>Cancel</button>
			<button class="btn btn-primary" disabled={busy || !name.trim()}>{busy ? 'Creating…' : 'Create album'}</button>
		</div>
	</form>
</Dialog>

<PhotoPicker bind:open={picking} initial={picked} onpick={(its) => (picked = its)} />
