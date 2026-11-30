<script lang="ts">
	import { invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '#lib/api.ts';
	import { ago, basename, daysLeft, dirname, fmtBytes, plural } from '#lib/format.ts';
	import { confirmDialog, report, toast } from '#lib/state.svelte.ts';
	import type { TrashEntry } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();
	const admin = $derived(!!page.data.me?.user.is_admin);
	const entries = $derived([...data.entries].sort((a, b) => b.deleted_at - a.deleted_at));
	const libName = (id: number) => page.data.me?.libraries.find((l) => l.id === id)?.name ?? 'Library';
	let busy = $state<number | null>(null);

	async function restore(t: TrashEntry) {
		busy = t.id;
		try {
			await api.restore(t.id);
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
				<span class="grid size-10 shrink-0 place-items-center rounded-md bg-surface2 text-muted">
					<Icon name={t.is_dir ? 'folder' : 'file'} />
				</span>
				<div class="min-w-0 flex-1">
					<p class="truncate font-semibold">{basename(t.original_path)}</p>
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
