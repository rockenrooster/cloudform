<script lang="ts">
	import { api } from '#lib/api.ts';
	import { plural } from '#lib/format.ts';
	import { report, toast } from '#lib/state.svelte.ts';
	import type { ImmichImportResult } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Field from '#lib/components/Field.svelte';

	let url = $state('');
	let key = $state('');
	let busy = $state<'' | 'check' | 'import'>('');
	let result = $state<ImmichImportResult | null>(null);
	let imported = $state(false);
	const ready = $derived(!busy && !!url.trim() && !!key.trim());

	async function run(dry: boolean) {
		busy = dry ? 'check' : 'import';
		try {
			result = await api.importImmich({ url: url.trim(), api_key: key.trim(), dry_run: dry });
			imported = !dry;
			if (!dry) toast(`Imported ${plural(result.albums.filter((a) => a.album_id).length, 'album')}`);
		} catch (e) {
			report(e);
		} finally {
			busy = '';
		}
	}
</script>

<PageHeader title="Immich albums" subtitle="Bring your albums over; the photos stay where they are" back="/settings" />

<div class="mx-auto max-w-3xl space-y-4 px-3 py-4 sm:px-5">
	<section class="card divide-y divide-outline px-5">
		<p class="hint py-4">
			CloudForm reads the same folders as Immich, so only the albums need to come over. Each album becomes one of your
			albums, with its photos found among your libraries' files. Nothing is copied or moved, and Immich isn't changed.
			Importing again only adds what's missing.
		</p>
		<Field label="Immich address" hint="As you open it in a browser, for example http://192.168.1.20:2283." for="imurl">
			<input id="imurl" class="input font-code" placeholder="http://192.168.1.20:2283" spellcheck="false" autocomplete="off" bind:value={url} />
		</Field>
		<Field label="API key" hint="In Immich: Account Settings → API Keys → New API Key, with album.read and asset.read. Used once, never saved." for="imkey">
			<input id="imkey" type="password" class="input font-code" autocomplete="off" bind:value={key} />
		</Field>
		<div class="flex flex-wrap justify-end gap-2 py-4">
			<button type="button" class="btn" disabled={!ready} onclick={() => run(true)}>{busy === 'check' ? 'Checking…' : 'Check first'}</button>
			<button type="button" class="btn btn-primary" disabled={!ready} onclick={() => run(false)}>{busy === 'import' ? 'Importing…' : 'Import albums'}</button>
		</div>
	</section>

	{#if result}
		<section class="card px-5 py-4" aria-live="polite">
			<h2 class="text-title">{imported ? 'Imported' : 'What an import brings over'}</h2>
			{#if !result.albums.length}
				<p class="hint mt-2">This Immich account has no albums.</p>
			{/if}
			<ul class="mt-1 divide-y divide-outline">
				{#each result.albums as a, i (i)}
					<li class="py-3">
						<div class="flex items-baseline justify-between gap-3">
							{#if a.album_id}
								<a class="truncate font-semibold hover:text-primary hover:underline" href="/albums/{a.album_id}">{a.name}</a>
							{:else}
								<span class="truncate font-semibold">{a.name}</span>
							{/if}
							<span class="shrink-0 text-muted tabular-nums">{a.matched} of {a.total} found</span>
						</div>
						<p class="hint mt-0.5">
							{#if a.matched === 0}
								None found in your libraries, so no album {imported ? 'was' : 'would be'} made.
							{:else if a.existing}
								{imported ? 'Added to' : 'Goes into'} your album of the same name.
							{:else}
								{imported ? 'New album.' : 'Becomes a new album.'}
							{/if}
						</p>
						{#if a.missing.length}
							<details class="mt-1">
								<summary class="hint cursor-pointer">Not found: {a.total - a.matched}</summary>
								<p class="hint mt-1 font-code break-all">{a.missing.join(', ')}{a.total - a.matched > a.missing.length ? ', …' : ''}</p>
							</details>
						{/if}
					</li>
				{/each}
			</ul>
			{#if result.albums.some((a) => a.matched < a.total)}
				<p class="hint mt-2">
					Photos not found are usually in a folder that isn't a library yet, or the first scan hasn't reached them (Health
					shows its progress). Add the folder or wait, then import again.
				</p>
			{/if}
		</section>
	{/if}
</div>
