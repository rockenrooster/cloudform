<script lang="ts">
	import { invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '#lib/api.ts';
	import { createPasskey, passkeyError, passkeysSupported } from '#lib/passkey.ts';
	import { ago, fmtDay } from '#lib/format.ts';
	import { confirmDialog, promptDialog, report, toast } from '#lib/state.svelte.ts';
	import type { AccountPatch, PasskeyInfo, SessionInfo } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Dialog from '#lib/components/Dialog.svelte';
	import TotpSetup from '#lib/components/TotpSetup.svelte';
	import RecoveryCodes from '#lib/components/RecoveryCodes.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();
	const user = $derived(page.data.me!.user);

	let current = $state('');
	let next = $state('');
	let again = $state('');
	let pwBusy = $state(false);
	let pwErr = $state('');
	let totpOpen = $state(false);
	let totpPassword = $state<string | undefined>(undefined);
	let codes = $state<string[] | null>(null);
	let codesOpen = $state(false);

	async function changePassword(e: SubmitEvent) {
		e.preventDefault();
		pwBusy = true;
		pwErr = '';
		try {
			await api.changePassword({ current, new: next });
			current = next = again = '';
			toast('Password changed');
		} catch (err) {
			pwErr = (err as Error).message;
		} finally {
			pwBusy = false;
		}
	}

	const askPassword = (title: string, body: string, confirm: string) =>
		promptDialog({ title, body, input: { label: 'Your password', type: 'password' }, confirm });

	async function replaceTotp() {
		const password = await askPassword(
			'Move to a new authenticator app?',
			'Your current app keeps working until the new one shows its first code.',
			'Continue'
		);
		if (!password) return;
		totpPassword = password;
		totpOpen = true;
	}

	async function newCodes() {
		const password = await askPassword('Get new recovery codes?', 'Your old codes stop working.', 'Get new codes');
		if (!password) return;
		try {
			codes = (await api.newRecoveryCodes({ password })).codes;
			codesOpen = true;
			invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	async function addPasskey() {
		const name = await promptDialog({
			title: 'Add a passkey',
			body: 'Your device asks for your fingerprint, face or PIN. The passkey stays on the device.',
			input: { label: 'Name', value: 'This device', hint: 'So you can tell your passkeys apart, like “Work laptop”.' },
			confirm: 'Continue'
		});
		if (!name) return;
		try {
			const opts = await api.passkeyOptions();
			const credential = await createPasskey(opts).catch((e) => {
				throw new Error(passkeyError(e));
			});
			await api.passkeyFinish({ name, credential });
			toast('Passkey added');
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	async function removePasskey(p: PasskeyInfo) {
		if (!(await confirmDialog({ title: `Remove “${p.name}”?`, body: 'You can no longer sign in with it.', confirm: 'Remove', danger: true }))) return;
		try {
			await api.deletePasskey(p.id);
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	async function revoke(s: SessionInfo) {
		try {
			await api.revokeSession(s.id);
			toast('Signed out that device');
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	function deviceName(ua: string) {
		const browser = /Edg\//.test(ua) ? 'Edge' : /Firefox\//.test(ua) ? 'Firefox' : /Chrome\//.test(ua) ? 'Chrome' : /Safari\//.test(ua) ? 'Safari' : 'A browser';
		const os = /Android/.test(ua) ? 'Android' : /iPhone|iPad/.test(ua) ? 'iPhone or iPad' : /Windows/.test(ua) ? 'Windows' : /Mac OS X/.test(ua) ? 'Mac' : /Linux/.test(ua) ? 'Linux' : '';
		return os ? `${browser} on ${os}` : browser;
	}

	// Albums you make: shown to everyone who sees their photos, and changeable by them, when you say so.
	let sharing = $state(false);
	async function setSharing(b: AccountPatch) {
		sharing = true;
		try {
			await api.patchAccount(b);
			await invalidateAll();
			toast(b.share_albums === false ? 'Your albums are only yours again' : 'Album sharing changed');
		} catch (err) {
			report(err);
		} finally {
			sharing = false;
		}
	}

	async function signOut() {
		try {
			await api.logout();
		} catch {
			/* signing out anyway */
		}
		location.assign('/login');
	}
</script>

<PageHeader title="Account" back="/settings" />

<div class="mx-auto max-w-3xl space-y-4 px-3 py-4 sm:px-5">
	<section class="card flex items-center gap-4 p-5">
		<span class="grid size-12 shrink-0 place-items-center rounded-full bg-accent text-title text-white">{user.display_name.slice(0, 1).toUpperCase()}</span>
		<div class="min-w-0 flex-1">
			<p class="truncate text-title">{user.display_name}</p>
			<p class="hint">{user.username} · {user.is_admin ? 'Admin' : 'Family member'}</p>
		</div>
		<button type="button" class="btn" onclick={signOut}><Icon name="log-out" size={16} /> Sign out</button>
	</section>

	<section class="card p-5">
		<h2 class="text-title">Albums</h2>
		<p class="hint mt-1">Albums you make are only yours until you share them.</p>
		<label class="mt-4 flex items-start gap-3">
			<span class="min-w-0 flex-1">
				<span class="block font-semibold">Share my albums</span>
				<span class="hint">Everyone who sees the photos in an album you made sees the album too.</span>
			</span>
			<input
				type="checkbox"
				role="switch"
				class="switch"
				checked={user.share_albums}
				disabled={sharing}
				onchange={(e) => setSharing(e.currentTarget.checked ? { share_albums: true } : { share_albums: false, share_albums_edit: false })}
			/>
		</label>
		{#if user.share_albums}
			<label class="mt-3 flex items-start gap-3 border-t border-outline pt-3">
				<span class="min-w-0 flex-1">
					<span class="block font-semibold">Let them change my albums</span>
					<span class="hint">They can rename them, pick covers, and add or take out photos, but not delete them.</span>
				</span>
				<input
					type="checkbox"
					role="switch"
					class="switch"
					checked={user.share_albums_edit}
					disabled={sharing}
					onchange={(e) => setSharing({ share_albums_edit: e.currentTarget.checked })}
				/>
			</label>
		{/if}
	</section>

	<section class="card p-5">
		<h2 class="text-title">Two-step sign-in</h2>
		<p class="hint mt-1">Every sign-in asks for a code from your authenticator app. A passkey works too, once added.</p>
		<ul class="mt-2 divide-y divide-outline">
			<li class="flex flex-wrap items-center gap-3 py-4">
				<Icon name="shield-check" class="text-muted" />
				<div class="min-w-0 flex-1">
					<p class="font-semibold">Authenticator app</p>
					<p class="hint">{user.has_totp ? 'On. Your app shows a new 6-digit code every 30 seconds.' : 'Off'}</p>
				</div>
				{#if user.has_totp}
					<button type="button" class="btn btn-sm" onclick={replaceTotp}>Replace</button>
				{:else}
					<button type="button" class="btn btn-sm btn-primary" onclick={() => ((totpPassword = undefined), (totpOpen = true))}>Set up</button>
				{/if}
			</li>
			<li class="py-4">
				<div class="flex flex-wrap items-center gap-3">
					<Icon name="key" class="text-muted" />
					<div class="min-w-0 flex-1">
						<p class="font-semibold">Passkeys</p>
						<p class="hint">Sign in with your fingerprint, face or device PIN.</p>
					</div>
					<button type="button" class="btn btn-sm" disabled={!passkeysSupported()} onclick={addPasskey}><Icon name="plus" size={16} /> Add</button>
				</div>
				{#if data.passkeys.length}
					<ul class="mt-3 space-y-1 pl-9">
						{#each data.passkeys as p (p.id)}
							<li class="flex items-center gap-3 rounded-md bg-surface2 px-3 py-2">
								<div class="min-w-0 flex-1">
									<p class="truncate">{p.name}</p>
									<p class="hint">Added {fmtDay(p.created_at)} · {p.last_used_at ? `last used ${ago(p.last_used_at)}` : 'not used yet'}</p>
								</div>
								<button type="button" class="icon-btn h-8 w-8 text-danger" aria-label="Remove {p.name}" onclick={() => removePasskey(p)}><Icon name="trash" size={16} /></button>
							</li>
						{/each}
					</ul>
				{:else if !passkeysSupported()}
					<p class="hint mt-2 pl-9">This browser can't make passkeys.</p>
				{/if}
			</li>
			<li class="flex flex-wrap items-center gap-3 py-4">
				<Icon name="file-text" class="text-muted" />
				<div class="min-w-0 flex-1">
					<p class="font-semibold">Recovery codes</p>
					<p class="hint {user.recovery_codes_left && user.recovery_codes_left < 3 ? 'text-warning' : ''}">
						{user.recovery_codes_left ? `${user.recovery_codes_left} left. Each signs you in once if you lose your phone.` : 'None yet. You get 10 when you set up the authenticator app.'}
					</p>
				</div>
				{#if user.has_totp}<button type="button" class="btn btn-sm" onclick={newCodes}>Get new codes</button>{/if}
			</li>
		</ul>
	</section>

	<section class="card p-5">
		<h2 class="text-title">Password</h2>
		<form class="mt-3 grid gap-3 sm:grid-cols-3" onsubmit={changePassword}>
			<input type="text" autocomplete="username" value={user.username} hidden readonly />
			<label class="block">
				<span class="label">Current password</span>
				<input class="input" type="password" bind:value={current} autocomplete="current-password" required />
			</label>
			<label class="block">
				<span class="label">New password</span>
				<input class="input" type="password" bind:value={next} autocomplete="new-password" minlength="10" required />
			</label>
			<label class="block">
				<span class="label">New password again</span>
				<input class="input" type="password" bind:value={again} autocomplete="new-password" required aria-invalid={!!again && again !== next} />
			</label>
			<div class="flex flex-wrap items-center gap-3 sm:col-span-3">
				<button class="btn btn-primary" disabled={pwBusy || next.length < 10 || next !== again || !current}>Change password</button>
				{#if pwErr}<p class="field-error" role="alert">{pwErr}</p>
				{:else if again && again !== next}<p class="field-error">The new passwords don't match yet.</p>
				{:else}<p class="hint">At least 10 characters.</p>{/if}
			</div>
		</form>
	</section>

	<section class="card p-5">
		<h2 class="text-title">Where you're signed in</h2>
		<ul class="mt-2 divide-y divide-outline">
			{#each data.sessions as s (s.id)}
				<li class="flex flex-wrap items-center gap-3 py-3">
					<Icon name={/Android|iPhone/.test(s.user_agent) ? 'phone' : 'server'} class="text-muted" />
					<div class="min-w-0 flex-1">
						<p class="font-semibold">{deviceName(s.user_agent)} {#if s.current}<span class="badge badge-ok ml-1">This browser</span>{/if}</p>
						<p class="hint">{s.ip} · active {ago(s.last_seen_at)} · signed in {fmtDay(s.created_at)}</p>
					</div>
					{#if !s.current}<button type="button" class="btn btn-sm" onclick={() => revoke(s)}>Sign out</button>{/if}
				</li>
			{/each}
		</ul>
	</section>
</div>

<Dialog bind:open={totpOpen} title="Set up an authenticator app" size="md">
	<TotpSetup
		password={totpPassword}
		ondone={() => {
			totpOpen = false;
			invalidateAll();
		}}
	/>
</Dialog>

<Dialog bind:open={codesOpen} title="New recovery codes" size="sm">
	{#if codes}<RecoveryCodes {codes} />{/if}
	{#snippet footer()}<button type="button" class="btn btn-primary" onclick={() => (codesOpen = false)}>I saved them</button>{/snippet}
</Dialog>
