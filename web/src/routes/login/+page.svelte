<script lang="ts">
	import { goto } from '$app/navigation';
	import { api, type ApiError } from '#lib/api.ts';
	import { getPasskey, passkeyError, passkeysSupported } from '#lib/passkey.ts';
	import type { LoginResponse, MfaMethod } from '#lib/types.ts';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();

	let username = $state('');
	let password = $state('');
	let showPw = $state(false);
	let busy = $state(false);
	let err = $state('');
	let mfa = $state<{ token: string; methods: MfaMethod[] } | null>(null);
	let method = $state<'totp' | 'recovery'>('totp');
	let code = $state('');
	const canPasskey = $derived(!!mfa?.methods.includes('passkey') && passkeysSupported());

	function explain(e: unknown) {
		const a = e as ApiError;
		if (a.error === 'mfa_setup_required')
			return "You're signing in from outside your home network, and this account doesn't have two-step sign-in yet. Sign in once at home or over your VPN, then turn it on in Settings → Account.";
		if (a.error === 'rate_limited') return 'Too many attempts. Wait a minute, then try again.';
		if (a.status === 401 && !mfa) return "That username and password don't match. Check them and try again.";
		return a.message || 'Signing in did not work. Try again.';
	}

	async function done(r: LoginResponse) {
		if (r.status === 'mfa_required' && r.mfa_token) {
			mfa = { token: r.mfa_token, methods: r.methods };
			method = r.methods.includes('totp') ? 'totp' : 'recovery';
			code = '';
			return;
		}
		await goto(data.next, { replace: true, refreshAll: true });
	}

	async function run(fn: () => Promise<LoginResponse>) {
		busy = true;
		err = '';
		try {
			await done(await fn());
		} catch (e) {
			err = explain(e);
		} finally {
			busy = false;
		}
	}

	function signIn(e: SubmitEvent) {
		e.preventDefault();
		run(() => api.login({ username: username.trim(), password }));
	}

	function verify(e: SubmitEvent) {
		e.preventDefault();
		run(() => api.mfa({ mfa_token: mfa!.token, method, code: code.replace(/\s/g, '') }));
	}

	async function usePasskey() {
		busy = true;
		err = '';
		try {
			const opts = await api.passkeyLoginOptions({ mfa_token: mfa!.token });
			const passkey = await getPasskey(opts).catch((e) => {
				throw new Error(passkeyError(e));
			});
			await done(await api.mfa({ mfa_token: mfa!.token, method: 'passkey', passkey }));
		} catch (e) {
			err = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>Sign in · {data.info.name}</title></svelte:head>

<main class="grid min-h-dvh place-items-center px-4 py-10">
	<div class="w-full max-w-sm">
		<div class="mb-8 flex flex-col items-center text-center">
			<span class="mb-4 grid size-14 place-items-center rounded-xl bg-primary-container text-primary">
				<Icon name="cloud" size={30} filled />
			</span>
			<h1 class="text-headline">{mfa ? 'Two-step sign-in' : `Sign in to ${data.info.name}`}</h1>
			<p class="mt-1 text-muted">
				{mfa ? 'One more step to make sure it’s you.' : 'Your photos, files and share links.'}
			</p>
		</div>

		<div class="card p-5 sm:p-6">
			{#if !mfa}
				<form class="space-y-4" onsubmit={signIn}>
					<label class="block">
						<span class="label">Username</span>
						<!-- svelte-ignore a11y_autofocus -->
						<input class="input" bind:value={username} autocomplete="username" autocapitalize="none" spellcheck="false" required autofocus />
					</label>
					<label class="block">
						<span class="label">Password</span>
						<span class="relative block">
							<input class="input pr-12" type={showPw ? 'text' : 'password'} bind:value={password} autocomplete="current-password" required />
							<button
								type="button"
								class="icon-btn absolute top-0.5 right-0.5 text-muted"
								aria-label={showPw ? 'Hide password' : 'Show password'}
								aria-pressed={showPw}
								onclick={() => (showPw = !showPw)}><Icon name="eye" size={18} /></button
							>
						</span>
					</label>
					{#if err}<p class="field-error" role="alert">{err}</p>{/if}
					<button class="btn btn-primary btn-block min-h-11" disabled={busy || !username || !password}>
						{#if busy}<span class="spinner"></span>{/if} Sign in
					</button>
				</form>
			{:else}
				<div class="space-y-4">
					{#if canPasskey}
						<button type="button" class="btn btn-primary btn-block min-h-11" onclick={usePasskey} disabled={busy}>
							<Icon name="key" size={18} /> Use your passkey
						</button>
						<div class="flex items-center gap-3 text-caption text-faint" aria-hidden="true">
							<span class="h-px flex-1 bg-outline"></span>or<span class="h-px flex-1 bg-outline"></span>
						</div>
					{/if}
					<form class="space-y-4" onsubmit={verify}>
						{#if method === 'totp'}
							<label class="block">
								<span class="label">Code from your authenticator app</span>
								<!-- svelte-ignore a11y_autofocus -->
								<input
									class="input text-center font-code text-title tracking-[0.3em]"
									bind:value={code}
									inputmode="numeric"
									autocomplete="one-time-code"
									maxlength="7"
									placeholder="123456"
									required
									autofocus={!canPasskey}
								/>
							</label>
						{:else}
							<label class="block">
								<span class="label">Recovery code</span>
								<!-- svelte-ignore a11y_autofocus -->
								<input class="input font-code" bind:value={code} autocomplete="off" autocapitalize="characters" spellcheck="false" required autofocus />
								<span class="hint mt-1 block">One of the codes you saved when you turned on two-step sign-in. Each works once.</span>
							</label>
						{/if}
						{#if err}<p class="field-error" role="alert">{err}</p>{/if}
						<button class="btn btn-block min-h-11 {canPasskey ? '' : 'btn-primary'}" disabled={busy || !code.trim()}>
							{#if busy}<span class="spinner"></span>{/if} Verify
						</button>
					</form>
					<div class="flex flex-wrap justify-between gap-2">
						<button type="button" class="btn btn-ghost btn-sm -ml-3" onclick={() => ((mfa = null), (err = ''))}>
							<Icon name="arrow-left" size={16} /> Back
						</button>
						{#if mfa.methods.includes('recovery') && mfa.methods.includes('totp')}
							<button
								type="button"
								class="btn btn-ghost btn-sm -mr-3"
								onclick={() => {
									method = method === 'totp' ? 'recovery' : 'totp';
									code = '';
									err = '';
								}}>{method === 'totp' ? 'Use a recovery code' : 'Use the app code'}</button
							>
						{/if}
					</div>
				</div>
			{/if}
		</div>
		<p class="mt-6 text-center hint">Forgot your password? Ask the person who runs this Cloudform to reset it.</p>
	</div>
</main>
