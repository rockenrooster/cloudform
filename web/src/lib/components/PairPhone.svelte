<script lang="ts">
	// QR pairing: the phone scans it, nothing typed. Codes last 5 minutes and work once.
	import { onMount } from 'svelte';
	import { api } from '#lib/api.ts';
	import type { PairCode } from '#lib/types.ts';
	import Icon from '#lib/components/Icon.svelte';

	/** `trueform`: pair Trueform for music sync instead of Cloudform's app. */
	let { app }: { app?: 'trueform' } = $props();
	let code = $state.raw<PairCode | null>(null);
	let err = $state('');
	let left = $state(0);

	onMount(() => {
		fresh();
		const t = setInterval(() => (left = code ? Math.max(0, code.expires_at - Date.now()) : 0), 1000);
		return () => clearInterval(t);
	});

	async function fresh() {
		err = '';
		try {
			code = await api.pairCode(app);
			left = code.expires_at - Date.now();
		} catch (e) {
			err = (e as Error).message;
		}
	}

	const mmss = (ms: number) => `${Math.floor(ms / 60000)}:${String(Math.floor((ms % 60000) / 1000)).padStart(2, '0')}`;
</script>

{#if err}
	<div class="space-y-3">
		<p class="field-error">{err}</p>
		<button type="button" class="btn" onclick={fresh}>Try again</button>
	</div>
{:else}
	<div class="grid gap-6 sm:grid-cols-[auto_1fr]">
		<div class="relative mx-auto w-52 sm:mx-0">
			{#if code}
				<div class="qr rounded-lg bg-white p-2" class:opacity-20={left === 0} role="img" aria-label="Pairing QR code">
					{@html code.qr_svg}
				</div>
				{#if left === 0}
					<div class="absolute inset-0 grid place-items-center">
						<button type="button" class="btn btn-primary" onclick={fresh}><Icon name="refresh" size={16} /> New code</button>
					</div>
				{/if}
			{:else}
				<div class="skeleton aspect-square rounded-lg"></div>
			{/if}
		</div>
		<div class="space-y-4">
			{#if app === 'trueform'}
				<ol class="list-decimal space-y-2 pl-5">
					<li>
						<span class="font-semibold">Install Trueform on the phone.</span>
						<span class="block text-muted">
							It comes from
							{#if code}<a class="font-code font-semibold break-all text-primary" href={code.app_url} target="_blank" rel="noopener">{code.app_url}</a>{:else}its GitHub releases{/if}.
						</span>
					</li>
					<li>
						<span class="font-semibold">Point the phone's camera at this code and tap the link it shows.</span>
						<span class="block text-muted">Trueform opens and asks to pair. Or, in Trueform: Settings → Sync → Paste a pairing link.</span>
					</li>
				</ol>
			{:else}
			<ol class="list-decimal space-y-2 pl-5">
				<li>
					<span class="font-semibold">Install Cloudform on the phone.</span>
					<span class="block text-muted">
						On the phone, open
						{#if code}<a class="font-code font-semibold break-all text-primary" href={code.app_url} target="_blank" rel="noopener">{code.app_url}</a>{:else}this server's /app page{/if}
						in the browser and tap Download. Android asks once to allow installing it.
					</span>
				</li>
				<li><span class="font-semibold">Open the app and scan this code.</span> The phone connects on its own; nothing to type.</li>
			</ol>
			{/if}
			{#if code}
				<p class="hint">
					{#if left > 0}
						Code <span class="font-code font-semibold text-text">{code.code}</span> works once, for {mmss(left)} more.
					{:else}
						This code expired. Get a new one.
					{/if}
				</p>
			{/if}
		</div>
	</div>
{/if}
