<script lang="ts">
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { plural } from '#lib/format.ts';
	import { TimelineSource } from '#lib/timeline.svelte.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Gallery from '#lib/components/Gallery.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import Dialog from '#lib/components/Dialog.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();

	const tl = new TimelineSource();
	$effect.pre(() => {
		const buckets = data.buckets;
		const q = { device: data.device, kind: data.kind };
		untrack(() => tl.reset(buckets, q));
	});

	let gallery = $state<ReturnType<typeof Gallery>>();
	let filterOpen = $state(false);
	const total = $derived(data.buckets.reduce((n, b) => n + b.count, 0));
	const filtered = $derived(!!(data.device || data.kind));
	const deviceName = $derived(data.devices.find((d) => d.id === data.device)?.name);

	function filter(device: number | null, kind: string | null) {
		const q = new URLSearchParams();
		if (device) q.set('device', String(device));
		if (kind) q.set('kind', kind);
		filterOpen = false;
		goto(q.size ? `/?${q}` : '/');
	}
</script>

<PageHeader
	title="Photos"
	subtitle={[plural(total, 'item'), deviceName ? `from ${deviceName}` : '', data.kind === 'video' ? 'videos only' : data.kind === 'image' ? 'photos only' : '']
		.filter(Boolean)
		.join(' · ')}
>
	<button type="button" class="icon-btn" aria-label="Filter" title="Filter" aria-pressed={filtered} onclick={() => (filterOpen = true)}>
		<Icon name="filter" filled={filtered} />
	</button>
	{#if data.buckets.length}
		<button type="button" class="icon-btn max-sm:hidden" aria-label="Bigger photos" title="Bigger photos (Ctrl + scroll)" onclick={() => gallery?.zoom(-1)}>
			<Icon name="zoom-in" />
		</button>
		<button type="button" class="icon-btn max-sm:hidden" aria-label="Smaller photos" title="Smaller photos (Ctrl + scroll)" onclick={() => gallery?.zoom(1)}>
			<Icon name="zoom-out" />
		</button>
	{/if}
	<a href="/search" class="icon-btn" aria-label="Search" title="Search"><Icon name="search" /></a>
</PageHeader>

{#if !data.buckets.length}
	{#if filtered}
		<EmptyState icon="filter" title="Nothing matches this filter" body="Try another phone or type, or show everything.">
			<button type="button" class="btn btn-primary" onclick={() => filter(null, null)}>Show everything</button>
		</EmptyState>
	{:else}
		<EmptyState
			icon="images"
			title="No photos yet"
			body="Pair a phone to back up its photos, or add a folder on the PC that already has photos. They show up here, newest first."
		>
			<a class="btn btn-primary" href="/settings/devices"><Icon name="phone" size={18} /> Pair a phone</a>
			{#if data.me?.user.is_admin}<a class="btn" href="/settings/libraries"><Icon name="folder-plus" size={18} /> Add a folder</a>{/if}
		</EmptyState>
	{/if}
{:else}
	<div class="px-0.5 pt-1 sm:px-3">
		<Gallery bind:this={gallery} sections={tl.sections} onneed={tl.need} load={tl.load} needFlat={tl.needFlat} scrubber label="Timeline" />
	</div>
{/if}

<Dialog bind:open={filterOpen} title="Filter" size="sm">
	<div class="space-y-5">
		<fieldset>
			<legend class="label">Whose phone</legend>
			<div class="flex flex-wrap gap-1.5">
				<button type="button" class="chip" aria-pressed={!data.device} onclick={() => filter(null, data.kind)}>Everyone</button>
				{#each data.devices.filter((d) => !d.revoked) as d (d.id)}
					<button type="button" class="chip" aria-pressed={data.device === d.id} onclick={() => filter(d.id, data.kind)}>
						<Icon name="phone" size={14} />{d.name}<span class="opacity-70">· {d.owner}</span>
					</button>
				{/each}
			</div>
			{#if !data.devices.length}<p class="hint mt-2">No phones are paired yet.</p>{/if}
		</fieldset>
		<fieldset>
			<legend class="label">Type</legend>
			<div class="flex flex-wrap gap-1.5">
				<button type="button" class="chip" aria-pressed={!data.kind} onclick={() => filter(data.device, null)}>Everything</button>
				<button type="button" class="chip" aria-pressed={data.kind === 'image'} onclick={() => filter(data.device, 'image')}>Photos</button>
				<button type="button" class="chip" aria-pressed={data.kind === 'video'} onclick={() => filter(data.device, 'video')}>Videos</button>
			</div>
		</fieldset>
	</div>
</Dialog>
