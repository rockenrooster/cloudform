<script lang="ts">
	// Pick a destination folder inside the same library.
	import { untrack } from 'svelte';
	import { api } from '#lib/api.ts';
	import { basename, dirname, joinPath } from '#lib/format.ts';
	import Dialog from '#lib/components/Dialog.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let {
		open = $bindable(false),
		libraryId,
		libraryName,
		start,
		moving,
		onpick
	}: { open?: boolean; libraryId: number; libraryName: string; start: string; moving: string[]; onpick: (dest: string) => void } = $props();

	let path = $state('');
	let dirs = $state.raw<string[] | null>(null);
	let err = $state('');
	const inside = (p: string) => moving.some((m) => p === m || p.startsWith(m + '/'));

	$effect(() => {
		if (open) untrack(() => go(start));
	});

	async function go(p: string) {
		path = p;
		dirs = null;
		err = '';
		try {
			const l = await api.files(libraryId, p);
			dirs = l.entries
				.filter((e) => e.is_dir)
				.map((e) => e.name)
				.sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
		} catch (e) {
			err = (e as Error).message;
		}
	}
</script>

<Dialog bind:open title="Move to" size="sm">
	<div class="space-y-3">
		<div class="flex items-center gap-2">
			<button type="button" class="icon-btn" aria-label="Up one folder" disabled={!path} onclick={() => go(dirname(path))}><Icon name="arrow-left" /></button>
			<p class="min-w-0 flex-1 truncate font-semibold">{path ? basename(path) : libraryName}</p>
		</div>
		{#if err}
			<p class="field-error">{err}</p>
		{:else if !dirs}
			{#each [0, 1, 2] as i (i)}<div class="skeleton h-11 rounded-md"></div>{/each}
		{:else}
			<ul class="-mx-3 max-h-[45dvh] overflow-y-auto">
				{#each dirs as d (d)}
					{@const p = joinPath(path, d)}
					<li>
						<button type="button" class="row-link" disabled={inside(p)} onclick={() => go(p)}>
							<Icon name="folder" class="text-primary" /><span class="min-w-0 flex-1 truncate">{d}</span>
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
			disabled={path === start || inside(path) || !!err}
			onclick={() => {
				onpick(path);
				open = false;
			}}>Move here</button
		>
	{/snippet}
</Dialog>
