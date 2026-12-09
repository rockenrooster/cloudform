<script lang="ts">
	// QR pairing: the phone scans it, nothing typed. Codes last 5 minutes and work once. For a phone
	// that can't scan, the same code goes over as a link, or is typed into the app.
	import { onMount } from 'svelte';
	import { api } from '#lib/api.ts';
	import type { PairCode } from '#lib/types.ts';
	import Icon from '#lib/components/Icon.svelte';

	/**
	 * `trueform`: pair TrueForm for music sync instead of CloudForm's app.
	 * `user`: an admin pairs that account's phone; it backs up and browses as them.
	 */
	let { app, user }: { app?: 'trueform'; user?: { id: number; name: string } } = $props();
	let code = $state.raw<PairCode | null>(null);
	let err = $state('');
	let left = $state(0);
	let copied = $state(false);
	let linkInput = $state<HTMLInputElement>();
	/** What the app's "Enter a pairing code" asks for: the address without http://. */
	const address = $derived(code ? code.server_url.replace(/^https?:\/\//, '') : '');

	onMount(() => {
		fresh();
		const t = setInterval(() => (left = code ? Math.max(0, code.expires_at - Date.now()) : 0), 1000);
		return () => clearInterval(t);
	});

	async function fresh() {
		err = '';
		copied = false;
		try {
			code = await (user ? api.pairCodeFor(user.id) : api.pairCode(app));
			left = code.expires_at - Date.now();
		} catch (e) {
			err = (e as Error).message;
		}
	}

	async function copyLink() {
		try {
			await navigator.clipboard.writeText(code!.web_url);
		} catch {
			// Plain http (at home): no clipboard API, but a selected field still copies.
			linkInput?.select();
			document.execCommand('copy');
		}
		copied = true;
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
		<div class="mx-auto w-full max-w-72 sm:mx-0 sm:w-72">
			<div class="relative">
				{#if code}
					<!-- Big, on white, with its own margin: phones read it from a comfortable distance. -->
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
			{#if code}
				<p class="hint mt-2 text-center" aria-live="polite">
					{#if left > 0}Works once, for {mmss(left)} more{:else}This code expired. Get a new one.{/if}
				</p>
			{/if}
		</div>
		<div class="min-w-0 space-y-4">
			{#if app === 'trueform'}
				<ol class="list-decimal space-y-2 pl-5">
					<li>
						<span class="font-semibold">Install TrueForm on the phone.</span>
						<span class="block text-muted">
							It comes from
							{#if code}<a class="font-code font-semibold break-all text-primary" href={code.app_url} target="_blank" rel="noopener">{code.app_url}</a>{:else}its GitHub releases{/if}.
						</span>
					</li>
					<li>
						<span class="font-semibold">In TrueForm, open Settings → Sync → Sync with your PC, tap Scan the code and point the phone at this code.</span>
						<span class="block text-muted">The phone pairs on its own; nothing to type.</span>
					</li>
				</ol>
			{:else}
				{#if user}
					<p>The phone pairs as <span class="font-semibold">{user.name}</span>: it backs up to their folders and shows only what they can see.</p>
				{/if}
				<div class="space-y-1">
					<p class="font-semibold">Point the phone's camera at the code.</p>
					<p class="text-muted">
						In the CloudForm app, tap Scan pairing code. No app yet? Scan it with the phone's own camera app instead: the page it
						opens offers the app.
					</p>
				</div>
				{#if code}
					<div class="space-y-1.5 border-t border-outline pt-4">
						<p class="font-semibold">Can't scan? Send the phone this link</p>
						<div class="flex gap-2">
							<input
								bind:this={linkInput}
								class="input min-w-0 flex-1 font-code"
								readonly
								value={code.web_url}
								aria-label="Pairing link"
								onfocus={(e) => e.currentTarget.select()}
							/>
							<button type="button" class="btn btn-primary shrink-0" onclick={copyLink}>
								<Icon name={copied ? 'check' : 'copy'} size={16} />
								{copied ? 'Copied' : 'Copy'}
							</button>
						</div>
						<p class="hint">On the phone, open it and tap Open CloudForm, or paste it into the app.</p>
					</div>
					<div class="space-y-1.5">
						<p class="font-semibold">Or type it in the app</p>
						<p class="text-muted">Tap Enter a pairing code, then:</p>
						<dl class="grid grid-cols-[auto_1fr] items-baseline gap-x-4 gap-y-1">
							<dt class="text-label text-muted">Address</dt>
							<dd class="font-code text-title font-semibold break-all select-all">{address}</dd>
							<dt class="text-label text-muted">Code</dt>
							<dd class="font-code text-title font-semibold tracking-wider select-all">{code.code}</dd>
						</dl>
					</div>
				{/if}
			{/if}
		</div>
	</div>
{/if}
