<script lang="ts">
	import { settingsForm } from '#lib/settings.svelte.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Field from '#lib/components/Field.svelte';
	import SaveBar from '#lib/components/SaveBar.svelte';

	let { data } = $props();
	const f = settingsForm(() => data.settings);
	const t = $derived(f.draft.thumbs);
</script>

<PageHeader title="Thumbnails" subtitle="The small pictures in grids, and viewer previews" back="/settings" />

<div class="mx-auto max-w-3xl space-y-4 px-3 py-4 sm:px-5">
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
	</section>
	<p class="hint px-1">After a change, Cloudform re-renders thumbnails in the background, newest photos first. The gallery keeps working meanwhile.</p>
	<SaveBar form={f} />
</div>
