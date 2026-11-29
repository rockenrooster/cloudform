<script lang="ts">
	import type { Snippet } from 'svelte';
	import Icon, { type IconName } from '#lib/components/Icon.svelte';

	let {
		icon,
		title,
		body,
		tone = 'neutral',
		children
	}: { icon: IconName; title: string; body?: string; tone?: 'neutral' | 'error' | 'warn'; children?: Snippet } = $props();
</script>

<div class="mx-auto flex max-w-md flex-col items-center px-6 py-16 text-center">
	<div
		class="mb-5 grid size-16 place-items-center rounded-full {tone === 'error'
			? 'bg-danger/15 text-danger'
			: tone === 'warn'
				? 'bg-warning/15 text-warning'
				: 'bg-primary-container text-on-primary-container'}"
	>
		<Icon name={icon} size={28} />
	</div>
	<h2 class="text-title">{title}</h2>
	{#if body}<p class="mt-2 text-muted">{body}</p>{/if}
	{#if children}<div class="mt-6 flex flex-wrap justify-center gap-2">{@render children()}</div>{/if}
</div>
