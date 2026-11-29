<script lang="ts">
	import { goto } from '$app/navigation';
	import { api } from '#lib/api.ts';
	import type { NewLibrary } from '#lib/types.ts';
	import Icon from '#lib/components/Icon.svelte';
	import FolderPicker from '#lib/components/FolderPicker.svelte';
	import TotpSetup from '#lib/components/TotpSetup.svelte';
	import PairPhone from '#lib/components/PairPhone.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';

	let { data } = $props();

	const steps = ['Name', 'Folders', 'Account', 'Security', 'Phone'];
	let step = $state(0);
	let serverName = $state('Cloudform');
	let libraries = $state<NewLibrary[]>([]);
	let picking = $state(false);
	let displayName = $state('');
	let username = $state('');
	let password = $state('');
	let confirm = $state('');
	let busy = $state(false);
	let err = $state('');
	let secure = $state(false);

	const pwShort = $derived(password.length > 0 && password.length < 8);
	const pwMismatch = $derived(confirm.length > 0 && confirm !== password);
	const accountOk = $derived(!!username.trim() && password.length >= 8 && confirm === password);
	const anyWritable = $derived(libraries.some((l) => l.writable));

	function addFolder(path: string) {
		if (libraries.some((l) => l.path.toLowerCase() === path.toLowerCase())) return;
		const name = path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || path;
		libraries.push({ name, path, writable: libraries.length === 0 });
	}

	async function createAccount(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		err = '';
		try {
			await api.setup({
				username: username.trim(),
				display_name: displayName.trim() || username.trim(),
				password,
				server_name: serverName.trim() || null,
				libraries
			});
			step = 3;
		} catch (e) {
			err = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>Set up Cloudform</title></svelte:head>

<main class="mx-auto flex min-h-dvh max-w-2xl flex-col px-4 py-8 sm:py-14">
	<div class="mb-8 flex items-center gap-3">
		<span class="grid size-10 place-items-center rounded-lg bg-primary-container text-primary"><Icon name="cloud" size={22} filled /></span>
		<span class="text-title">Set up Cloudform</span>
	</div>

	<ol class="mb-8 grid grid-cols-5 gap-2" aria-label="Setup steps">
		{#each steps as s, i (s)}
			<li class="min-w-0" aria-current={i === step ? 'step' : undefined}>
				<span class="block h-1 rounded-full {i <= step ? 'bg-primary' : 'bg-surface3'}"></span>
				<span class="mt-1.5 block truncate text-caption {i === step ? 'font-semibold text-text' : 'text-faint'}">{s}</span>
			</li>
		{/each}
	</ol>

	<section class="card flex-1 p-5 sm:p-8">
		{#if !data.info.home}
			<EmptyState icon="lock" tone="warn" title="Set up from home" body="For safety, Cloudform can only be set up from a browser on the same network as this PC. Open this page on the PC itself, or on a device on your home Wi-Fi." />
		{:else if step === 0}
			<h1 class="text-headline">Welcome</h1>
			<p class="mt-2 text-muted">
				Cloudform backs up your family's phones into folders on this PC, shows everything as one gallery, and makes share links for
				friends. Setup takes about two minutes.
			</p>
			<form
				class="mt-8 space-y-6"
				onsubmit={(e) => {
					e.preventDefault();
					step = 1;
				}}
			>
				<label class="block">
					<span class="label">Name this server</span>
					<input class="input" bind:value={serverName} maxlength="60" placeholder="Cloudform" />
					<span class="hint mt-1 block">Shown on the sign-in page, in the phone app and on share pages.</span>
				</label>
				<div class="flex justify-end"><button class="btn btn-primary">Get started <Icon name="chevron-right" size={18} /></button></div>
			</form>
		{:else if step === 1}
			<h1 class="text-headline">Where are your photos?</h1>
			<p class="mt-2 text-muted">
				Add the folders that hold your photos and videos. Cloudform reads them in place; nothing is copied or moved.
			</p>
			<ul class="mt-6 space-y-3">
				{#each libraries as l, i (l.path)}
					<li class="rounded-lg border border-outline bg-surface2 p-4">
						<div class="flex items-start gap-3">
							<Icon name="folder" class="mt-2.5 shrink-0 text-primary" />
							<div class="min-w-0 flex-1 space-y-3">
								<label class="block">
									<span class="sr-only">Library name</span>
									<input class="input" bind:value={l.name} aria-label="Library name" />
								</label>
								<p class="truncate font-code text-caption text-muted" title={l.path}>{l.path}</p>
								<label class="flex items-start gap-3">
									<span class="min-w-0 flex-1">
										<span class="block font-semibold">{l.writable ? 'Writable' : 'Read-only'}</span>
										<span class="hint">
											{l.writable
												? 'Phones back up into it, and you can upload, rename and delete files here.'
												: 'Cloudform only reads it: browse and share, never changes a file.'}
										</span>
									</span>
									<input type="checkbox" role="switch" class="switch" bind:checked={l.writable} aria-label="Writable" />
								</label>
							</div>
							<button type="button" class="icon-btn -mt-1 -mr-2 text-muted" aria-label="Remove {l.name}" onclick={() => libraries.splice(i, 1)}>
								<Icon name="x" />
							</button>
						</div>
					</li>
				{/each}
			</ul>
			<button type="button" class="btn mt-4" onclick={() => (picking = true)}><Icon name="folder-plus" size={18} /> Add a folder</button>
			{#if libraries.length && !anyWritable}
				<p class="hint mt-3 text-warning">No folder is writable yet, so phones will have nowhere to back up. That's fine if you only want to browse.</p>
			{/if}
			<div class="mt-8 flex justify-between">
				<button type="button" class="btn btn-ghost" onclick={() => (step = 0)}>Back</button>
				<button type="button" class="btn btn-primary" disabled={!libraries.length} onclick={() => (step = 2)}>Next <Icon name="chevron-right" size={18} /></button>
			</div>
		{:else if step === 2}
			<h1 class="text-headline">Your account</h1>
			<p class="mt-2 text-muted">You'll be the admin: you add family accounts and change settings later.</p>
			<form class="mt-6 space-y-4" onsubmit={createAccount}>
				<label class="block">
					<span class="label">Your name</span>
					<input class="input" bind:value={displayName} autocomplete="name" placeholder="Shown to your family" />
				</label>
				<label class="block">
					<span class="label">Username</span>
					<input class="input" bind:value={username} autocomplete="username" autocapitalize="none" spellcheck="false" required />
				</label>
				<label class="block">
					<span class="label">Password</span>
					<input class="input" type="password" bind:value={password} autocomplete="new-password" required minlength="8" aria-invalid={pwShort} />
					<span class="hint mt-1 block {pwShort ? 'text-danger' : ''}">At least 8 characters. A short sentence is easy to remember and hard to guess.</span>
				</label>
				<label class="block">
					<span class="label">Password again</span>
					<input class="input" type="password" bind:value={confirm} autocomplete="new-password" required aria-invalid={pwMismatch} />
					{#if pwMismatch}<span class="field-error mt-1 block">The passwords don't match yet.</span>{/if}
				</label>
				{#if err}<p class="field-error" role="alert">{err}</p>{/if}
				<div class="flex justify-between pt-4">
					<button type="button" class="btn btn-ghost" onclick={() => (step = 1)}>Back</button>
					<button class="btn btn-primary" disabled={busy || !accountOk}>{busy ? 'Creating…' : 'Create account'}</button>
				</div>
			</form>
		{:else if step === 3}
			<h1 class="text-headline">Protect your account</h1>
			<p class="mt-2 text-muted">
				Two-step sign-in asks for a code from your phone when you sign in from outside your home. It's required before you can sign
				in from away, so it's easiest to turn on now.
			</p>
			<div class="mt-6">
				{#if secure}
					<p class="flex items-center gap-2 font-semibold text-success"><Icon name="check-circle" /> Two-step sign-in is on.</p>
				{:else}
					<TotpSetup ondone={() => ((secure = true), (step = 4))} />
				{/if}
			</div>
			<div class="mt-8 flex justify-end">
				<button type="button" class="btn btn-ghost" onclick={() => (step = 4)}>{secure ? 'Next' : 'Skip for now'}</button>
			</div>
		{:else}
			<h1 class="text-headline">Pair your phone</h1>
			<p class="mt-2 text-muted">Back up your phone's photos to this PC. You can pair more phones later in Settings → Devices.</p>
			<div class="mt-6"><PairPhone /></div>
			<div class="mt-8 flex justify-between">
				<button type="button" class="btn btn-ghost" onclick={() => goto('/', { refreshAll: true })}>Skip for now</button>
				<button type="button" class="btn btn-primary" onclick={() => goto('/', { refreshAll: true })}>Done <Icon name="check" size={18} /></button>
			</div>
		{/if}
	</section>
</main>

<FolderPicker bind:open={picking} onpick={addFolder} />
