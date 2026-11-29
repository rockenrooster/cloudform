<script lang="ts">
	import { page } from '$app/state';
	import { settingsNav } from '#lib/settings.svelte.ts';
	import Icon from '#lib/components/Icon.svelte';

	let { children } = $props();
	const me = $derived(page.data.me!);
	const items = $derived(settingsNav.filter((n) => !n.admin || me.user.is_admin));
	const index = $derived(page.url.pathname === '/settings');
</script>

<div class={index ? '' : 'lg:grid lg:grid-cols-[15rem_minmax(0,1fr)]'}>
	{#if !index}
		<nav aria-label="Settings" class="sticky top-0 hidden h-dvh overflow-y-auto border-r border-outline px-3 py-4 lg:block">
			<p class="px-3 pb-2 text-label font-semibold text-muted">Settings</p>
			<ul class="space-y-0.5">
				{#each items as n, i (n.href)}
					{#if n.admin && !items[i - 1]?.admin}
						<li class="px-3 pt-4 pb-1 text-caption font-semibold tracking-wide text-faint uppercase">Server</li>
					{/if}
					<li>
						{#if n.admin && !me.home}
							<span class="row-link cursor-not-allowed opacity-50" aria-disabled="true" title="Only on your home network">
								<Icon name={n.icon} size={18} /><span class="flex-1">{n.label}</span><Icon name="lock" size={14} />
							</span>
						{:else}
							<a href={n.href} class="row-link" aria-current={page.url.pathname === n.href ? 'page' : undefined}>
								<Icon name={n.icon} size={18} /><span>{n.label}</span>
							</a>
						{/if}
					</li>
				{/each}
			</ul>
		</nav>
	{/if}
	<div class="min-w-0 pb-6">{@render children()}</div>
</div>
