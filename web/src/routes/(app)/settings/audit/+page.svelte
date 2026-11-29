<script lang="ts">
	import { fmtDateTime, fmtNum } from '#lib/format.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();
	let q = $state('');
	const shown = $derived.by(() => {
		const s = q.trim().toLowerCase();
		return s ? data.entries.filter((e) => [e.action, e.user ?? '', e.ip, e.detail].some((v) => v.toLowerCase().includes(s))) : data.entries;
	});
	const bad = (action: string) => /fail|denied|revoke|delete|purge/.test(action);
</script>

<PageHeader title="Audit log" subtitle="Newest {fmtNum(data.entries.length)} sign-ins and changes" back="/settings">
	{#snippet below()}
		<div class="px-3 pb-3 sm:px-5">
			<div class="relative">
				<Icon name="search" size={18} class="pointer-events-none absolute top-3 left-3 text-muted" />
				<input class="input pl-10" type="search" bind:value={q} placeholder="Filter by action, person, address or detail" aria-label="Filter the log" />
			</div>
		</div>
	{/snippet}
</PageHeader>

{#if !shown.length}
	<EmptyState icon="file-text" title={q ? 'Nothing matches' : 'Nothing logged yet'} body={q ? 'Try another word.' : 'Sign-ins and changes show up here.'} />
{:else}
	<div class="px-2 py-3 sm:px-5">
		<table class="w-full text-left text-label">
			<thead class="text-caption text-muted max-md:sr-only">
				<tr>
					<th class="px-2 py-2 font-semibold">When</th>
					<th class="px-2 py-2 font-semibold">Who</th>
					<th class="px-2 py-2 font-semibold">What</th>
					<th class="px-2 py-2 font-semibold">From</th>
					<th class="px-2 py-2 font-semibold">Detail</th>
				</tr>
			</thead>
			<tbody>
				{#each shown as e (e.id)}
					<tr class="border-t border-outline/60 max-md:grid max-md:grid-cols-2 max-md:py-2 hover:bg-surface2">
						<td class="px-2 py-2 whitespace-nowrap text-muted">{fmtDateTime(e.at)}</td>
						<td class="px-2 py-2 max-md:text-right">{e.user ?? '—'}</td>
						<td class="px-2 py-2"><span class="font-code {bad(e.action) ? 'text-warning' : ''}">{e.action}</span></td>
						<td class="px-2 py-2 font-code text-muted max-md:text-right">{e.ip}</td>
						<td class="px-2 py-2 text-muted max-md:col-span-2">{e.detail}</td>
					</tr>
				{/each}
			</tbody>
		</table>
		{#if data.entries.length >= data.limit && data.limit < 5000}
			<div class="mt-4 flex justify-center">
				<a class="btn" href="?limit={Math.min(5000, data.limit * 5)}" data-sveltekit-noscroll>Show more</a>
			</div>
		{/if}
	</div>
{/if}
