<script lang="ts">
	import { invalidate } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '#lib/api.ts';
	import { report } from '#lib/state.svelte.ts';
	import type { Alert } from '#lib/types.ts';
	import Icon, { type IconName } from '#lib/components/Icon.svelte';
	import Logo from '#lib/components/Logo.svelte';
	import Dialog from '#lib/components/Dialog.svelte';
	import UploadQueue from '#lib/components/UploadQueue.svelte';

	let { data, children } = $props();

	type Item = { href: string; label: string; icon: IconName };
	const nav: Item[] = [
		{ href: '/', label: 'Photos', icon: 'images' },
		{ href: '/albums', label: 'Albums', icon: 'album' },
		{ href: '/files', label: 'Files', icon: 'folder' },
		{ href: '/search', label: 'Search', icon: 'search' },
		{ href: '/favorites', label: 'Favorites', icon: 'heart' },
		{ href: '/shares', label: 'Shared links', icon: 'link' },
		{ href: '/trash', label: 'Trash', icon: 'trash' },
		{ href: '/settings', label: 'Settings', icon: 'settings' }
	];
	const tabs = ['/', '/albums', '/files', '/search'];
	const bottom = nav.filter((n) => tabs.includes(n.href));
	const more = nav.filter((n) => !tabs.includes(n.href));

	const isActive = (href: string) =>
		href === '/' ? page.url.pathname === '/' : page.url.pathname === href || page.url.pathname.startsWith(href + '/');
	let moreOpen = $state(false);

	let dismissed = $state<number[]>([]);
	const rank = { error: 0, warn: 1, ok: 2 };
	// Good news ("Files arrived") shows too, calmly, after anything that needs fixing.
	const alert = $derived((data.alerts ?? []).filter((a) => !dismissed.includes(a.id)).sort((a, b) => rank[a.level] - rank[b.level])[0]);

	async function dismiss(a: Alert) {
		dismissed = [...dismissed, a.id];
		try {
			await api.dismissAlert(a.id);
		} catch (e) {
			report(e);
		}
	}

	// Photos and albums that came in meanwhile show when someone comes back to the tab, and every few
	// minutes in one that's left open (a TV, a second screen). Not under an open photo or dialog.
	let looked = Date.now();
	async function lookAgain(after: number) {
		if (document.hidden || Date.now() - looked < after || page.state.viewer || document.querySelector('dialog[open]')) return;
		looked = Date.now();
		// Asked quietly first: a page that can't load again (Wi-Fi not back yet) would turn into an error.
		if (await fetch('/health').then((r) => r.ok, () => false)) invalidate('cf:gallery');
	}
	$effect(() => {
		const t = setInterval(() => lookAgain(3 * 60_000), 30_000);
		return () => clearInterval(t);
	});

	async function signOut() {
		try {
			await api.logout();
		} catch {
			/* signing out anyway */
		}
		location.assign('/login');
	}
</script>

<svelte:document onvisibilitychange={() => lookAgain(30_000)} />

<a href="#main" class="skip">Skip to content</a>

<div class="shell">
	<nav class="side" aria-label="Main">
		<a href="/" class="brand">
			<span class="logo"><Logo size={36} /></span>
			<span class="label truncate">{data.me.server_name}</span>
		</a>
		<ul class="flex flex-1 flex-col gap-0.5">
			{#each nav as n (n.href)}
				<li>
					<a href={n.href} class="nav-link" aria-current={isActive(n.href) ? 'page' : undefined} title={n.label}>
						<Icon name={n.icon} filled={n.icon === 'heart' && isActive(n.href)} />
						<span class="label">{n.label}</span>
					</a>
				</li>
			{/each}
		</ul>
		<a href="/settings/account" class="nav-link mt-2" title="Your account">
			<span class="avatar">{data.me.user.display_name.slice(0, 1).toUpperCase()}</span>
			<span class="label min-w-0">
				<span class="block truncate">{data.me.user.display_name}</span>
				<span class="hint block truncate font-normal">{data.me.user.is_admin ? 'Admin' : 'Family'}</span>
			</span>
		</a>
	</nav>

	<main id="main" tabindex="-1" class="content">
		{#if alert}
			<div class="alert {alert.level}" role="alert">
				<Icon name={alert.level === 'error' ? 'alert-circle' : alert.level === 'ok' ? 'inbox' : 'alert'} class="mt-0.5 shrink-0" />
				<div class="min-w-0 flex-1">
					<p class="font-semibold">{alert.title}</p>
					<p class="text-label opacity-90">{alert.detail}</p>
				</div>
				{#if alert.key.startsWith('drop:')}
					<a class="btn btn-sm" href="/shares?received={alert.key.slice(5)}">See them</a>
				{:else if data.me.user.is_admin}<a class="btn btn-sm" href="/settings/health">Health</a>{/if}
				<button type="button" class="icon-btn h-8 w-8" aria-label="Dismiss alert" onclick={() => dismiss(alert)}>
					<Icon name="x" size={16} />
				</button>
			</div>
		{/if}
		{@render children()}
	</main>

	<nav class="bottom" aria-label="Main">
		{#each bottom as n (n.href)}
			<a href={n.href} class="tab" aria-current={isActive(n.href) ? 'page' : undefined}>
				<span class="pill"><Icon name={n.icon} /></span>
				<span>{n.label}</span>
			</a>
		{/each}
		<button type="button" class="tab" aria-current={more.some((n) => isActive(n.href)) ? 'page' : undefined} onclick={() => (moreOpen = true)}>
			<span class="pill"><Icon name="menu" /></span>
			<span>More</span>
		</button>
	</nav>
</div>

<UploadQueue />

<Dialog bind:open={moreOpen} title={data.me.server_name} size="sm">
	<ul class="-mx-3">
		{#each more as n (n.href)}
			<li>
				<a href={n.href} class="row-link" aria-current={isActive(n.href) ? 'page' : undefined} onclick={() => (moreOpen = false)}>
					<Icon name={n.icon} />
					<span class="font-semibold">{n.label}</span>
				</a>
			</li>
		{/each}
		<li>
			<button type="button" class="row-link text-danger" onclick={signOut}>
				<Icon name="log-out" /><span class="font-semibold">Sign out</span>
			</button>
		</li>
	</ul>
</Dialog>

<style>
	.shell {
		--nav-w: 0px;
		min-height: 100dvh;
	}
	.skip {
		position: fixed;
		z-index: 95;
		left: 0.75rem;
		top: -4rem;
		padding: 0.5rem 1rem;
		border-radius: var(--r-md);
		background: var(--c-primary);
		color: var(--c-on-primary);
		font-weight: 600;
	}
	.skip:focus {
		top: 0.75rem;
	}
	.side {
		display: none;
	}
	.content {
		min-height: 100dvh;
		padding-bottom: calc(4.5rem + env(safe-area-inset-bottom));
		outline: none;
	}
	.bottom {
		position: fixed;
		z-index: 30;
		inset: auto 0 0 0;
		display: flex;
		padding: 0.25rem 0.25rem env(safe-area-inset-bottom);
		background: color-mix(in srgb, var(--c-surface) 94%, transparent);
		backdrop-filter: blur(12px);
		border-top: 1px solid var(--c-outline);
	}
	.tab {
		flex: 1;
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 0.125rem;
		padding: 0.375rem 0 0.5rem;
		border-radius: var(--r-md);
		font-size: 0.6875rem;
		font-weight: 600;
		color: var(--c-text-muted);
		transition:
			background-color var(--m-fast),
			color var(--m-fast);
	}
	.tab:hover {
		color: var(--c-text);
		background: var(--c-surface3);
	}
	.tab:active {
		background: var(--c-outline);
	}
	.tab[aria-current='page'] {
		color: var(--c-primary);
	}
	.pill {
		display: grid;
		place-items: center;
		padding: 0.25rem 1.125rem;
		border-radius: var(--r-full);
		transition: background-color var(--m-fast);
	}
	.tab[aria-current='page'] .pill {
		background: var(--c-primary-container);
	}

	@media (min-width: 768px) {
		.shell {
			--nav-w: 5rem;
		}
		.bottom {
			display: none;
		}
		.content {
			margin-left: var(--nav-w);
			padding-bottom: 0;
		}
		.side {
			position: fixed;
			z-index: 30;
			inset: 0 auto 0 0;
			width: var(--nav-w);
			display: flex;
			flex-direction: column;
			gap: 0.5rem;
			padding: 0.75rem 0.625rem;
			overflow-y: auto;
			background: var(--c-surface);
			border-right: 1px solid var(--c-outline);
		}
		.side .label {
			display: none;
		}
		.brand {
			display: flex;
			align-items: center;
			justify-content: center;
			gap: 0.625rem;
			padding: 0.5rem 0.25rem 1rem;
			font-weight: 650;
		}
		.logo {
			display: grid;
			place-items: center;
			flex: none;
			width: 2.25rem;
			height: 2.25rem;
		}
		.nav-link {
			display: flex;
			align-items: center;
			justify-content: center;
			gap: 0.875rem;
			min-height: 2.75rem;
			padding: 0 0.75rem;
			border-radius: var(--r-full);
			font-size: var(--text-label);
			font-weight: 600;
			color: var(--c-text-muted);
			transition:
				background-color var(--m-fast),
				color var(--m-fast);
		}
		.nav-link:hover {
			background: var(--c-surface3);
			color: var(--c-text);
		}
		.nav-link:active {
			background: var(--c-outline);
		}
		.nav-link[aria-current='page'] {
			background: var(--c-primary-container);
			color: var(--c-on-primary-container);
		}
		.avatar {
			display: grid;
			place-items: center;
			flex: none;
			width: 2rem;
			height: 2rem;
			border-radius: 50%;
			background: var(--c-accent);
			color: #fff;
			font-weight: 700;
		}
	}
	@media (min-width: 1200px) {
		.shell {
			--nav-w: 15rem;
		}
		.side .label {
			display: block;
		}
		.brand,
		.nav-link {
			justify-content: flex-start;
		}
		.brand {
			padding-left: 0.5rem;
		}
	}

	.alert {
		display: flex;
		align-items: flex-start;
		gap: 0.75rem;
		margin: 0.75rem 0.75rem 0;
		padding: 0.75rem 0.75rem 0.75rem 1rem;
		border-radius: var(--r-lg);
		border: 1px solid;
	}
	.alert.warn {
		background: color-mix(in srgb, var(--c-warning) 14%, var(--c-surface));
		border-color: color-mix(in srgb, var(--c-warning) 45%, transparent);
	}
	.alert.error {
		background: color-mix(in srgb, var(--c-danger) 14%, var(--c-surface));
		border-color: color-mix(in srgb, var(--c-danger) 45%, transparent);
	}
	.alert.ok {
		background: color-mix(in srgb, var(--c-primary) 12%, var(--c-surface));
		border-color: color-mix(in srgb, var(--c-primary) 40%, transparent);
	}
</style>
