<script lang="ts">
	// One settings row: label and a one-line explanation on the left, the control on the right.
	import type { Snippet } from 'svelte';

	let { label, hint, for: id, children }: { label: string; hint?: string; for?: string; children: Snippet } = $props();
</script>

<div class="grid gap-2 py-4 sm:grid-cols-[minmax(0,1fr)_minmax(0,17rem)] sm:items-center sm:gap-6">
	<div>
		<label for={id} class="font-semibold">{label}</label>
		{#if hint}<p class="hint mt-0.5">{hint}</p>{/if}
	</div>
	<div class="min-w-0">{@render children()}</div>
</div>
