<script lang="ts">
	// Browse the PC's drives and folders (server-side) to pick a library folder.
	import { untrack } from 'svelte';
	import { api } from '#lib/api.ts';
	import type { BrowseResponse } from '#lib/types.ts';
	import Dialog from '#lib/components/Dialog.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { open = $bindable(false), onpick }: { open?: boolean; onpick: (path: string) => void } = $props();

	let listing = $state.raw<BrowseResponse | null>(null);
	let busy = $state(false);
	let err = $state('');

	$effect(() => {
		if (open) untrack(() => go(''));
	});

	async function go(path: string) {
		busy = true;
		err = '';
		try {
			listing = await api.browse(path);
		} catch (e) {
			err = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open title="Choose a folder on this PC" size="md">
	<div class="space-y-3">
		<p class="truncate rounded-md bg-surface2 px-3 py-2 font-code text-label" title={listing?.path}>
			{listing?.path || 'This PC'}
		</p>
		{#if err}
			<p class="field-error">{err}</p>
			<button type="button" class="btn" onclick={() => go(listing?.path ?? '')}>Try again</button>
		{:else if !listing}
			{#each [0, 1, 2] as i (i)}<div class="skeleton h-11 rounded-md"></div>{/each}
		{:else}
			<ul class="-mx-3 max-h-[45dvh] overflow-y-auto" aria-busy={busy}>
				{#if listing.parent !== null}
					<li>
						<button type="button" class="row-link" onclick={() => go(listing!.parent ?? '')}>
							<Icon name="arrow-left" class="text-muted" /><span>Up one level</span>
						</button>
					</li>
				{/if}
				{#each listing.entries as e (e.path)}
					<li>
						<button type="button" class="row-link" onclick={() => go(e.path)}>
							<Icon name={listing.path ? 'folder' : 'hard-drive'} class="text-primary" />
							<span class="min-w-0 flex-1 truncate">{e.name}</span>
							<Icon name="chevron-right" class="text-faint" />
						</button>
					</li>
				{:else}
					<li class="hint px-3 py-2">No folders inside this one.</li>
				{/each}
			</ul>
		{/if}
	</div>
	{#snippet footer()}
		<button type="button" class="btn btn-ghost" onclick={() => (open = false)}>Cancel</button>
		<button
			type="button"
			class="btn btn-primary"
			disabled={!listing?.path}
			onclick={() => {
				onpick(listing!.path);
				open = false;
			}}>Use this folder</button
		>
	{/snippet}
</Dialog>
