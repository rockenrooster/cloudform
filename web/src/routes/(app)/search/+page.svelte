<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { encPath, fmtNum, plural } from '#lib/format.ts';
	import { groupByMonth } from '#lib/timeline.svelte.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Gallery from '#lib/components/Gallery.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import Icon from '#lib/components/Icon.svelte';
	import { _LIMIT as LIMIT } from './+page.ts';

	let { data } = $props();
	let q = $state('');
	let from = $state('');
	let to = $state('');
	let kind = $state('');
	$effect.pre(() => {
		({ q, from, to, kind } = data.query);
	});

	const r = $derived(data.results);
	const sections = $derived(r ? groupByMonth(r.items) : []);
	const libName = (id: number) => page.data.me?.libraries.find((l) => l.id === id)?.name ?? 'Library';

	function submit(e?: SubmitEvent) {
		e?.preventDefault();
		const p = new URLSearchParams();
		if (q.trim()) p.set('q', q.trim());
		if (from) p.set('from', from);
		if (to) p.set('to', to);
		if (kind) p.set('kind', kind);
		goto(`/search${p.size ? '?' + p : ''}`, { reset: false });
	}
</script>

<PageHeader title="Search" subtitle={r ? plural(r.items.length, 'match', 'matches') : 'By file name, folder and date'}>
	{#snippet below()}
		<form class="space-y-2 px-3 pb-3 sm:px-5" onsubmit={submit} role="search">
			<div class="relative">
				<Icon name="search" class="pointer-events-none absolute top-3 left-3.5 text-muted" />
				<!-- svelte-ignore a11y_autofocus -->
				<input
					class="input pl-11"
					type="search"
					bind:value={q}
					placeholder="Names, folders or dates, like Beach trip 2024 or July 2023"
					aria-label="Search"
					autofocus={!data.results}
				/>
			</div>
			<div class="flex flex-wrap items-center gap-2">
				<label class="flex items-center gap-1.5 text-label text-muted">
					From <input class="input min-h-9 w-auto py-1" type="date" bind:value={from} max={to || undefined} onchange={() => submit()} />
				</label>
				<label class="flex items-center gap-1.5 text-label text-muted">
					To <input class="input min-h-9 w-auto py-1" type="date" bind:value={to} min={from || undefined} onchange={() => submit()} />
				</label>
				<div class="flex gap-1.5" role="group" aria-label="Type">
					{#each [['', 'Everything'], ['image', 'Photos'], ['video', 'Videos']] as [v, label] (v)}
						<button
							type="button"
							class="chip"
							aria-pressed={kind === v}
							onclick={() => {
								kind = v;
								submit();
							}}>{label}</button
						>
					{/each}
				</div>
				{#if q || from || to || kind}
					<button type="button" class="btn btn-ghost btn-sm" onclick={() => goto('/search')}>Clear</button>
				{/if}
			</div>
		</form>
	{/snippet}
</PageHeader>

{#if !r}
	<EmptyState
		icon="search"
		title="Find any photo"
		body="Type part of a file or folder name, a date like 2024, 2024-07 or July 2024, or several words in any order. Searching covers every library folder you can see."
	/>
{:else if !r.items.length && !r.dirs.length}
	<EmptyState icon="search" title="No matches" body="Every word has to fit. Try fewer words, another spelling or a wider date range. Dates work too: 2024, 2024-07 or July 2024." />
{:else}
	<div class="px-0.5 pt-2 sm:px-3">
		{#if r.dirs.length}
			<h2 class="px-2 text-label font-semibold text-muted">Folders</h2>
			<ul class="mb-4 grid gap-1 px-1 sm:grid-cols-2 lg:grid-cols-3">
				{#each r.dirs as d (d.library_id + d.dir)}
					<li>
						<a class="row-link" href="/files/{d.library_id}/{encPath(d.dir)}">
							<Icon name="folder" class="shrink-0 text-primary" />
							<span class="min-w-0 flex-1">
								<span class="block truncate font-semibold">{d.dir}</span>
								<span class="hint block truncate">{libName(d.library_id)} · {plural(d.count, 'item')}</span>
							</span>
						</a>
					</li>
				{/each}
			</ul>
		{/if}
		{#if r.items.length >= LIMIT}
			<p class="hint px-2 pb-2">Showing the newest {fmtNum(LIMIT)}. Narrow the dates to see older matches.</p>
		{/if}
		{#if r.items.length}<Gallery {sections} label="Search results" />{/if}
	</div>
{/if}
