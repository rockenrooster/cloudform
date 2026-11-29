<script lang="ts">
	// Authenticator-app setup: QR from the server, confirm a code, then show recovery codes once.
	import { onMount } from 'svelte';
	import { api } from '#lib/api.ts';
	import { copyText } from '#lib/actions.ts';
	import type { TotpBegin } from '#lib/types.ts';
	import RecoveryCodes from '#lib/components/RecoveryCodes.svelte';
	import Icon from '#lib/components/Icon.svelte';

	/** `password`: only when replacing the account's current authenticator app. */
	let { ondone, password }: { ondone: () => void; password?: string } = $props();

	let begin = $state.raw<TotpBegin | null>(null);
	let code = $state('');
	let err = $state('');
	let busy = $state(false);
	let codes = $state.raw<string[] | null>(null);
	let copied = $state(false);

	onMount(start);

	async function start() {
		err = '';
		try {
			begin = await api.totpBegin({ password });
		} catch (e) {
			err = (e as Error).message;
		}
	}

	async function confirm(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		err = '';
		try {
			codes = (await api.totpConfirm({ code: code.replace(/\s/g, '') })).codes;
		} catch (e) {
			err = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

{#if codes}
	<div class="space-y-4">
		<p class="flex items-center gap-2 font-semibold text-success"><Icon name="check-circle" /> Two-step sign-in is on.</p>
		<RecoveryCodes {codes} />
		<button type="button" class="btn btn-primary" onclick={ondone}>I saved my codes</button>
	</div>
{:else if begin}
	<div class="grid gap-5 sm:grid-cols-[auto_1fr]">
		<div class="qr mx-auto w-44 rounded-lg bg-white p-2 sm:mx-0" role="img" aria-label="QR code for your authenticator app">
			{@html begin.qr_svg}
		</div>
		<div class="space-y-3">
			<ol class="list-decimal space-y-1 pl-5 text-muted">
				<li>Open an authenticator app on your phone, like Google Authenticator, Microsoft Authenticator or a password manager.</li>
				<li>Scan this QR code.</li>
				<li>Type the 6-digit code it shows.</li>
			</ol>
			<details class="text-label">
				<summary class="font-semibold text-primary">Can't scan? Type a key instead</summary>
				<div class="mt-2 flex items-center gap-2">
					<code class="rounded-sm bg-surface2 px-2 py-1 font-code break-all">{begin.secret.match(/.{1,4}/g)?.join(' ')}</code>
					<button
						type="button"
						class="icon-btn h-8 w-8"
						aria-label="Copy key"
						onclick={async () => (copied = await copyText(begin!.secret))}
					>
						<Icon name={copied ? 'check' : 'copy'} size={16} />
					</button>
				</div>
			</details>
			<form class="flex gap-2" onsubmit={confirm}>
				<input
					class="input max-w-40 text-center font-code tracking-[0.25em]"
					bind:value={code}
					inputmode="numeric"
					autocomplete="one-time-code"
					maxlength="7"
					placeholder="123456"
					aria-label="6-digit code"
					required
				/>
				<button class="btn btn-primary" disabled={busy || code.replace(/\s/g, '').length < 6}>Turn on</button>
			</form>
			{#if err}<p class="field-error" role="alert">{err}</p>{/if}
		</div>
	</div>
{:else if err}
	<div class="space-y-3">
		<p class="field-error">{err}</p>
		<button type="button" class="btn" onclick={start}>Try again</button>
	</div>
{:else}
	<div class="skeleton h-44 w-44 rounded-lg"></div>
{/if}
