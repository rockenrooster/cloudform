<script lang="ts">
	// Required once per account: nothing else works until an authenticator app is set up.
	import { goto } from '$app/navigation';
	import { api } from '#lib/api.ts';
	import TotpSetup from '#lib/components/TotpSetup.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();

	async function signOut() {
		try {
			await api.logout();
		} catch {
			/* signing out anyway */
		}
		location.assign('/login');
	}
</script>

<svelte:head><title>Set up two-step sign-in · CloudForm</title></svelte:head>

<main class="mx-auto flex min-h-dvh max-w-2xl flex-col px-4 py-8 sm:py-14">
	<section class="card p-5 sm:p-7">
		<h1 class="text-headline">Set up two-step sign-in</h1>
		<p class="mt-2 text-muted">
			Every CloudForm account signs in with its password and a 6-digit code from an authenticator app, like Google Authenticator.
			Set it up once to continue, {data.me.user.display_name}.
		</p>
		<div class="mt-6">
			<TotpSetup ondone={() => goto('/', { replaceState: true, refreshAll: true })} />
		</div>
	</section>
	<button type="button" class="btn btn-ghost mt-6 self-start" onclick={signOut}><Icon name="log-out" size={18} /> Sign out</button>
</main>
