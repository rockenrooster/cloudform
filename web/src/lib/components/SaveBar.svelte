<script lang="ts">
	import { beforeNavigate } from '$app/navigation';
	import type { SettingsForm } from '#lib/settings.svelte.ts';

	let { form, note }: { form: SettingsForm; note?: string } = $props();

	beforeNavigate((nav) => {
		if (form.dirty && !nav.willUnload && !confirm('Leave without saving your changes?')) nav.cancel();
	});
</script>

<svelte:window
	onbeforeunload={(e) => {
		if (form.dirty) e.preventDefault();
	}}
/>

{#if form.dirty}
	<div class="savebar" role="region" aria-label="Unsaved changes">
		<p class="min-w-0 flex-1 text-label">{note ?? 'You have unsaved changes.'}</p>
		<button type="button" class="btn btn-ghost" onclick={form.reset}>Discard</button>
		<button type="button" class="btn btn-primary" disabled={form.busy} onclick={() => form.save()}>{form.busy ? 'Saving…' : 'Save'}</button>
	</div>
{/if}

<style>
	.savebar {
		position: sticky;
		z-index: 25;
		bottom: calc(4.75rem + env(safe-area-inset-bottom));
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.5rem;
		margin: 1rem auto 0;
		max-width: 48rem;
		padding: 0.625rem 0.75rem 0.625rem 1rem;
		border-radius: var(--r-lg);
		background: var(--c-surface3);
		border: 1px solid var(--c-outline-strong);
		box-shadow: var(--shadow-overlay);
		animation: up var(--m-base) var(--ease-emphasized);
	}
	@media (min-width: 768px) {
		.savebar {
			bottom: 1rem;
		}
	}
	@keyframes up {
		from {
			opacity: 0;
			transform: translateY(12px);
		}
	}
</style>
