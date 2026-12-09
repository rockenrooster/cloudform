<script lang="ts">
	import { untrack } from 'svelte';
	import { api } from '#lib/api.ts';
	import { settingsForm } from '#lib/settings.svelte.ts';
	import { confirmDialog, report, toast } from '#lib/state.svelte.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Field from '#lib/components/Field.svelte';
	import SaveBar from '#lib/components/SaveBar.svelte';
	import Icon from '#lib/components/Icon.svelte';
	import { fmtBytes } from '#lib/format.ts';
	import type { CacheUsage } from '#lib/types.ts';

	let { data } = $props();
	const f = settingsForm(() => data.settings);
	const t = $derived(f.draft.thumbs);
	// The folder the running server opened; a saved change applies after a restart.
	const started = untrack(() => data.settings.thumbs.cache_dir ?? '');
	const pending = $derived((data.settings.thumbs.cache_dir ?? '') !== started);
	let restarting = $state(false);

	// What the cache folder holds now (measured on the PC, at most once a minute).
	let usage = $state<CacheUsage | null>(null);
	$effect(() => {
		api.cacheUsage().then((u) => (usage = u)).catch(report);
	});
	const parts = $derived(
		usage
			? [
					{ key: 'thumbs', name: 'Grid thumbnails', bytes: usage.thumbs_bytes },
					{ key: 'previews', name: 'Viewer previews', bytes: usage.previews_bytes },
					{ key: 'index', name: 'Photo index', bytes: usage.index_bytes },
					{ key: 'other', name: 'Other', bytes: usage.other_bytes }
				]
			: []
	);
	const share = (n: number) => (usage && usage.total_bytes > 0 ? `${Math.round((n / usage.total_bytes) * 100)}%` : '0%');

	async function restart() {
		const ok = await confirmDialog({
			title: 'Restart CloudForm now?',
			body: 'It takes a few seconds. Phones pick up their uploads where they left off. Thumbnails are made again in the new folder, newest photos first.',
			confirm: 'Restart'
		});
		if (!ok) return;
		restarting = true;
		try {
			await api.restart();
			for (let i = 0; i < 60; i++) {
				await new Promise((r) => setTimeout(r, 1000));
				if (await api.info().catch(() => null)) {
					location.reload();
					return;
				}
			}
			toast('CloudForm is taking a while to come back. Check the Health page.', { kind: 'error' });
		} catch (e) {
			report(e);
		} finally {
			restarting = false;
		}
	}
</script>

<PageHeader title="Thumbnails" subtitle="The small pictures in grids, and viewer previews" back="/settings" />

<div class="mx-auto max-w-3xl space-y-4 px-3 py-4 sm:px-5">
	{#if usage}
		<section class="card usage space-y-3 px-5 py-4" aria-label="Space used by the cache folder">
			<div class="flex items-baseline justify-between gap-3">
				<h2 class="text-title">Space used</h2>
				<span class="text-label">{fmtBytes(usage.total_bytes)}</span>
			</div>
			<div
				class="bar"
				class:empty={usage.total_bytes === 0}
				role="img"
				aria-label={parts.map((p) => `${p.name} ${fmtBytes(p.bytes)}, ${share(p.bytes)}`).join('; ')}
			>
				{#each parts.filter((p) => p.bytes > 0) as p (p.key)}
					<span class="seg part-{p.key}" style:flex-grow={p.bytes} title="{p.name}: {fmtBytes(p.bytes)} ({share(p.bytes)})"></span>
				{/each}
			</div>
			<ul class="flex flex-wrap gap-x-5 gap-y-1.5 text-label">
				{#each parts as p (p.key)}
					<li class="flex items-center gap-2">
						<span class="dot part-{p.key}" aria-hidden="true"></span>
						<span>{p.name}</span>
						<span class="text-muted">{fmtBytes(p.bytes)}</span>
					</li>
				{/each}
			</ul>
			<p class="hint">
				Previews use {fmtBytes(usage.previews_bytes)} of the {fmtBytes(usage.preview_cap_bytes)} allowed below; the least viewed go first past that.
				Thumbnails stay: one per photo.
			</p>
			<p class="hint break-all">
				In <span class="font-code">{usage.path}</span>{#if usage.free_bytes != null}{' · '}{fmtBytes(usage.free_bytes)} free of {fmtBytes(
						usage.disk_bytes
					)} on that drive{/if}
			</p>
		</section>
	{/if}
	<section class="card divide-y divide-outline px-5">
		<Field label="Format" hint="WebP is smaller at the same quality. JPEG suits older tools.">
			<div class="flex gap-1.5" role="radiogroup" aria-label="Format">
				{#each [['webp', 'WebP'], ['jpeg', 'JPEG']] as [v, label] (v)}
					<button type="button" class="chip" role="radio" aria-checked={t.format === v} onclick={() => (t.format = v as 'webp' | 'jpeg')}>{label}</button>
				{/each}
			</div>
		</Field>
		<Field label="Quality" hint="75 looks great on phones. Higher means bigger files." for="q">
			<div class="flex items-center gap-3">
				<input id="q" type="range" min="1" max="100" bind:value={t.quality} class="flex-1 accent-[var(--c-primary)]" />
				<span class="w-9 text-right font-code">{t.quality}</span>
			</div>
		</Field>
		<Field label="Grid picture size" hint="Long edge in pixels. Bigger looks sharper on large screens and uses more space." for="px">
			<div class="flex items-center gap-3">
				<input id="px" type="range" min="160" max="720" step="20" bind:value={t.grid_px} class="flex-1 accent-[var(--c-primary)]" />
				<span class="w-16 text-right font-code">{t.grid_px} px</span>
			</div>
		</Field>
		<Field label="Preview space" hint="Viewer previews are made the first time someone opens a photo; the oldest go when they pass this size." for="cap">
			<div class="flex items-center gap-2">
				<input id="cap" type="number" min="1" class="input w-28" bind:value={t.preview_cap_gb} />
				<span class="text-muted">GB</span>
			</div>
		</Field>
		<Field
			label="Cache folder"
			hint="Where thumbnails and the photo index live; an SSD keeps the gallery fast. Empty uses CloudForm's data folder. Applies after a restart, and the cache is rebuilt there."
			for="cache"
		>
			<input
				id="cache"
				class="input font-code"
				placeholder="CloudForm's data folder"
				spellcheck="false"
				value={t.cache_dir ?? ''}
				oninput={(e) => (t.cache_dir = e.currentTarget.value.trim() || null)}
			/>
		</Field>
		{#if pending}
			<div class="flex flex-wrap items-center gap-3 py-4">
				<Icon name="refresh" class="text-primary" />
				<p class="min-w-0 flex-1 text-label">The new cache folder is used after CloudForm restarts. You can delete the old one then.</p>
				<button type="button" class="btn btn-primary btn-sm" disabled={restarting} onclick={restart}>
					{#if restarting}<span class="spinner"></span> Restarting…{:else}Restart now{/if}
				</button>
			</div>
		{/if}
	</section>
	<p class="hint px-1">
		A change to format, quality or size re-renders every thumbnail in the background, newest photos first; the gallery keeps working and shows the old ones until
		each is redone. Previews are made again the next time each photo is opened.
	</p>
	<SaveBar form={f} />
</div>

<style>
	.usage {
		--part-thumbs: #3987e5;
		--part-previews: #d95926;
		--part-index: #199e70;
		--part-other: #4a5363;
	}
	@media (prefers-color-scheme: light) {
		:global(:root:not([data-theme='dark'])) .usage {
			--part-thumbs: #2a78d6;
			--part-previews: #eb6834;
			--part-index: #1baf7a;
			--part-other: #aeb6c2;
		}
	}
	:global(:root[data-theme='light']) .usage {
		--part-thumbs: #2a78d6;
		--part-previews: #eb6834;
		--part-index: #1baf7a;
		--part-other: #aeb6c2;
	}
	/* One whole split into parts: 2px of card between them, fully rounded ends. */
	.bar {
		display: flex;
		gap: 2px;
		height: 8px;
		border-radius: 999px;
		overflow: hidden;
	}
	.bar.empty {
		background: var(--c-surface3);
	}
	.seg {
		flex-basis: 0;
		min-width: 3px;
	}
	.dot {
		width: 8px;
		height: 8px;
		border-radius: 999px;
		flex: none;
	}
	.part-thumbs {
		background: var(--part-thumbs);
	}
	.part-previews {
		background: var(--part-previews);
	}
	.part-index {
		background: var(--part-index);
	}
	.part-other {
		background: var(--part-other);
	}
</style>
