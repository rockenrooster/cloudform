<script lang="ts">
	// Shown as a manual popover so toasts stay above open dialogs and the photo viewer.
	import { toasts, dismissToast } from '#lib/state.svelte.ts';
	import Icon from '#lib/components/Icon.svelte';

	let el: HTMLDivElement;

	$effect(() => {
		if (toasts.length) {
			if (el.matches(':popover-open')) el.hidePopover();
			el.showPopover();
		} else if (el.matches(':popover-open')) el.hidePopover();
	});
</script>

<div bind:this={el} popover="manual" class="toasts" role="status" aria-live="polite">
	{#each toasts as t (t.id)}
		<div class="toast" class:error={t.kind === 'error'}>
			{#if t.kind === 'error'}<Icon name="alert-circle" class="shrink-0 text-danger" />{/if}
			<p class="min-w-0 flex-1">{t.text}</p>
			{#if t.action}
				<button
					type="button"
					class="btn btn-ghost btn-sm text-primary"
					onclick={() => {
						t.action?.run();
						dismissToast(t.id);
					}}>{t.action.label}</button
				>
			{/if}
			<button type="button" class="icon-btn -mr-2 h-8 w-8 text-muted" aria-label="Dismiss" onclick={() => dismissToast(t.id)}>
				<Icon name="x" size={16} />
			</button>
		</div>
	{/each}
</div>

<style>
	.toasts {
		inset: auto 0 calc(5rem + env(safe-area-inset-bottom)) 0;
		margin: 0 auto;
		width: min(30rem, calc(100vw - 1.5rem));
		padding: 0;
		border: 0;
		background: transparent;
		overflow: visible;
		display: flex;
		flex-direction: column;
		gap: 0.5rem;
	}
	.toasts:not(:popover-open) {
		display: none;
	}
	@media (min-width: 768px) {
		.toasts {
			bottom: 1.5rem;
		}
	}
	.toast {
		display: flex;
		align-items: center;
		gap: 0.625rem;
		padding: 0.625rem 0.75rem 0.625rem 1rem;
		border-radius: var(--r-lg);
		background: var(--c-surface3);
		color: var(--c-text);
		border: 1px solid var(--c-outline-strong);
		box-shadow: var(--shadow-overlay);
		font-size: var(--text-label);
		animation: toast-in var(--m-base) var(--ease-emphasized);
	}
	.toast.error {
		border-color: color-mix(in srgb, var(--c-danger) 60%, transparent);
	}
	@keyframes toast-in {
		from {
			opacity: 0;
			transform: translateY(10px);
		}
	}
</style>
