<script lang="ts">
	import { invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '#lib/api.ts';
	import { ago, fmtNum } from '#lib/format.ts';
	import { confirmDialog, promptDialog, report, toast } from '#lib/state.svelte.ts';
	import type { DeviceInfo } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import Dialog from '#lib/components/Dialog.svelte';
	import PairPhone from '#lib/components/PairPhone.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();
	const me = $derived(page.data.me!);
	const minCode = $derived(page.data.info?.min_app_version_code ?? 0);
	const writable = $derived(data.libraries.filter((l) => l.writable && l.kind !== 'files'));
	const devices = $derived([...data.devices].sort((a, b) => Number(a.revoked) - Number(b.revoked) || (b.last_seen_at ?? 0) - (a.last_seen_at ?? 0)));
	const libName = (id: number | null) => data.libraries.find((l) => l.id === id)?.name ?? 'No library';

	let pairOpen = $state(false);
	let dest = $state<DeviceInfo | null>(null);
	let destOpen = $state(false);
	let destLib = $state<number | null>(null);
	let destTpl = $state('');
	const tokens = ['{year}', '{month}', '{device}', '{source}'];
	const preview = $derived(
		destTpl
			.replaceAll('{year}', String(new Date().getFullYear()))
			.replaceAll('{month}', String(new Date().getMonth() + 1).padStart(2, '0'))
			.replaceAll('{device}', dest?.name ?? 'Phone')
			.replaceAll('{source}', 'Camera')
			.replaceAll('/', '\\')
	);

	async function act(fn: () => Promise<unknown>, done: string) {
		try {
			await fn();
			toast(done);
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	async function rename(d: DeviceInfo) {
		const name = await promptDialog({ title: 'Rename device', input: { label: 'Name', value: d.name }, confirm: 'Rename' });
		if (name && name !== d.name) act(() => api.patchDevice(d.id, { name }), 'Renamed');
	}

	function editDest(d: DeviceInfo) {
		dest = d;
		destLib = d.dest_library_id ?? writable[0]?.id ?? null;
		destTpl = d.dest_template || '{year}';
		destOpen = true;
	}

	async function revoke(d: DeviceInfo) {
		const ok = await confirmDialog({
			title: `Revoke ${d.name}?`,
			body: 'It stops backing up and can no longer browse. Photos already backed up stay on the PC. To use it again, pair it again.',
			confirm: 'Revoke',
			danger: true
		});
		if (ok) act(() => api.revokeDevice(d.id), `${d.name} revoked`);
	}

	const quiet = (d: DeviceInfo) => !d.revoked && d.last_seen_at != null && Date.now() - d.last_seen_at > 3 * 86_400_000;
</script>

<PageHeader title="Devices" subtitle="Phones that back up to this PC" back="/settings">
	<button type="button" class="btn btn-primary" onclick={() => (pairOpen = true)}><Icon name="qr" size={18} /> Pair a phone</button>
</PageHeader>

{#if !devices.length}
	<EmptyState icon="phone" title="No phones yet" body="Pair a phone and its new photos back up to this PC on their own, into your year folders.">
		<button type="button" class="btn btn-primary" onclick={() => (pairOpen = true)}><Icon name="qr" size={18} /> Pair a phone</button>
	</EmptyState>
{:else}
	<ul class="mx-auto max-w-3xl space-y-3 px-3 py-4 sm:px-5">
		{#each devices as d (d.id)}
			<li class="card p-4 {d.revoked ? 'opacity-60' : ''}">
				<div class="flex flex-wrap items-start gap-3">
					<span class="grid size-11 shrink-0 place-items-center rounded-lg bg-surface3"><Icon name="phone" /></span>
					<div class="min-w-0 flex-1">
						<p class="flex flex-wrap items-center gap-1.5 font-semibold">
							{d.name}
							{#if me.user.is_admin && d.owner !== me.user.username}<span class="badge">{d.owner}</span>{/if}
							{#if d.revoked}<span class="badge badge-error">Revoked</span>{/if}
							{#if quiet(d)}<span class="badge badge-warn">Quiet for {Math.floor((Date.now() - d.last_seen_at!) / 86_400_000)} days</span>{/if}
							{#if !d.revoked && d.app !== 'trueform' && d.app_version_code < minCode}<span class="badge badge-warn">Update the app</span>{/if}
						</p>
						{#if d.app === 'trueform'}
							<p class="hint mt-0.5">Seen {ago(d.last_seen_at)} · Trueform {d.app_version}</p>
							<p class="mt-1 flex items-center gap-1.5 text-label text-muted">
								<Icon name="music" size={14} /> Syncs music only (<a class="text-primary" href="/settings/music">Settings → Music sync</a>)
							</p>
						{:else}
						<p class="hint mt-0.5">
							Seen {ago(d.last_seen_at)} · last backup {ago(d.last_backup_at)} · {fmtNum(d.backed_up_count)} backed up · app {d.app_version}
						</p>
						<p class="mt-1 flex items-center gap-1.5 text-label text-muted">
							<Icon name="folder" size={14} /> Backs up to <span class="font-code text-text">{libName(d.dest_library_id)}\{d.dest_template.replaceAll('/', '\\')}</span>
						</p>
						{/if}
					</div>
					{#if !d.revoked}
						<div class="flex items-center gap-1">
							<button type="button" class="icon-btn" aria-label="Rename {d.name}" title="Rename" onclick={() => rename(d)}><Icon name="pencil" size={18} /></button>
							{#if d.app !== 'trueform'}<button type="button" class="icon-btn" aria-label="Backup folder for {d.name}" title="Backup folder" onclick={() => editDest(d)}><Icon name="folder" size={18} /></button>{/if}
							<span class="mx-1 h-5 w-px shrink-0 bg-outline" aria-hidden="true"></span>
							<button type="button" class="icon-btn text-danger" aria-label="Revoke {d.name}" title="Revoke" onclick={() => revoke(d)}><Icon name="x-circle" size={18} /></button>
						</div>
					{/if}
				</div>
			</li>
		{/each}
	</ul>
{/if}

<Dialog bind:open={pairOpen} title="Pair a phone" size="lg">
	<PairPhone />
	{#snippet footer()}<button type="button" class="btn btn-primary" onclick={() => ((pairOpen = false), invalidateAll())}>Done</button>{/snippet}
</Dialog>

<Dialog bind:open={destOpen} title="Where {dest?.name ?? 'this phone'} backs up" size="sm">
	<form
		class="space-y-4"
		onsubmit={(e) => {
			e.preventDefault();
			destOpen = false;
			act(() => api.patchDevice(dest!.id, { dest_library_id: destLib, dest_template: destTpl.trim() || '{year}' }), 'Backup folder saved');
		}}
	>
		<label class="block">
			<span class="label">Library</span>
			<select class="input" bind:value={destLib}>
				{#each writable as l (l.id)}<option value={l.id}>{l.name}</option>{/each}
			</select>
			{#if !writable.length}<span class="field-error mt-1 block">No writable library yet. An admin can make one writable in Settings → Libraries.</span>{/if}
		</label>
		<label class="block">
			<span class="label">Folder inside it</span>
			<input class="input font-code" bind:value={destTpl} spellcheck="false" />
		</label>
		<div class="flex flex-wrap gap-1.5" aria-label="Insert">
			{#each tokens as t (t)}
				<button type="button" class="chip font-code" onclick={() => (destTpl = destTpl ? destTpl.replace(/\/?$/, '/') + t : t)}>{t}</button>
			{/each}
		</div>
		<p class="hint">
			Cloudform makes each new folder itself, like next year's. Example: <span class="font-code text-text">{libName(destLib)}\{preview}\IMG_0001.jpg</span>
		</p>
		<div class="flex justify-end gap-2">
			<button type="button" class="btn btn-ghost" onclick={() => (destOpen = false)}>Cancel</button>
			<button class="btn btn-primary" disabled={!destLib}>Save</button>
		</div>
	</form>
</Dialog>
