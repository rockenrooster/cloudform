<script lang="ts">
	import { page } from '$app/state';
	import { settingsForm } from '#lib/settings.svelte.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Field from '#lib/components/Field.svelte';
	import SaveBar from '#lib/components/SaveBar.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();
	const f = settingsForm(() => data.settings);
	const home = $derived(!!page.data.me?.home);
	// Private ranges and VPNs (the server's defaults).
	const DEFAULT_HOME = ['127.0.0.0/8', '10.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16', '100.64.0.0/10', '169.254.0.0/16', '::1/128', 'fc00::/7', 'fe80::/10'];
	const lines = (s: string) => s.split(/\r?\n|,/).map((x) => x.trim()).filter(Boolean);
</script>

<PageHeader title="Network" subtitle="How people reach this server" back="/settings" />

<div class="mx-auto max-w-3xl space-y-4 px-3 py-4 sm:px-5">
	<section class="card divide-y divide-outline px-5">
		<h2 class="pt-5 pb-1 text-title">Address</h2>
		<Field label="Server name" hint="Shown on the sign-in page, share pages and in the phone app." for="name">
			<input id="name" class="input" bind:value={f.draft.server_name} maxlength="60" />
		</Field>
		<Field label="Public address" hint="The https:// address people use from outside. Share links and pairing QR codes use it. Empty uses this PC's own address." for="url">
			<input
				id="url"
				class="input font-code"
				type="url"
				placeholder="https://photos.example.com"
				value={f.draft.public_url ?? ''}
				oninput={(e) => (f.draft.public_url = e.currentTarget.value.trim() || null)}
			/>
		</Field>
	</section>

	<section class="card divide-y divide-outline px-5">
		<h2 class="pt-5 pb-1 text-title">Reverse proxy</h2>
		<Field
			label="Trusted proxies"
			hint="Only these addresses may tell Cloudform a visitor's real address. Add your reverse proxy, one per line. Empty if nothing sits in front of Cloudform."
			for="proxies"
		>
			<textarea
				id="proxies"
				class="input min-h-24 font-code text-label"
				placeholder="192.168.1.2"
				value={f.draft.trusted_proxies.join('\n')}
				onchange={(e) => (f.draft.trusted_proxies = lines(e.currentTarget.value))}
			></textarea>
		</Field>
	</section>

	<section class="card divide-y divide-outline px-5">
		<h2 class="pt-5 pb-1 text-title">Home networks</h2>
		<Field
			label="Home address ranges"
			hint="Admin pages and sign-in without a second step work only from these ranges (CIDR, one per line). The defaults cover private networks and VPNs."
			for="home"
		>
			<textarea
				id="home"
				class="input min-h-40 font-code text-label"
				value={f.draft.home_networks.join('\n')}
				onchange={(e) => (f.draft.home_networks = lines(e.currentTarget.value))}
			></textarea>
			<button type="button" class="btn btn-ghost btn-sm mt-1 -ml-3" onclick={() => (f.draft.home_networks = [...DEFAULT_HOME])}>Reset to defaults</button>
		</Field>
		<div class="flex items-start gap-3 py-4 text-label">
			<Icon name={home ? 'check-circle' : 'alert'} class="mt-0.5 shrink-0 {home ? 'text-success' : 'text-warning'}" />
			<p>
				{home ? 'This browser counts as at home.' : "This browser doesn't count as at home."}
				<span class="text-muted">A wrong range can lock you out of admin pages; you can always fix it from the PC itself.</span>
			</p>
		</div>
	</section>
	<SaveBar form={f} note="Network changes apply right away." />
</div>
