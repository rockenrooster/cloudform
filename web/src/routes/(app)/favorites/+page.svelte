<script lang="ts">
	import { plural } from '#lib/format.ts';
	import { groupByMonth } from '#lib/timeline.svelte.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Gallery from '#lib/components/Gallery.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';

	let { data } = $props();
	const sections = $derived(groupByMonth(data.items));
</script>

<PageHeader title="Favorites" subtitle={plural(data.items.length, 'item')} />

{#if !data.items.length}
	<EmptyState
		icon="heart"
		title="No favorites yet"
		body="Tap the heart on a photo to keep it here. Favorites live in CloudForm, so your files are never changed."
	>
		<a class="btn btn-primary" href="/">Browse photos</a>
	</EmptyState>
{:else}
	<div class="px-0.5 pt-1 sm:px-3"><Gallery {sections} label="Favorites" /></div>
{/if}
