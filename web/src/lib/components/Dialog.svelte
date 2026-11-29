<script lang="ts">
	// Native <dialog>: focus trap, Esc and the top layer come for free. Bottom sheet on phones.
	import type { Snippet } from 'svelte';
	import Icon from '#lib/components/Icon.svelte';

	let {
		open = $bindable(false),
		title,
		size = 'md',
		children,
		footer,
		onclose
	}: {
		open?: boolean;
		title: string;
		size?: 'sm' | 'md' | 'lg' | 'full';
		children: Snippet;
		footer?: Snippet;
		onclose?: () => void;
	} = $props();

	let el: HTMLDialogElement;
	let downOnBackdrop = false;
	const id = `dlg-${Math.random().toString(36).slice(2, 8)}`;

	$effect(() => {
		if (open && !el.open) el.showModal();
		else if (!open && el.open) el.close();
	});
</script>

<dialog
	bind:this={el}
	class="dlg {size}"
	aria-labelledby={id}
	onclose={() => {
		open = false;
		onclose?.();
	}}
	onpointerdown={(e) => (downOnBackdrop = e.target === el)}
	onclick={(e) => {
		if (e.target === el && downOnBackdrop) open = false;
	}}
>
	{#if open}
		<div class="panel">
			<header class="flex items-center gap-2 px-5 pt-4 pb-2">
				<h2 {id} class="text-title min-w-0 flex-1 truncate">{title}</h2>
				<button type="button" class="icon-btn -mr-2 text-muted" aria-label="Close" onclick={() => (open = false)}>
					<Icon name="x" />
				</button>
			</header>
			<div class="body">
				{@render children()}
			</div>
			{#if footer}
				<footer class="flex flex-wrap justify-end gap-2 border-t border-outline px-5 py-3">
					{@render footer()}
				</footer>
			{/if}
		</div>
	{/if}
</dialog>

<style>
	.dlg {
		margin: auto;
		padding: 0;
		border: 0;
		background: transparent;
		color: inherit;
		max-width: 100vw;
		max-height: 100dvh;
		overflow: visible;
	}
	.dlg::backdrop {
		background: var(--c-scrim);
	}
	.panel {
		display: flex;
		flex-direction: column;
		width: min(calc(100vw - 2rem), var(--w));
		max-height: calc(100dvh - 2rem);
		background: var(--c-surface);
		border: 1px solid var(--c-outline);
		border-radius: var(--r-xl);
		box-shadow: var(--shadow-overlay);
		animation: rise var(--m-base) var(--ease-emphasized);
	}
	.body {
		overflow: auto;
		padding: 0.25rem 1.25rem 1.25rem;
		overscroll-behavior: contain;
	}
	.sm {
		--w: 26rem;
	}
	.md {
		--w: 34rem;
	}
	.lg {
		--w: 48rem;
	}
	.full {
		margin: 0;
		--w: 100vw;
	}
	.full .panel {
		width: 100vw;
		height: 100dvh;
		max-height: 100dvh;
		border-radius: 0;
		border: 0;
	}
	.full .body {
		flex: 1;
		padding: 0;
		display: flex;
		flex-direction: column;
	}
	@media (max-width: 639px) {
		.dlg:not(.full) {
			margin: auto 0 0;
		}
		.dlg:not(.full) .panel {
			width: 100vw;
			max-height: 92dvh;
			border-radius: var(--r-xl) var(--r-xl) 0 0;
			border-bottom: 0;
			padding-bottom: env(safe-area-inset-bottom);
			animation-name: slide-up;
		}
	}
	@keyframes rise {
		from {
			opacity: 0;
			transform: translateY(8px) scale(0.98);
		}
	}
	@keyframes slide-up {
		from {
			transform: translateY(100%);
		}
	}
</style>
