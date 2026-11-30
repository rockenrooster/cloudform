<script lang="ts">
	import { untrack } from 'svelte';
	import { api } from '#lib/api.ts';
	import { ago, fmtDateTime, fmtDay } from '#lib/format.ts';
	import { hours, settingsForm } from '#lib/settings.svelte.ts';
	import { confirmDialog, net, report, toast } from '#lib/state.svelte.ts';
	import type { UpdateStatus } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Field from '#lib/components/Field.svelte';
	import SaveBar from '#lib/components/SaveBar.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();
	const f = settingsForm(() => data.settings);
	let status = $state<UpdateStatus>(untrack(() => data.status));
	$effect.pre(() => {
		status = data.status;
	});
	let busy = $state(false);
	let waiting = $state(false);
	let token = $state('');

	async function saveToken(value: string) {
		if (
			!value &&
			!(await confirmDialog({
				title: 'Remove the saved token?',
				body: "Cloudform can't see new releases in a private repository without it.",
				confirm: 'Remove token',
				danger: true
			}))
		)
			return;
		busy = true;
		try {
			status = await api.setUpdateToken(value);
			token = '';
			toast(value ? 'Token saved' : 'Token removed');
		} catch (e) {
			report(e);
		} finally {
			busy = false;
		}
	}

	const stateText: Record<string, string> = {
		idle: 'Up to date',
		checking: 'Checking…',
		downloading: 'Downloading…',
		ready: 'Ready to install',
		installing: 'Installing…',
		failed: 'Last update failed'
	};
	const newer = $derived(status.latest && status.latest.version !== status.current ? status.latest : null);
	const outcome: Record<string, [string, string]> = {
		installed: ['Installed', 'badge-ok'],
		rolled_back: ['Rolled back', 'badge-warn'],
		failed: ['Failed', 'badge-error']
	};

	async function check() {
		busy = true;
		try {
			status = await api.checkUpdates();
			if (!status.latest || status.latest.version === status.current) toast("You're up to date");
		} catch (e) {
			report(e);
		} finally {
			busy = false;
		}
	}

	async function install() {
		const ok = await confirmDialog({
			title: `Update to ${newer?.version}?`,
			body: 'Cloudform restarts, which takes a few seconds. Phones pick up their uploads where they left off. If the new version is not healthy within a minute, it switches back by itself.',
			confirm: 'Update now'
		});
		if (!ok) return;
		busy = true;
		try {
			const from = status.current;
			status = await api.installUpdate();
			waiting = true;
			for (let i = 0; i < 60; i++) {
				await new Promise((r) => setTimeout(r, 2000));
				const info = await api.info().catch(() => null);
				if (info && info.version !== from) {
					location.reload();
					return;
				}
			}
			waiting = false;
			toast('The update is taking longer than expected. Check the Health page.', { kind: 'error' });
		} catch (e) {
			report(e);
		} finally {
			busy = false;
		}
	}
</script>

<PageHeader title="Updates" subtitle="Server, web app and phone app update together" back="/settings" />

<div class="mx-auto max-w-3xl space-y-4 px-3 py-4 sm:px-5">
	{#if net.stale}
		<div class="flex flex-wrap items-center gap-3 rounded-lg border border-primary/50 bg-primary-container p-4 text-on-primary-container">
			<Icon name="refresh" />
			<p class="min-w-0 flex-1">A newer version is running on the server. Reload to use it.</p>
			<button type="button" class="btn btn-primary btn-sm" onclick={() => location.reload()}>Reload</button>
		</div>
	{/if}

	<section class="card p-5">
		<div class="flex flex-wrap items-start gap-4">
			<span class="grid size-12 shrink-0 place-items-center rounded-xl bg-primary-container text-primary"><Icon name="cloud" size={26} filled /></span>
			<div class="min-w-0 flex-1">
				<p class="text-headline">Cloudform {status.current}</p>
				<p class="hint">
					Web app {net.version || status.current} · {status.last_check ? `checked ${ago(status.last_check)}` : 'not checked yet'}
				</p>
				<span class="badge mt-2 {status.state === 'failed' ? 'badge-error' : status.state === 'ready' ? 'badge-primary' : 'badge-ok'}">
					{waiting ? 'Installing…' : (stateText[status.state] ?? status.state)}
				</span>
			</div>
			<button type="button" class="btn" disabled={busy || waiting} onclick={check}><Icon name="refresh" size={16} /> Check now</button>
		</div>
		{#if status.last_error}
			<p class="mt-4 rounded-lg bg-danger/12 p-3 text-label"><span class="font-semibold text-danger">Last error:</span> {status.last_error}</p>
		{/if}
		{#if !status.supervised}
			<p class="hint mt-4">Cloudform is running without its supervisor (for example from a terminal), so it can't swap versions itself. Install updates with the installer.</p>
		{/if}
	</section>

	{#if newer}
		<section class="card p-5">
			<div class="flex flex-wrap items-center gap-3">
				<div class="min-w-0 flex-1">
					<h2 class="text-title">Version {newer.version}</h2>
					<p class="hint">Released {fmtDay(newer.released_at)}</p>
				</div>
				{#if status.state === 'ready'}
					<button type="button" class="btn btn-primary" disabled={busy || waiting || !status.supervised} onclick={install}>
						{#if waiting}<span class="spinner"></span> Installing…{:else}<Icon name="download" size={16} /> Update now{/if}
					</button>
				{/if}
			</div>
			{#if waiting}<p class="mt-3 text-label text-muted">Restarting Cloudform. This page reloads by itself when the new version is running.</p>{/if}
			<div class="mt-4 rounded-lg bg-surface2 p-4 text-label whitespace-pre-line">{newer.notes || 'No release notes.'}</div>
			{#if status.state === 'ready' && f.draft.updates.auto_install}
				<p class="hint mt-3">Otherwise it installs by itself at {hours[f.draft.updates.quiet_hour]?.label}, when no uploads are running.</p>
			{/if}
		</section>
	{/if}

	<section class="card divide-y divide-outline px-5">
		<h2 class="pt-5 pb-1 text-title">Automatic updates</h2>
		<Field label="Install updates by themselves" hint="Signed releases install at the quiet hour. A bad release rolls itself back." for="auto">
			<input id="auto" type="checkbox" role="switch" class="switch" bind:checked={f.draft.updates.auto_install} />
		</Field>
		<Field label="Quiet hour" hint="When automatic updates install." for="quiet">
			<select id="quiet" class="input" bind:value={f.draft.updates.quiet_hour} disabled={!f.draft.updates.auto_install}>
				{#each hours as h (h.value)}<option value={h.value}>{h.label}</option>{/each}
			</select>
		</Field>
		<Field label="Early versions" hint="Get pre-releases first. They may have rough edges." for="beta">
			<input id="beta" type="checkbox" role="switch" class="switch" bind:checked={f.draft.updates.beta} />
		</Field>
		<details class="py-4">
			<summary class="font-semibold text-muted">Advanced</summary>
			<div class="divide-y divide-outline">
				<Field label="Release repository" hint="owner/name of the GitHub repository with signed releases." for="repo">
					<input id="repo" class="input font-code" bind:value={f.draft.updates.github_repo} spellcheck="false" />
				</Field>
				<Field
					label="GitHub token"
					hint={status.token_set
						? status.token_expires_at
							? `Saved, encrypted on this PC. Expires ${fmtDay(status.token_expires_at)}.`
							: 'Saved, encrypted on this PC.'
						: 'Only for a private release repository: a read-only token, stored encrypted on this PC.'}
					for="tok"
				>
					<div class="flex gap-2">
						<input id="tok" class="input font-code" type="password" bind:value={token} autocomplete="off" placeholder={status.token_set ? '••••••••' : ''} />
						<button type="button" class="btn" disabled={!token || busy} onclick={() => saveToken(token.trim())}>Save</button>
						{#if status.token_set}<button type="button" class="btn btn-ghost" disabled={busy} onclick={() => saveToken('')}>Remove</button>{/if}
					</div>
				</Field>
				<Field label="Release feed address" hint="For testing only. Releases must still carry a valid signature." for="feed">
					<input
						id="feed"
						class="input font-code"
						type="url"
						value={f.draft.updates.feed_url ?? ''}
						oninput={(e) => (f.draft.updates.feed_url = e.currentTarget.value.trim() || null)}
					/>
				</Field>
			</div>
		</details>
	</section>

	{#if status.history.length}
		<section class="card p-5">
			<h2 class="text-title">History</h2>
			<ul class="mt-2 divide-y divide-outline">
				{#each status.history as h (h.at)}
					<li class="flex flex-wrap items-center gap-x-3 gap-y-1 py-3">
						<span class="font-semibold">{h.from} → {h.to}</span>
						<span class="badge {outcome[h.outcome]?.[1] ?? ''}">{outcome[h.outcome]?.[0] ?? h.outcome}</span>
						<span class="hint ml-auto">{fmtDateTime(h.at)}</span>
						{#if h.detail}<p class="hint w-full">{h.detail}</p>{/if}
					</li>
				{/each}
			</ul>
		</section>
	{/if}
	<SaveBar form={f} />
</div>
