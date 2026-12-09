<script lang="ts">
	import type { Snippet } from 'svelte';
	import Icon from '#lib/components/Icon.svelte';

	let {
		title,
		subtitle,
		back,
		children,
		below
	}: { title: string; subtitle?: string; back?: string; children?: Snippet; below?: Snippet } = $props();
</script>

<svelte:head><title>{title} · CloudForm</title></svelte:head>

<header class="sticky top-0 z-20 border-b border-outline/60 bg-bg/90 backdrop-blur-md">
	<div class="flex min-h-14 items-center gap-2 px-3 sm:px-5">
		{#if back}
			<a href={back} class="icon-btn -ml-1" aria-label="Back"><Icon name="arrow-left" /></a>
		{/if}
		<div class="min-w-0 flex-1 py-2">
			<h1 class="text-title truncate">{title}</h1>
			{#if subtitle}<p class="hint truncate">{subtitle}</p>{/if}
		</div>
		{#if children}<div class="flex items-center gap-1">{@render children()}</div>{/if}
	</div>
	{#if below}{@render below()}{/if}
</header>
