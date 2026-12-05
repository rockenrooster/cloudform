<script lang="ts">
	// Square thumbnail over its thumbhash, so a cell is never an empty grey box.
	import { thumbUrl } from '#lib/api.ts';
	import { placeholder } from '#lib/format.ts';
	import { editedNow } from '#lib/state.svelte.ts';

	let {
		uid,
		v,
		hash = null,
		load = true,
		class: klass = ''
	}: { uid: string; v: number | null | undefined; hash?: string | null; load?: boolean; class?: string } = $props();

	let shown = $state(false);
	let started = $state(false);
	$effect.pre(() => {
		if (load) started = true;
	});
	// Turned here since its page loaded: the new thumbnail and placeholder.
	const now = $derived(editedNow(uid, v));
	const ph = $derived(placeholder(now ? now.thumbhash : hash));
</script>

<span class="thumb {klass}" style:background-image={ph ? `url(${ph})` : undefined}>
	{#if started}
		<img
			src={thumbUrl(uid, now?.thumb_v ?? v)}
			alt=""
			decoding="async"
			draggable="false"
			class:shown
			onload={() => (shown = true)}
			{@attach (img) => {
				if (img.complete && img.naturalWidth) shown = true;
			}}
		/>
	{/if}
</span>

<style>
	.thumb {
		position: absolute;
		inset: 0;
		overflow: hidden;
		background-color: var(--c-surface2);
		background-size: cover;
		background-position: center;
	}
	img {
		width: 100%;
		height: 100%;
		object-fit: cover;
		opacity: 0;
		transition: opacity var(--m-base) var(--ease-standard);
	}
	img.shown {
		opacity: 1;
	}
</style>
