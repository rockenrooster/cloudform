<script lang="ts">
	import { hours, settingsForm } from '#lib/settings.svelte.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Field from '#lib/components/Field.svelte';
	import SaveBar from '#lib/components/SaveBar.svelte';

	let { data } = $props();
	const f = settingsForm(() => data.settings);
	const writable = $derived(data.libraries.filter((l) => l.writable && l.kind !== 'files'));
	const year = new Date().getFullYear();
</script>

<PageHeader title="Backups" subtitle="Phone backups, nightly snapshots and the trash" back="/settings" />

<div class="mx-auto max-w-3xl space-y-4 px-3 py-4 sm:px-5">
	<section class="card divide-y divide-outline px-5">
		<h2 class="pt-5 pb-1 text-title">Phone backups</h2>
		<Field label="Library for new phones" hint="Where a newly paired phone backs up. Each phone can be changed in Devices." for="lib">
			<select
				id="lib"
				class="input"
				value={f.draft.backup.default_library_id ?? ''}
				onchange={(e) => (f.draft.backup.default_library_id = Number(e.currentTarget.value) || null)}
			>
				<option value="">Choose a library</option>
				{#each writable as l (l.id)}<option value={l.id}>{l.name}</option>{/each}
			</select>
		</Field>
		<Field label="Folder for new phones" hint={`Tokens: {year}, {month}, {device}, {source}. {year} puts each photo in its year's folder, like ${year}.`} for="tpl">
			<input id="tpl" class="input font-code" bind:value={f.draft.backup.default_template} spellcheck="false" />
		</Field>
		<Field label="Keep free on the drive" hint="Uploads pause, and you get an alert, when the drive has less free space than this." for="floor">
			<div class="flex items-center gap-2">
				<input id="floor" type="number" min="1" class="input w-28" bind:value={f.draft.backup.free_space_floor_gb} />
				<span class="text-muted">GB</span>
			</div>
		</Field>
	</section>

	<section class="card divide-y divide-outline px-5">
		<h2 class="pt-5 pb-1 text-title">Nightly snapshot</h2>
		<p class="hint py-3">A copy of accounts, devices, links, albums and settings. With your folders, it's all you need to restore Cloudform.</p>
		<Field label="Snapshot folder" hint="Point this at a folder your own backups already cover, outside your libraries (it holds account secrets, and anyone who sees a library can download what's in it). Empty uses Cloudform's data folder." for="snapdir">
			<input
				id="snapdir"
				class="input font-code"
				placeholder="Cloudform's data folder"
				value={f.draft.snapshots.dir ?? ''}
				oninput={(e) => (f.draft.snapshots.dir = e.currentTarget.value.trim() || null)}
			/>
		</Field>
		<Field label="Keep" hint="Older snapshots are removed." for="keep">
			<div class="flex items-center gap-2">
				<input id="keep" type="number" min="1" class="input w-28" bind:value={f.draft.snapshots.keep} />
				<span class="text-muted">snapshots</span>
			</div>
		</Field>
		<Field label="Time" for="snaphour">
			<select id="snaphour" class="input" bind:value={f.draft.snapshots.hour}>
				{#each hours as h (h.value)}<option value={h.value}>{h.label}</option>{/each}
			</select>
		</Field>
	</section>

	<section class="card divide-y divide-outline px-5">
		<h2 class="pt-5 pb-1 text-title">Trash and this PC</h2>
		<Field label="Keep deleted files" hint="Deleted files wait in a Trash folder on their own drive this long, then are removed for good." for="ret">
			<div class="flex items-center gap-2">
				<input id="ret" type="number" min="1" class="input w-28" bind:value={f.draft.trash_retention_days} />
				<span class="text-muted">days</span>
			</div>
		</Field>
		<Field label="Keep this PC awake" hint="Stops Windows from sleeping while Cloudform runs, so phones and share links can always reach it." for="awake">
			<input id="awake" type="checkbox" role="switch" class="switch" bind:checked={f.draft.keep_awake} />
		</Field>
	</section>
	<SaveBar form={f} />
</div>
