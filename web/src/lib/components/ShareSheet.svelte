<script lang="ts">
	// One tap makes the link; expiry, password, downloads and location are one more tap away.
	import { untrack } from 'svelte';
	import { api } from '#lib/api.ts';
	import { copyText } from '#lib/actions.ts';
	import { fmtDay, homeOnly, plural } from '#lib/format.ts';
	import { confirmDialog, report } from '#lib/state.svelte.ts';
	import type { ShareInfo, SharePatch, ShareTarget } from '#lib/types.ts';
	import Dialog from '#lib/components/Dialog.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let {
		open = $bindable(false),
		target,
		title = '',
		existing = null,
		onchange
	}: {
		open?: boolean;
		target?: ShareTarget;
		title?: string;
		/** Edit this link instead of making a new one. */
		existing?: ShareInfo | null;
		onchange?: (s: ShareInfo) => void;
	} = $props();

	let link = $state<ShareInfo | null>(null);
	let busy = $state(false);
	let err = $state('');
	let options = $state(false);
	let copied = $state(false);
	let password = $state('');
	let customDate = $state('');
	const canShare = typeof navigator !== 'undefined' && 'share' in navigator;

	$effect(() => {
		if (open) untrack(start);
	});

	async function start() {
		err = '';
		copied = false;
		password = '';
		customDate = '';
		options = !!existing;
		if (existing) {
			link = existing;
			return;
		}
		link = null;
		busy = true;
		try {
			link = await api.createShare({ target: target!, title: title || null });
			onchange?.(link);
		} catch (e) {
			err = (e as Error).message;
		} finally {
			busy = false;
		}
	}

	async function update(p: SharePatch) {
		if (!link) return;
		try {
			link = await api.patchShare(link.id, p);
			onchange?.(link);
		} catch (e) {
			report(e);
		}
	}

	async function copy() {
		if (link && (await copyText(link.url))) {
			copied = true;
			setTimeout(() => (copied = false), 2000);
		}
	}

	async function revoke() {
		if (!link) return;
		const ok = await confirmDialog({
			title: 'Stop sharing?',
			body: 'The link stops working for everyone right away. Your files are not touched.',
			confirm: 'Stop sharing',
			danger: true
		});
		if (!ok) return;
		try {
			await api.revokeShare(link.id);
			onchange?.({ ...link, revoked: true });
			open = false;
		} catch (e) {
			report(e);
		}
	}

	const what = $derived.by(() => {
		const t = link?.target ?? target;
		if (!t) return 'this';
		if (t.type === 'items') return t.uids.length === 1 ? 'this photo' : `these ${plural(t.uids.length, 'item')}`;
		return `this ${t.type}`;
	});

	const days = (n: number) => Date.now() + n * 86_400_000;
	const presets = [
		{ label: 'Never', at: () => 0 },
		{ label: '1 day', at: () => days(1) },
		{ label: '1 week', at: () => days(7) },
		{ label: '30 days', at: () => days(30) }
	];
</script>

<Dialog bind:open title={existing ? 'Edit link' : 'Share link'} size="sm">
	{#if busy}
		<div class="flex flex-col items-center gap-3 py-10 text-muted">
			<span class="spinner"></span>
			<p>Making a link…</p>
		</div>
	{:else if err}
		<div class="space-y-4 py-4">
			<p class="field-error">{err}</p>
			<button type="button" class="btn" onclick={start}><Icon name="refresh" size={16} /> Try again</button>
		</div>
	{:else if link}
		<div class="space-y-4">
			<p class="text-muted">
				Anyone with this link can see {what}{link.allow_upload ? ' and add files to it' : ''} in a browser. They don't need an account.
			</p>
			<div class="flex gap-2">
				<input
					class="input font-code text-label"
					readonly
					value={link.url}
					aria-label="Share link"
					onfocus={(e) => e.currentTarget.select()}
				/>
				<button type="button" class="btn btn-primary" onclick={copy}>
					<Icon name={copied ? 'check' : 'copy'} size={16} />{copied ? 'Copied' : 'Copy'}
				</button>
			</div>
			{#if homeOnly(link.url)}
				<p class="field-error" role="alert">
					This link works only on your home network, and phones ask for "nearby devices" access to open it. Set your Public address in
					Settings → Network (like https://photos.example.com) so links work anywhere.
				</p>
			{/if}
			{#if canShare}
				<button type="button" class="btn btn-ghost -ml-2" onclick={() => navigator.share({ url: link!.url, title: link!.title }).catch(() => {})}>
					<Icon name="share" size={16} /> Send with another app
				</button>
			{/if}

			<div class="flex flex-wrap gap-1.5">
				<span class="badge">{link.expires_at ? `Expires ${fmtDay(link.expires_at)}` : 'Never expires'}</span>
				{#if link.has_password}<span class="badge badge-primary"><Icon name="lock" size={12} /> Password</span>{/if}
				{#if link.allow_upload}<span class="badge badge-primary"><Icon name="upload" size={12} /> People can add files</span>{/if}
				{#if !link.allow_download}<span class="badge">Downloads off</span>{/if}
				{#if link.show_location}<span class="badge badge-warn">Shows location</span>{/if}
			</div>

			<button type="button" class="row-link -mx-3 w-[calc(100%+1.5rem)]" aria-expanded={options} onclick={() => (options = !options)}>
				<Icon name="sliders" />
				<span class="flex-1 font-semibold">Link options</span>
				<Icon name={options ? 'chevron-up' : 'chevron-down'} />
			</button>

			{#if options}
				<div class="space-y-5">
					<fieldset>
						<legend class="label">Expires</legend>
						<div class="flex flex-wrap gap-1.5">
							{#each presets as p (p.label)}
								<button type="button" class="chip" onclick={() => update({ expires_at: p.at() })}>{p.label}</button>
							{/each}
							<input
								type="date"
								class="input min-h-8 w-auto py-0 text-label"
								aria-label="Expiry date"
								min={new Date().toISOString().slice(0, 10)}
								bind:value={customDate}
								onchange={() => customDate && update({ expires_at: new Date(customDate + 'T23:59:59').getTime() })}
							/>
						</div>
					</fieldset>

					<form
						class="space-y-1"
						onsubmit={(e) => {
							e.preventDefault();
							update({ password }).then(() => (password = ''));
						}}
					>
						<label class="label" for="share-pw">Password</label>
						<div class="flex gap-2">
							<input
								id="share-pw"
								class="input"
								type="password"
								autocomplete="new-password"
								placeholder={link.has_password ? 'Type a new password' : 'No password'}
								bind:value={password}
							/>
							<button class="btn" disabled={!password}>Set</button>
						</div>
						{#if link.has_password}
							<button type="button" class="btn btn-ghost btn-sm -ml-3 text-danger" onclick={() => update({ password: '' })}>
								Remove password
							</button>
						{:else}
							<p class="hint">Optional. People enter it once before they see anything.</p>
						{/if}
					</form>

					<label class="flex items-start gap-3">
						<span class="min-w-0 flex-1">
							<span class="block font-semibold">Allow downloads</span>
							<span class="hint">People can save originals and download everything as a zip.</span>
						</span>
						<input
							type="checkbox"
							role="switch"
							class="switch"
							checked={link.allow_download}
							onchange={(e) => update({ allow_download: e.currentTarget.checked })}
						/>
					</label>
					{#if link.target.type === 'folder'}
						<label class="flex items-start gap-3">
							<span class="min-w-0 flex-1">
								<span class="block font-semibold">Let people add files</span>
								<span class="hint">Read and write: they can upload files into this folder and its subfolders, but never change or delete anything.</span>
							</span>
							<input
								type="checkbox"
								role="switch"
								class="switch"
								checked={link.allow_upload ?? false}
								onchange={(e) => {
									const box = e.currentTarget;
									// A refusal (a read-only folder) puts the switch back.
									update({ allow_upload: box.checked }).then(() => (box.checked = link?.allow_upload ?? false));
								}}
							/>
						</label>
					{/if}
					<label class="flex items-start gap-3">
						<span class="min-w-0 flex-1">
							<span class="block font-semibold">Show location</span>
							<span class="hint">Off removes GPS data from downloads and hides places on the page.</span>
						</span>
						<input
							type="checkbox"
							role="switch"
							class="switch"
							checked={link.show_location}
							onchange={(e) => update({ show_location: e.currentTarget.checked })}
						/>
					</label>
					<label class="block">
						<span class="label">Title</span>
						<input class="input" value={link.title} onchange={(e) => update({ title: e.currentTarget.value })} />
						<span class="hint">Shown on the page and in chat previews.</span>
					</label>
				</div>
			{/if}

			<div class="flex items-center justify-between gap-2 border-t border-outline pt-4">
				<button type="button" class="btn btn-ghost -ml-3 text-danger" onclick={revoke}>Stop sharing</button>
				<button type="button" class="btn btn-primary" onclick={() => (open = false)}>Done</button>
			</div>
		</div>
	{/if}
</Dialog>
