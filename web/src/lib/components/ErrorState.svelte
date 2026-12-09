<script lang="ts">
	// Designed error screens: what happened, and what to do next.
	import { goto, invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { loginHref } from '#lib/api.ts';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import type { IconName } from '#lib/components/Icon.svelte';

	const code = $derived(page.error?.code ?? (page.status === 404 ? 'not_found' : 'internal'));
	const copy = $derived.by((): { icon: IconName; title: string; body: string; tone: 'error' | 'warn' | 'neutral' } => {
		const message = page.error?.message ?? '';
		switch (code) {
			case 'offline':
				return { icon: 'wifi-off', title: "You're offline", body: "CloudForm can't be reached right now. Check your Wi-Fi or connection; this page loads again when you're back.", tone: 'warn' };
			case 'not_found':
				return { icon: 'search', title: 'Nothing here', body: "This page or item doesn't exist anymore. It may have been moved or deleted.", tone: 'neutral' };
			case 'home_only':
				return { icon: 'lock', title: 'Only on your home network', body: 'Admin pages work only at home or over your VPN, so nobody outside can change settings.', tone: 'warn' };
			case 'forbidden':
				return { icon: 'lock', title: 'No access', body: message || "Your account doesn't have access to this. Ask the person who runs CloudForm.", tone: 'warn' };
			case 'library_offline':
				return { icon: 'hard-drive', title: "That drive isn't available", body: message || 'Plug the drive back in; CloudForm picks it up again on its own.', tone: 'warn' };
			case 'unauthorized':
				return { icon: 'user', title: 'Please sign in again', body: 'Your session ended.', tone: 'neutral' };
			default:
				return { icon: 'alert', title: 'Something went wrong', body: message || 'CloudForm hit a problem. Try again in a moment.', tone: 'error' };
		}
	});

	// On the public address, admins get links to the direct (home) addresses.
	const homeUrls = $derived(page.data.me?.home_urls ?? []);
	const homeHint = $derived(`${homeUrls.map((u) => u.replace(/^https?:\/\//, '')).join(' · ')}: from home, or on the PC itself. You sign in there once.`);

	let retrying = $state(false);
	async function retry() {
		retrying = true;
		try {
			await invalidateAll();
		} finally {
			retrying = false;
		}
	}
</script>

<svelte:head><title>{copy.title} · CloudForm</title></svelte:head>

<EmptyState icon={copy.icon} title={copy.title} body={copy.body} tone={copy.tone}>
	{#if code === 'unauthorized'}
		<button type="button" class="btn btn-primary" onclick={() => goto(loginHref(page.url))}>Sign in</button>
	{:else if code === 'home_only' && homeUrls.length}
		{#each homeUrls as u, i (u)}
			<a class="btn {i === 0 ? 'btn-primary' : 'btn-ghost'}" href={u + page.url.pathname + page.url.search}>
				{u.includes('localhost') ? 'Open on this PC' : 'Open at home'}
			</a>
		{/each}
		<p class="hint w-full">{homeHint}</p>
	{:else if code === 'not_found' || code === 'home_only' || code === 'forbidden'}
		<a class="btn btn-primary" href="/">Go to Photos</a>
	{:else}
		<button type="button" class="btn btn-primary" onclick={retry} disabled={retrying}>{retrying ? 'Trying…' : 'Try again'}</button>
		<a class="btn btn-ghost" href="/">Go to Photos</a>
	{/if}
</EmptyState>
