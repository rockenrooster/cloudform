<script lang="ts">
	// Music sync for TrueForm phones: the switch, the music folders and who may sync them, and the phones.
	import { invalidateAll } from '$app/navigation';
	import { api } from '#lib/api.ts';
	import { ago, fmtBytes, fmtNum, plural } from '#lib/format.ts';
	import { confirmDialog, promptDialog, report, toast } from '#lib/state.svelte.ts';
	import type { MusicLibraryAdmin } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import Dialog from '#lib/components/Dialog.svelte';
	import FolderPicker from '#lib/components/FolderPicker.svelte';
	import PairPhone from '#lib/components/PairPhone.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();
	const m = $derived(data.music);

	let switching = $state(false);
	let addOpen = $state(false);
	let picking = $state(false);
	let pairOpen = $state(false);
	let newPath = $state('');
	let newName = $state('');
	let newWritable = $state(true);
	let busy = $state(false);

	async function act(fn: () => Promise<unknown>, done: string) {
		try {
			await fn();
			toast(done);
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	async function setEnabled(on: boolean) {
		if (
			!on &&
			!(await confirmDialog({
				title: 'Turn off music sync?',
				body: 'TrueForm phones stop syncing until it is on again. The music already on them stays, and nothing on this PC changes.',
				confirm: 'Turn off'
			}))
		) {
			await invalidateAll();
			return;
		}
		switching = true;
		await act(() => api.saveSettings({ ...data.settings, music_sync: on }), on ? 'Music sync is on' : 'Music sync is off');
		switching = false;
	}

	async function setWritable(l: MusicLibraryAdmin, writable: boolean) {
		act(() => api.patchLibrary(l.id, { writable }), writable ? `Phones can send music to ${l.name}` : `${l.name} is read-only`);
	}

	async function rename(l: MusicLibraryAdmin) {
		const name = await promptDialog({ title: 'Rename music folder', input: { label: 'Name', value: l.name, hint: 'Phones show this name. The folder on the PC keeps its own.' }, confirm: 'Rename' });
		if (name && name !== l.name) act(() => api.patchLibrary(l.id, { name }), 'Renamed');
	}

	async function remove(l: MusicLibraryAdmin) {
		const ok = await confirmDialog({
			title: `Stop syncing ${l.name}?`,
			body: 'Phones ask their owner before removing their copies. The folder on this PC and every file in it stay exactly as they are.',
			confirm: 'Stop syncing',
			danger: true
		});
		if (ok) act(() => api.removeLibrary(l.id), `${l.name} no longer syncs`);
	}

	function toggleAccount(l: MusicLibraryAdmin, id: number, on: boolean) {
		const ids = on ? [...l.account_ids, id] : l.account_ids.filter((x) => x !== id);
		act(() => api.setMusicAccounts(l.id, ids), 'Saved');
	}

	async function add(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			await api.addLibrary({ name: newName.trim(), path: newPath, writable: newWritable, music: true });
			addOpen = false;
			toast(`Added ${newName.trim()}. Cloudform is reading its files now.`);
			await invalidateAll();
		} catch (err) {
			report(err);
		} finally {
			busy = false;
		}
	}

	function openAdd() {
		newPath = newName = '';
		newWritable = true;
		addOpen = true;
	}
</script>

<PageHeader title="Music sync" subtitle="TrueForm phones keep a copy of your music folders" back="/settings">
	{#if m.enabled}
		<button type="button" class="btn" onclick={() => (pairOpen = true)}><Icon name="qr" size={18} /> Pair a phone</button>
		<button type="button" class="btn btn-primary" onclick={openAdd}><Icon name="folder-plus" size={18} /> Add music folder</button>
	{/if}
</PageHeader>

<div class="mx-auto max-w-3xl space-y-3 px-3 py-4 sm:px-5">
	<section class="card p-4">
		<label class="flex items-start gap-3">
			<span class="grid size-11 shrink-0 place-items-center rounded-lg {m.enabled ? 'bg-primary-container text-on-primary-container' : 'bg-surface3'}">
				<Icon name="music" />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block font-semibold">Music sync for TrueForm</span>
				<span class="hint">
					This PC keeps the master copy. Phones copy the folders their owner picks and stay in step by themselves. Music added to
					or deleted on a phone reaches this PC only after its owner confirms it there, and deleted files wait in the Trash.
				</span>
			</span>
			<input type="checkbox" role="switch" class="switch" checked={m.enabled} disabled={switching} onchange={(e) => setEnabled(e.currentTarget.checked)} />
		</label>
	</section>

	{#if m.enabled}
		<h2 class="px-1 pt-3 text-title">Music folders</h2>
		{#if !m.libraries.length}
			<EmptyState icon="music" title="No music folders yet" body="Add the folder that holds your music. Nothing is copied or changed; Cloudform reads it where it is.">
				<button type="button" class="btn btn-primary" onclick={openAdd}><Icon name="folder-plus" size={18} /> Add music folder</button>
			</EmptyState>
		{/if}
		{#each m.libraries as l (l.id)}
			<section class="card p-4">
				<div class="flex flex-wrap items-start gap-3">
					<span class="grid size-11 shrink-0 place-items-center rounded-lg {l.online ? 'bg-primary-container text-on-primary-container' : 'bg-danger/15 text-danger'}">
						<Icon name="music" />
					</span>
					<div class="min-w-0 flex-1">
						<p class="flex flex-wrap items-center gap-1.5 font-semibold">
							{l.name}
							{#if l.online}<span class="badge badge-ok">Connected</span>{:else}<span class="badge badge-error">Not connected</span>{/if}
						</p>
						<p class="truncate font-code text-caption text-muted" title={l.path}>{l.path}</p>
						<p class="hint mt-1">
							{plural(l.files, 'file')} · {fmtBytes(l.bytes)}{l.indexing ? ` · reading ${fmtNum(l.indexing)} more` : ''}{l.online ? '' : ' · plug the drive back in; phones keep what they have until then'}
						</p>
					</div>
					<div class="flex items-center gap-1">
						<button type="button" class="icon-btn" aria-label="Read {l.name} again" title="Read again now" onclick={() => act(() => api.rescanLibrary(l.id), `Reading ${l.name} again`)}><Icon name="refresh" size={18} /></button>
						<button type="button" class="icon-btn" aria-label="Rename {l.name}" title="Rename" onclick={() => rename(l)}><Icon name="pencil" size={18} /></button>
						<span class="mx-1 h-5 w-px shrink-0 bg-outline" aria-hidden="true"></span>
						<button type="button" class="icon-btn text-danger" aria-label="Stop syncing {l.name}" title="Stop syncing" onclick={() => remove(l)}><Icon name="trash" size={18} /></button>
					</div>
				</div>
				<label class="mt-3 flex items-start gap-3 border-t border-outline pt-3">
					<span class="min-w-0 flex-1">
						<span class="block font-semibold">Phones may change it</span>
						<span class="hint">
							{l.writable
								? 'After its owner confirms on the phone: new music lands here, and deleted music goes to the Trash.'
								: 'Read-only: phones only copy from it. Cloudform never changes a file here.'}
						</span>
					</span>
					<input type="checkbox" role="switch" class="switch" checked={l.writable} onchange={(e) => setWritable(l, e.currentTarget.checked)} />
				</label>
				{#if m.accounts.length}
					<div class="mt-3 border-t border-outline pt-3">
						<p class="font-semibold">Who may sync it</p>
						<p class="hint">Admins always may. Other accounts' phones may delete only music their phones sent.</p>
						<div class="mt-2 flex flex-wrap gap-x-5 gap-y-2">
							{#each m.accounts as a (a.id)}
								<label class="flex items-center gap-2">
									<input type="checkbox" class="check" checked={l.account_ids.includes(a.id)} onchange={(e) => toggleAccount(l, a.id, e.currentTarget.checked)} />
									{a.name}
								</label>
							{/each}
						</div>
					</div>
				{/if}
			</section>
		{/each}

		<h2 class="px-1 pt-3 text-title">Phones</h2>
		{#if !m.phones.length}
			<EmptyState icon="phone" title="No TrueForm phones yet" body="Pair a phone and choose its folders in TrueForm: Settings → Sync.">
				<button type="button" class="btn btn-primary" onclick={() => (pairOpen = true)}><Icon name="qr" size={18} /> Pair a phone</button>
			</EmptyState>
		{:else}
			<ul class="space-y-3">
				{#each m.phones as p (p.device_id)}
					<li class="card flex flex-wrap items-start gap-3 p-4 {p.revoked ? 'opacity-60' : ''}">
						<span class="grid size-11 shrink-0 place-items-center rounded-lg bg-surface3"><Icon name="phone" /></span>
						<div class="min-w-0 flex-1">
							<p class="flex flex-wrap items-center gap-1.5 font-semibold">
								{p.name}<span class="badge">{p.owner}</span>
								{#if p.revoked}<span class="badge badge-error">Revoked</span>{/if}
								{#if p.status && p.status.decisions > 0}<span class="badge badge-warn">{plural(p.status.decisions, 'change')} waiting on the phone</span>{/if}
							</p>
							{#if p.status}
								<p class="hint mt-0.5">
									{plural(p.status.files, 'file')} · {fmtBytes(p.status.bytes)} on the phone{p.status.waiting ? ` · ${fmtNum(p.status.waiting)} to copy` : ''} · synced {ago(p.status.last_sync || null)}
								</p>
							{:else}
								<p class="hint mt-0.5">Hasn't synced yet · seen {ago(p.last_seen_at)}</p>
							{/if}
						</div>
					</li>
				{/each}
			</ul>
			<p class="hint px-1">To stop a phone syncing, revoke it under <a class="text-primary" href="/settings/devices">Devices</a>.</p>
		{/if}
	{/if}
</div>

<Dialog bind:open={addOpen} title="Add a music folder" size="sm">
	<form class="space-y-4" onsubmit={add}>
		<div>
			<span class="label">Folder</span>
			<button type="button" class="btn btn-block justify-start" onclick={() => (picking = true)}>
				<Icon name="folder" size={18} /><span class="truncate font-code">{newPath || 'Choose a folder…'}</span>
			</button>
		</div>
		<label class="block">
			<span class="label">Name</span>
			<input class="input" bind:value={newName} required placeholder="Music" />
		</label>
		<label class="flex items-start gap-3">
			<span class="min-w-0 flex-1">
				<span class="block font-semibold">Phones may change it</span>
				<span class="hint">{newWritable ? 'After their owner confirms: new music lands here, deleted music goes to the Trash.' : 'Read-only: phones only copy from it.'}</span>
			</span>
			<input type="checkbox" role="switch" class="switch" bind:checked={newWritable} />
		</label>
		<p class="hint">Only music files and their cover pictures sync. Photos never show this folder.</p>
		<div class="flex justify-end gap-2">
			<button type="button" class="btn btn-ghost" onclick={() => (addOpen = false)}>Cancel</button>
			<button class="btn btn-primary" disabled={busy || !newPath || !newName.trim()}>Add music folder</button>
		</div>
	</form>
</Dialog>

<FolderPicker
	bind:open={picking}
	onpick={(p) => {
		newPath = p;
		if (!newName) newName = p.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || p;
	}}
/>

<Dialog bind:open={pairOpen} title="Pair a phone with TrueForm" size="lg">
	<PairPhone app="trueform" />
	{#snippet footer()}<button type="button" class="btn btn-primary" onclick={() => ((pairOpen = false), invalidateAll())}>Done</button>{/snippet}
</Dialog>
