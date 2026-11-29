<script lang="ts">
	import { invalidateAll } from '$app/navigation';
	import { api, diagnosticsUrl } from '#lib/api.ts';
	import { ago } from '#lib/format.ts';
	import { settingsForm } from '#lib/settings.svelte.ts';
	import { report as reportError, toast } from '#lib/state.svelte.ts';
	import type { Level, SmtpSecurity } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Field from '#lib/components/Field.svelte';
	import SaveBar from '#lib/components/SaveBar.svelte';
	import Icon, { type IconName } from '#lib/components/Icon.svelte';

	let { data } = $props();
	const r = $derived(data.report);
	const f = settingsForm(() => data.settings);
	const mail = $derived(f.draft.email);
	let refreshing = $state(false);
	let checking = $state(false);
	let sending = $state(false);
	let password = $state('');

	const ports: Record<SmtpSecurity, number> = { starttls: 587, tls: 465, none: 25 };
	function setSecurity(v: SmtpSecurity) {
		// Follow the usual port unless someone typed their own.
		if (Object.values(ports).includes(mail.smtp_port)) mail.smtp_port = ports[v];
		mail.security = v;
	}

	async function savePassword() {
		sending = true;
		try {
			await api.setEmailPassword(password);
			password = '';
			toast('Password saved');
			await invalidateAll();
		} catch (e) {
			reportError(e);
		} finally {
			sending = false;
		}
	}

	async function testEmail() {
		sending = true;
		try {
			await api.testEmail();
			toast(`Test email sent to ${mail.to}`);
		} catch (e) {
			reportError(e);
		} finally {
			sending = false;
		}
	}

	async function checkBackups() {
		checking = true;
		try {
			const c = await api.selfCheck();
			toast(c.damaged.length ? `${c.damaged.length} files don't match. See the alert.` : `Re-read ${c.checked} backed-up files; all match.`, {
				kind: c.damaged.length ? 'error' : undefined
			});
			await invalidateAll();
		} catch (e) {
			reportError(e);
		} finally {
			checking = false;
		}
	}

	const look: Record<Level, { icon: IconName; color: string; word: string; title: string }> = {
		ok: { icon: 'check-circle', color: 'text-success', word: 'OK', title: 'Everything looks good' },
		warn: { icon: 'alert', color: 'text-warning', word: 'Needs a look', title: 'Something needs a look' },
		error: { icon: 'x-circle', color: 'text-danger', word: 'Problem', title: 'Something needs fixing' }
	};
	const order: Record<Level, number> = { error: 0, warn: 1, ok: 2 };
	const checks = $derived([...r.checks].sort((a, b) => order[a.level] - order[b.level]));

	async function refresh() {
		refreshing = true;
		await invalidateAll();
		refreshing = false;
	}

	async function dismiss(id: number) {
		try {
			await api.dismissAlert(id);
			await invalidateAll();
		} catch (e) {
			reportError(e);
		}
	}
</script>

<PageHeader title="Health" subtitle="Checked {ago(r.generated_at)}" back="/settings">
	<button type="button" class="icon-btn" aria-label="Check again" title="Check again" disabled={refreshing} onclick={refresh}><Icon name="refresh" /></button>
</PageHeader>

<div class="mx-auto max-w-3xl space-y-4 px-3 py-4 sm:px-5">
	<section class="overall {r.overall} flex items-center gap-4 rounded-xl p-5">
		<Icon name={look[r.overall].icon} size={32} class={look[r.overall].color} />
		<div>
			<p class="text-title">{look[r.overall].title}</p>
			<p class="hint">
				{r.checks.filter((c) => c.level === 'ok').length} of {r.checks.length} checks are fine.
			</p>
		</div>
	</section>

	<section class="card px-5">
		<ul class="divide-y divide-outline">
			{#each checks as c (c.id)}
				<li class="flex items-start gap-3 py-4">
					<Icon name={look[c.level].icon} class="mt-0.5 shrink-0 {look[c.level].color}" />
					<div class="min-w-0 flex-1">
						<p class="flex flex-wrap items-center gap-2 font-semibold">
							{c.title}
							<span class="text-caption font-semibold {look[c.level].color}">{look[c.level].word}</span>
						</p>
						<p class="text-muted">{c.detail}</p>
						{#if c.fix}<p class="mt-1 text-label"><span class="font-semibold">To fix:</span> {c.fix}</p>{/if}
					</div>
				</li>
			{/each}
		</ul>
	</section>

	{#if data.alerts.length}
		<section class="card p-5">
			<h2 class="text-title">Alerts</h2>
			<p class="hint">Also sent to phones as notifications.</p>
			<ul class="mt-2 divide-y divide-outline">
				{#each data.alerts as a (a.id)}
					<li class="flex items-start gap-3 py-3">
						<Icon name={look[a.level].icon} class="mt-0.5 shrink-0 {look[a.level].color}" />
						<div class="min-w-0 flex-1">
							<p class="font-semibold">{a.title}</p>
							<p class="hint">{a.detail} · {ago(a.created_at)}</p>
						</div>
						<button type="button" class="btn btn-sm" onclick={() => dismiss(a.id)}>Dismiss</button>
					</li>
				{/each}
			</ul>
		</section>
	{/if}

	<section class="card flex flex-wrap items-center gap-4 p-5">
		<span class="grid size-11 shrink-0 place-items-center rounded-lg bg-surface3"><Icon name="shield" /></span>
		<div class="min-w-0 flex-1 basis-60">
			<h2 class="font-semibold">Backup check</h2>
			<p class="hint">Every night Cloudform re-reads a sample of backed-up files and compares them with what the phones sent.</p>
		</div>
		<button type="button" class="btn" disabled={checking} onclick={checkBackups}>
			{#if checking}<span class="spinner"></span> Checking…{:else}<Icon name="refresh" size={16} /> Check now{/if}
		</button>
	</section>

	<section class="card divide-y divide-outline px-5">
		<div class="pt-5 pb-3">
			<h2 class="text-title">Email alerts</h2>
			<p class="hint">Phones get every alert as a notification. Email also reaches you when no phone is checking in.</p>
		</div>
		<Field label="Send alerts by email" for="em-on">
			<input id="em-on" type="checkbox" role="switch" class="switch" bind:checked={mail.enabled} />
		</Field>
		{#if mail.enabled}
			<Field label="Mail server" hint="Your provider's SMTP server. Gmail: smtp.gmail.com with an app password." for="em-host">
				<input id="em-host" class="input font-code" bind:value={mail.smtp_host} placeholder="smtp.example.com" spellcheck="false" autocomplete="off" />
			</Field>
			<Field label="Security and port" hint="STARTTLS on 587 suits most providers." for="em-sec">
				<div class="flex gap-2">
					<select id="em-sec" class="input" value={mail.security} onchange={(e) => setSecurity(e.currentTarget.value as SmtpSecurity)}>
						<option value="starttls">STARTTLS</option>
						<option value="tls">TLS</option>
						<option value="none">None (home relay)</option>
					</select>
					<input class="input w-24" type="number" min="1" max="65535" aria-label="Port" bind:value={mail.smtp_port} />
				</div>
			</Field>
			<Field label="Username" for="em-user">
				<input id="em-user" class="input" bind:value={mail.username} autocomplete="off" spellcheck="false" />
			</Field>
			<Field label="Password" hint={mail.password_set ? 'Saved, encrypted on this PC. Type a new one to replace it.' : 'Stored encrypted on this PC; never shown again.'} for="em-pw">
				<div class="flex gap-2">
					<input id="em-pw" class="input" type="password" bind:value={password} autocomplete="new-password" placeholder={mail.password_set ? '••••••••' : ''} />
					<button type="button" class="btn" disabled={!password || sending} onclick={savePassword}>Save</button>
				</div>
			</Field>
			<Field label="From" hint="Sender address. Leave empty to use the username." for="em-from">
				<input id="em-from" class="input" type="email" bind:value={mail.from} autocomplete="off" />
			</Field>
			<Field label="Send to" hint="Separate several addresses with commas." for="em-to">
				<input id="em-to" class="input" bind:value={mail.to} autocomplete="off" />
			</Field>
			<div class="flex flex-wrap items-center gap-3 py-4">
				<button type="button" class="btn" disabled={sending || f.dirty || !data.settings.email.enabled} onclick={testEmail}><Icon name="mail" size={16} /> Send test email</button>
				{#if f.dirty}<span class="hint">Save your changes first.</span>{/if}
			</div>
		{/if}
	</section>

	<section class="card flex flex-wrap items-center gap-4 p-5">
		<span class="grid size-11 shrink-0 place-items-center rounded-lg bg-surface3"><Icon name="file-text" /></span>
		<div class="min-w-0 flex-1 basis-60">
			<h2 class="font-semibold">Diagnostics</h2>
			<p class="hint">A zip of recent logs, health and settings, with no passwords or keys. Attach it when asking for help.</p>
		</div>
		<a class="btn" href={diagnosticsUrl} download><Icon name="download" size={16} /> Download</a>
	</section>
	<SaveBar form={f} />
</div>

<style>
	.overall {
		border: 1px solid;
	}
	.overall.ok {
		background: color-mix(in srgb, var(--c-success) 12%, var(--c-surface));
		border-color: color-mix(in srgb, var(--c-success) 40%, transparent);
	}
	.overall.warn {
		background: color-mix(in srgb, var(--c-warning) 12%, var(--c-surface));
		border-color: color-mix(in srgb, var(--c-warning) 40%, transparent);
	}
	.overall.error {
		background: color-mix(in srgb, var(--c-danger) 12%, var(--c-surface));
		border-color: color-mix(in srgb, var(--c-danger) 40%, transparent);
	}
</style>
