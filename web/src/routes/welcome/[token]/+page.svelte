<script lang="ts">
	import { goto } from '$app/navigation';
	import { api, type ApiError } from '#lib/api.ts';
	import Icon from '#lib/components/Icon.svelte';
	import Logo from '#lib/components/Logo.svelte';

	let { data } = $props();
	let password = $state('');
	let showPw = $state(false);
	let busy = $state(false);
	let err = $state('');

	const until = (ms: number) => new Date(ms).toLocaleString(undefined, { weekday: 'short', hour: 'numeric', minute: '2-digit' });

	async function start(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		err = '';
		try {
			await api.setupLinkSignIn(data.token, password);
			// Signed in, with one thing left to do: the authenticator app.
			await goto('/two-step', { replace: true, refreshAll: true });
		} catch (e) {
			const a = e as ApiError;
			err = a.error === 'rate_limited' ? 'Too many tries. Wait a little, then try again.' : a.message || "That didn't work. Try again.";
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>Welcome · Cloudform</title></svelte:head>

<main class="grid min-h-dvh place-items-center px-4 py-10">
	<div class="w-full max-w-sm">
		<div class="mb-8 flex flex-col items-center text-center">
			<Logo size={56} class="mb-4" />
			{#if data.link}
				<h1 class="text-headline">Welcome, {data.link.display_name}</h1>
				<p class="mt-1 text-muted">Your Cloudform account is ready. Two quick steps and you're in.</p>
			{:else}
				<h1 class="text-headline">This link doesn't work</h1>
			{/if}
		</div>

		<div class="card p-5 sm:p-6">
			{#if data.link}
				<ol class="mb-5 space-y-1.5 text-label">
					<li class="flex gap-2"><span class="step">1</span>Enter the password you were given.</li>
					<li class="flex gap-2">
						<span class="step">2</span>Set up two-step sign-in with an authenticator app (like Google Authenticator) on your phone.
					</li>
				</ol>
				<form class="space-y-4" onsubmit={start}>
					<label class="block">
						<span class="label">Username</span>
						<input class="input" value={data.link.username} autocomplete="username" readonly />
					</label>
					<label class="block">
						<span class="label">Password</span>
						<span class="relative block">
							<!-- svelte-ignore a11y_autofocus -->
							<input class="input pr-12" type={showPw ? 'text' : 'password'} bind:value={password} autocomplete="current-password" required autofocus />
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
					<button class="btn btn-primary btn-block min-h-11" disabled={busy || !password}>
						{#if busy}<span class="spinner"></span>{/if} Continue
					</button>
					<p class="hint text-center">This link works once, until {until(data.link.expires_at)}.</p>
				</form>
			{:else}
				<p>{data.problem}</p>
				<a class="btn btn-block mt-5" href="/login">Go to sign in</a>
			{/if}
		</div>
	</div>
</main>

<style>
	.step {
		display: inline-grid;
		place-items: center;
		flex: none;
		width: 1.4rem;
		height: 1.4rem;
		border-radius: 999px;
		background: var(--c-primary-container);
		color: var(--c-on-primary-container);
		font-weight: 600;
		font-size: 0.8rem;
	}
</style>
