<script lang="ts">
	import { SvelteSet } from 'svelte/reactivity';
	import { invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '#lib/api.ts';
	import { ago, basename, daysLeft, dirname, fmtBytes, plural } from '#lib/format.ts';
	import { confirmDialog, report, toast } from '#lib/state.svelte.ts';
	import type { TrashEntry } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import Icon from '#lib/components/Icon.svelte';
	import Dialog from '#lib/components/Dialog.svelte';

	let { data } = $props();
	const admin = $derived(!!page.data.me?.user.is_admin);
	const entries = $derived([...data.entries].sort((a, b) => b.deleted_at - a.deleted_at));
	const libName = (id: number) => page.data.me?.libraries.find((l) => l.id === id)?.name ?? 'Library';
	let busy = $state<number | null>(null);
	/** The entry being looked at. */
	let viewing = $state<TrashEntry | null>(null);
	let viewOpen = $state(false);
	/** Entries without a picture (not a photo or video). */
	const noPicture = new SvelteSet<number>();
	const isVideo = (p: string) => /\.(mp4|mov|m4v|3gp|3g2|mkv|webm|avi)$/i.test(p);
	const picture = (t: TrashEntry, size: number) => `/api/v1/trash/${t.id}/preview?size=${size}`;

	function view(t: TrashEntry) {
		viewing = t;
		viewOpen = true;
	}

	async function restore(t: TrashEntry) {
		busy = t.id;
		try {
			await api.restore(t.id);
			viewOpen = false;
			toast(`Restored “${basename(t.original_path)}” to ${dirname(t.original_path) || libName(t.library_id)}`);
			await invalidateAll();
		} catch (e) {
			report(e);
		} finally {
			busy = null;
		}
	}

	async function purge(t: TrashEntry) {
		const ok = await confirmDialog({
			title: `Delete “${basename(t.original_path)}” forever?`,
			body: `It's removed from the drive right away and can't be restored.${t.is_dir ? ' Everything inside the folder goes with it.' : ''} Left alone, it goes by itself when its time runs out.`,
			confirm: 'Delete forever',
			danger: true
		});
		if (!ok) return;
		try {
			await api.purge(t.id);
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}
</script>

<PageHeader title="Trash" subtitle={entries.length ? plural(entries.length, 'item') : undefined} />

{#if !entries.length}
	<EmptyState
		icon="trash"
		title="Trash is empty"
		body="Files you delete in Cloudform wait here, on their own drive, so you can restore them. Each is removed for good when its time runs out."
	/>
{:else}
	<p class="hint px-4 pt-3 sm:px-6">Deleted files wait here on their own drive. Restore puts them back where they were.</p>
	<ul class="px-1 py-2 sm:px-3">
		{#each entries as t (t.id)}
			{@const days = daysLeft(t.purge_at)}
			<li class="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-md px-3 py-3 hover:bg-surface2">
				{#if t.is_dir || noPicture.has(t.id)}
					<span class="grid size-14 shrink-0 place-items-center rounded-md bg-surface2 text-muted">
						<Icon name={t.is_dir ? 'folder' : 'file'} />
					</span>
				{:else}
					<button type="button" class="thumb relative grid size-14 shrink-0 place-items-center overflow-hidden rounded-md bg-surface2" onclick={() => view(t)} aria-label="Look at {basename(t.original_path)}">
						<img src={picture(t, 360)} alt="" loading="lazy" class="size-full object-cover" onerror={() => noPicture.add(t.id)} />
						{#if isVideo(t.original_path)}<span class="absolute text-white drop-shadow"><Icon name="play" size={20} /></span>{/if}
					</button>
				{/if}
				<div class="min-w-0 flex-1">
					{#if t.is_dir || noPicture.has(t.id)}
						<p class="truncate font-semibold">{basename(t.original_path)}</p>
					{:else}
						<button type="button" class="block max-w-full truncate text-left font-semibold hover:underline" onclick={() => view(t)}>{basename(t.original_path)}</button>
					{/if}
					<p class="hint truncate">
						From {libName(t.library_id)}{dirname(t.original_path) ? ` / ${dirname(t.original_path)}` : ''} · {fmtBytes(t.size)} · deleted {ago(t.deleted_at)}
					</p>
				</div>
				<span class="badge {days <= 3 ? 'badge-warn' : ''}">{days === 0 ? 'Goes today' : `${plural(days, 'day')} left`}</span>
				<div class="flex items-center gap-1">
					<button type="button" class="btn btn-sm" disabled={busy === t.id} onclick={() => restore(t)}>
						<Icon name="restore" size={16} /> Restore
					</button>
					{#if admin}
						<span class="mx-2 h-5 w-px bg-outline" aria-hidden="true"></span>
						<button type="button" class="icon-btn h-8 w-8 text-danger" aria-label="Delete {basename(t.original_path)} forever" title="Delete forever" onclick={() => purge(t)}>
							<Icon name="trash" size={16} />
						</button>
					{/if}
				</div>
			</li>
		{/each}
	</ul>
{/if}

<Dialog bind:open={viewOpen} title={viewing ? basename(viewing.original_path) : ''} size="lg" onclose={() => (viewing = null)}>
	{#if viewing}
		{@const t = viewing}
		<div class="overflow-hidden rounded-md bg-black">
			{#if isVideo(t.original_path)}
				<!-- svelte-ignore a11y_media_has_caption -->
				<video src="/api/v1/trash/{t.id}/original" controls autoplay class="max-h-[70vh] w-full"></video>
			{:else}
				<img src={picture(t, 1600)} alt={basename(t.original_path)} class="max-h-[70vh] w-full object-contain" />
			{/if}
		</div>
		<div class="mt-3 flex flex-wrap items-center gap-2">
			<p class="hint min-w-0 flex-1">
				From {libName(t.library_id)}{dirname(t.original_path) ? ` / ${dirname(t.original_path)}` : ''} · deleted {ago(t.deleted_at)}
			</p>
			<button type="button" class="btn btn-primary btn-sm" disabled={busy === t.id} onclick={() => restore(t)}>
				<Icon name="restore" size={16} /> Restore
			</button>
		</div>
	{/if}
</Dialog>

<style>
	.thumb {
		transition: box-shadow var(--m-fast);
	}
	.thumb:hover {
		box-shadow: 0 0 0 2px var(--c-primary);
	}
</style>
