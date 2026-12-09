<script lang="ts">
	import '../app.css';
	import { onMount } from 'svelte';
	import { beforeNavigate, invalidateAll } from '$app/navigation';
	import { navigating } from '$app/state';
	import { net } from '#lib/state.svelte.ts';
	import Toasts from '#lib/components/Toasts.svelte';
	import AskHost from '#lib/components/AskHost.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { children } = $props();

	onMount(() => document.getElementById('splash')?.remove());

	// The server was updated (new X-Cloudform-Version): load the new web app on the next page change.
	beforeNavigate((nav) => {
		if (net.stale && nav.to && !nav.willUnload && nav.to.url.origin === location.origin) {
			nav.cancel();
			location.assign(nav.to.url.href);
		}
	});

	let busy = $state(false);
	$effect(() => {
		if (!navigating.to) return;
		const t = setTimeout(() => (busy = true), 150);
		return () => {
			clearTimeout(t);
			busy = false;
		};
	});
</script>

<svelte:window
	ononline={() => {
		net.offline = false;
		invalidateAll();
	}}
	onoffline={() => (net.offline = true)}
/>

{#if busy}<div class="progress" role="progressbar" aria-label="Loading"></div>{/if}

{#if net.offline}
	<div class="offline" role="status">
		<Icon name="wifi-off" size={16} />
		<span>You're offline. Showing what's already loaded; CloudForm reconnects on its own.</span>
	</div>
{/if}

{@render children()}

<Toasts />
<AskHost />

<style>
	.progress {
		position: fixed;
		z-index: 90;
		inset: 0 0 auto 0;
		height: 3px;
		background: linear-gradient(90deg, transparent, var(--c-primary), transparent);
		background-size: 40% 100%;
		background-repeat: no-repeat;
		animation: slide 1s linear infinite;
	}
	@keyframes slide {
		from {
			background-position: -40% 0;
		}
		to {
			background-position: 140% 0;
		}
	}
	.offline {
		position: fixed;
		z-index: 80;
		left: 50%;
		top: max(0.75rem, env(safe-area-inset-top));
		transform: translateX(-50%);
		display: flex;
		align-items: center;
		gap: 0.5rem;
		width: max-content;
		max-width: calc(100vw - 1.5rem);
		padding: 0.5rem 1rem;
		border-radius: var(--r-full);
		background: var(--c-warning);
		color: #1a1300;
		font-size: var(--text-label);
		font-weight: 600;
		box-shadow: var(--shadow-overlay);
	}
</style>
