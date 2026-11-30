<script lang="ts">
	import { page } from '$app/state';
	import { api } from '#lib/api.ts';
	import { settingsNav } from '#lib/settings.svelte.ts';
	import { net } from '#lib/state.svelte.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Icon from '#lib/components/Icon.svelte';

	const me = $derived(page.data.me!);
	const mine = $derived(settingsNav.filter((n) => !n.admin));
	const server = $derived(me.user.is_admin ? settingsNav.filter((n) => n.admin) : []);

	async function signOut() {
		try {
			await api.logout();
		} catch {
			/* signing out anyway */
		}
		location.assign('/login');
	}
</script>

{#snippet group(title: string, list: typeof settingsNav, locked: boolean)}
	<h2 class="px-1 pt-6 pb-2 text-label font-semibold text-muted">{title}</h2>
	<ul class="grid gap-2 sm:grid-cols-2">
		{#each list as n (n.href)}
			<li>
				{#if locked}
					<div class="card flex items-center gap-4 p-4 opacity-60" aria-disabled="true">
						<span class="grid size-10 place-items-center rounded-lg bg-surface3"><Icon name={n.icon} /></span>
						<span class="min-w-0 flex-1">
							<span class="block font-semibold">{n.label}</span>
							<span class="hint flex items-center gap-1"><Icon name="lock" size={12} /> Only on your home network</span>
						</span>
					</div>
				{:else}
					<a href={n.href} class="tile card flex items-center gap-4 p-4">
						<span class="grid size-10 shrink-0 place-items-center rounded-lg bg-primary-container text-on-primary-container"><Icon name={n.icon} /></span>
						<span class="min-w-0 flex-1">
							<span class="block font-semibold">{n.label}</span>
							<span class="hint block">{n.desc}</span>
						</span>
						<Icon name="chevron-right" class="text-faint" />
					</a>
				{/if}
			</li>
		{/each}
	</ul>
{/snippet}

<PageHeader title="Settings" subtitle="{me.server_name} · version {me.version}{net.version && net.version !== me.version ? ` (now ${net.version})` : ''}" />

<div class="mx-auto max-w-4xl px-3 pb-8 sm:px-5">
	{@render group('You', mine, false)}
	{#if server.length}
		{#if !me.home}
			<!-- On the public address: say why the server settings are locked, and link to the direct addresses first. -->
			<div class="card mt-6 space-y-3 p-4">
				<p class="flex items-start gap-2 text-label">
					<Icon name="lock" size={16} class="mt-0.5 shrink-0 text-muted" />
					Server settings work only on your home network or over your VPN, so nobody outside can change them.
				</p>
				{#if me.home_urls?.length}
					<div class="flex flex-wrap items-center gap-2">
						{#each me.home_urls as u, i (u)}
							<a class="btn btn-sm {i === 0 ? 'btn-primary' : ''}" href="{u}/settings">
								<Icon name="home" size={16} />{u.includes('localhost') ? 'Open on this PC' : 'Open at home'}
							</a>
						{/each}
					</div>
					<p class="hint">{me.home_urls.map((u) => u.replace(/^https?:\/\//, '')).join(' · ')}: from home, or on the PC itself. You sign in there once.</p>
				{/if}
			</div>
		{/if}
		{@render group('Server', server, !me.home)}
	{/if}
	<button type="button" class="btn btn-ghost mt-8 text-danger" onclick={signOut}><Icon name="log-out" size={18} /> Sign out</button>
</div>

<style>
	.tile {
		transition: border-color var(--m-fast), background-color var(--m-fast);
	}
	.tile:hover {
		border-color: var(--c-primary);
		background: var(--c-surface2);
	}
	.tile:active {
		transform: scale(0.99);
	}
</style>
