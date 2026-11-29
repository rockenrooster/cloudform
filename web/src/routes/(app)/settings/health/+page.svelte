<script lang="ts">
	import { invalidateAll } from '$app/navigation';
	import { api, diagnosticsUrl } from '#lib/api.ts';
	import { ago } from '#lib/format.ts';
	import { report as reportError, toast } from '#lib/state.svelte.ts';
	import type { Level } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Icon, { type IconName } from '#lib/components/Icon.svelte';

	let { data } = $props();
	const r = $derived(data.report);
	let refreshing = $state(false);
	let checking = $state(false);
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

	<section class="card flex flex-wrap items-center gap-4 p-5">
		<span class="grid size-11 shrink-0 place-items-center rounded-lg bg-surface3"><Icon name="file-text" /></span>
		<div class="min-w-0 flex-1 basis-60">
			<h2 class="font-semibold">Diagnostics</h2>
			<p class="hint">A zip of recent logs, health and settings, with no passwords or keys. Attach it when asking for help.</p>
		</div>
		<a class="btn" href={diagnosticsUrl} download><Icon name="download" size={16} /> Download</a>
	</section>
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
