<script lang="ts">
	import { invalidateAll } from '$app/navigation';
	import { api } from '#lib/api.ts';
	import { fmtBytes, plural } from '#lib/format.ts';
	import { hours, settingsForm } from '#lib/settings.svelte.ts';
	import { confirmDialog, promptDialog, report, toast } from '#lib/state.svelte.ts';
	import type { LibraryInfo } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import Dialog from '#lib/components/Dialog.svelte';
	import FolderPicker from '#lib/components/FolderPicker.svelte';
	import Field from '#lib/components/Field.svelte';
	import SaveBar from '#lib/components/SaveBar.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();
	const f = settingsForm(() => data.settings);

	let addOpen = $state(false);
	let picking = $state(false);
	let newPath = $state('');
	let newName = $state('');
	let newWritable = $state(false);
	let newFiles = $state(false);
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

	async function setWritable(l: LibraryInfo, writable: boolean) {
		if (
			writable &&
			!(await confirmDialog({
				title: `Make ${l.name} writable?`,
				body: 'Phones can back up into it, and people with access can upload, rename, move and delete files there (deletes go to its Trash).',
				confirm: 'Make writable'
			}))
		) {
			await invalidateAll();
			return;
		}
		act(() => api.patchLibrary(l.id, { writable }), writable ? `${l.name} is writable` : `${l.name} is read-only`);
	}

	async function rename(l: LibraryInfo) {
		const name = await promptDialog({ title: 'Rename library', input: { label: 'Name', value: l.name, hint: 'Only the name in CloudForm changes; the folder on the PC keeps its name.' }, confirm: 'Rename' });
		if (name && name !== l.name) act(() => api.patchLibrary(l.id, { name }), 'Renamed');
	}

	async function remove(l: LibraryInfo) {
		const ok = await confirmDialog({
			title: `Remove ${l.name}?`,
			body: 'CloudForm stops showing it and phones stop backing up into it. The folder and every file in it stay exactly as they are.',
			confirm: 'Remove library',
			danger: true
		});
		if (ok) act(() => api.removeLibrary(l.id), `Removed ${l.name}`);
	}

	async function add(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			await api.addLibrary({ name: newName.trim(), path: newPath, writable: newWritable, files: newFiles });
			addOpen = false;
			toast(newFiles ? `Added ${newName.trim()}. It's in Files now.` : `Added ${newName.trim()}. CloudForm is scanning it now.`);
			await invalidateAll();
		} catch (err) {
			report(err);
		} finally {
			busy = false;
		}
	}
</script>

<PageHeader title="Libraries" subtitle="Folders on this PC that CloudForm reads" back="/settings">
	<button
		type="button"
		class="btn btn-primary"
		onclick={() => {
			newPath = newName = '';
			newWritable = newFiles = false;
			addOpen = true;
		}}><Icon name="folder-plus" size={18} /> Add folder</button
	>
</PageHeader>

<div class="mx-auto max-w-3xl space-y-3 px-3 py-4 sm:px-5">
	{#if !data.libraries.length}
		<EmptyState icon="hard-drive" title="No library folders" body="Add the folders that hold your photos and files. Nothing is copied; CloudForm reads them where they are." />
	{/if}
	{#each data.libraries as l (l.id)}
		<section class="card p-4">
			<div class="flex flex-wrap items-start gap-3">
				<span class="grid size-11 shrink-0 place-items-center rounded-lg {l.online ? 'bg-primary-container text-on-primary-container' : 'bg-danger/15 text-danger'}">
					<Icon name={l.kind === 'files' ? 'folder' : 'images'} />
				</span>
				<div class="min-w-0 flex-1">
					<p class="flex flex-wrap items-center gap-1.5 font-semibold">
						{l.name}
						<span class="badge" title={l.kind === 'files' ? 'Browsed in Files; never in Photos' : 'Its photos and videos show in Photos'}>{l.kind === 'files' ? 'Files' : 'Photos'}</span>
						{#if l.online}<span class="badge badge-ok">Connected</span>{:else}<span class="badge badge-error">Not connected</span>{/if}
						{#each l.group_ids ?? [] as g (g)}
							{@const grp = data.groups.find((x) => x.id === g)}
							<a class="badge badge-primary" href="/settings/groups" title="Only this group's members see it">
								<Icon name="shield" size={12} />{grp?.name ?? 'A group'} only
							</a>
							{#if grp?.crypt && (!l.writable || !l.online)}
								<span class="badge badge-warn" title={l.writable ? 'Its files are encrypted once it is connected again' : 'Make it writable so its files can be encrypted'}
									><Icon name="lock" size={12} /> Not encrypted yet</span
								>
							{:else if grp?.crypt}<span class="badge badge-ok"><Icon name="lock" size={12} /> Encrypted</span>{/if}
						{/each}
					</p>
					<p class="truncate font-code text-caption text-muted" title={l.path ?? ''}>{l.path}</p>
					<p class="hint mt-1">
						{l.kind === 'files' ? 'Any files, browsed in Files' : `${plural(l.item_count, 'photo')} and videos`}{l.online
							? ''
							: l.kind === 'files'
								? ' · plug the drive back in to reach it'
								: ' · plug the drive back in; backups to it are paused until then'}
					</p>
					{#if l.tracked_by_path != null && l.kind !== 'files'}
						<p class="hint mt-0.5" title="Albums, hearts and share links follow photos you rename or move in Explorer either way.">
							{l.tracked_by_path
								? 'Drive pool or similar: renamed photos are matched by name, size and date'
								: 'Normal drive: renamed photos are followed by their file ID'}
						</p>
					{/if}
					{#if l.total_bytes && l.free_bytes != null}
						<div class="mt-2 h-1.5 max-w-sm overflow-hidden rounded-full bg-surface3">
							<div class="h-full rounded-full {l.free_bytes / l.total_bytes < 0.1 ? 'bg-warning' : 'bg-primary'}" style:width="{(1 - l.free_bytes / l.total_bytes) * 100}%"></div>
						</div>
						<p class="hint mt-1">{fmtBytes(l.free_bytes)} free of {fmtBytes(l.total_bytes)}</p>
					{/if}
				</div>
				<div class="flex items-center gap-1">
					{#if l.kind !== 'files'}
						<button type="button" class="icon-btn" aria-label="Rescan {l.name}" title="Rescan now" onclick={() => act(() => api.rescanLibrary(l.id), `Rescanning ${l.name}`)}><Icon name="refresh" size={18} /></button>
					{/if}
					<button type="button" class="icon-btn" aria-label="Rename {l.name}" title="Rename" onclick={() => rename(l)}><Icon name="pencil" size={18} /></button>
					<span class="mx-1 h-5 w-px shrink-0 bg-outline" aria-hidden="true"></span>
					<button type="button" class="icon-btn text-danger" aria-label="Remove {l.name}" title="Remove" onclick={() => remove(l)}><Icon name="trash" size={18} /></button>
				</div>
			</div>
			<label class="mt-3 flex items-start gap-3 border-t border-outline pt-3">
				<span class="min-w-0 flex-1">
					<span class="block font-semibold">Writable</span>
					<span class="hint">
						{l.writable
							? l.kind === 'files'
								? 'Uploads, renames, moves and deletes (to Trash) work here.'
								: 'Phones back up into it; uploads, renames and deletes (to Trash) work here.'
							: 'Read-only: browse and share only. CloudForm never changes a file here.'}
					</span>
				</span>
				<input type="checkbox" role="switch" class="switch" checked={l.writable} onchange={(e) => setWritable(l, e.currentTarget.checked)} />
			</label>
		</section>
	{/each}

	<section class="card divide-y divide-outline px-5">
		<h2 class="pt-5 pb-1 text-title">Scanning and albums</h2>
		<Field label="Nightly rescan" hint="Catches changes made while CloudForm was stopped. Changes in Explorer show up right away anyway." for="rescan">
			<select id="rescan" class="input" bind:value={f.draft.rescan_hour}>
				{#each hours as h (h.value)}<option value={h.value}>{h.label}</option>{/each}
			</select>
		</Field>
		<Field label="New albums move photos into a folder" hint="The default for the switch when someone makes an album. Off keeps files where they are." for="albmove">
			<input id="albmove" type="checkbox" role="switch" class="switch" bind:checked={f.draft.albums_move_by_default} />
		</Field>
	</section>
	<SaveBar form={f} />
</div>

<Dialog bind:open={addOpen} title="Add a library folder" size="sm">
	<form class="space-y-4" onsubmit={add}>
		<div>
			<span class="label">Folder</span>
			<button type="button" class="btn btn-block justify-start" onclick={() => (picking = true)}>
				<Icon name="folder" size={18} /><span class="truncate font-code">{newPath || 'Choose a folder…'}</span>
			</button>
		</div>
		<label class="block">
			<span class="label">Name</span>
			<input class="input" bind:value={newName} required placeholder={newFiles ? 'Family files' : 'Family photos'} />
		</label>
		<fieldset>
			<legend class="label">What it holds</legend>
			<div class="grid grid-cols-2 gap-2">
				<label class="kind" class:on={!newFiles}>
					<input type="radio" name="kind" value="photos" checked={!newFiles} onchange={() => (newFiles = false)} />
					<Icon name="images" size={20} />
					<span class="font-semibold">Photos</span>
					<span class="hint">Shows in Photos; phones can back up here</span>
				</label>
				<label class="kind" class:on={newFiles}>
					<input type="radio" name="kind" value="files" checked={newFiles} onchange={() => (newFiles = true)} />
					<Icon name="folder" size={20} />
					<span class="font-semibold">Files</span>
					<span class="hint">Any files, browsed in Files; never in Photos</span>
				</label>
			</div>
		</fieldset>
		<label class="flex items-start gap-3">
			<span class="min-w-0 flex-1">
				<span class="block font-semibold">Writable</span>
				<span class="hint"
					>{newWritable
						? newFiles
							? 'Files can be uploaded, renamed, moved and deleted.'
							: 'Phones can back up here, and files can be uploaded, renamed and deleted.'
						: 'Read-only: CloudForm only reads it.'}</span
				>
			</span>
			<input type="checkbox" role="switch" class="switch" bind:checked={newWritable} />
		</label>
		<div class="flex justify-end gap-2">
			<button type="button" class="btn btn-ghost" onclick={() => (addOpen = false)}>Cancel</button>
			<button class="btn btn-primary" disabled={busy || !newPath || !newName.trim()}>Add library</button>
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

<style>
	.kind {
		position: relative;
		display: grid;
		gap: 0.25rem;
		padding: 0.75rem;
		border: 1px solid var(--c-outline);
		border-radius: var(--r-lg);
		cursor: pointer;
		transition:
			border-color var(--m-fast),
			background-color var(--m-fast);
	}
	.kind:hover {
		border-color: var(--c-outline-strong);
		background: var(--c-surface2);
	}
	.kind:active {
		transform: scale(0.98);
	}
	.kind.on {
		border-color: var(--c-primary);
		background: color-mix(in srgb, var(--c-primary-container) 60%, transparent);
	}
	.kind:has(input:focus-visible) {
		outline: 2px solid var(--c-primary);
		outline-offset: 2px;
	}
	.kind input {
		position: absolute;
		opacity: 0;
		pointer-events: none;
	}
</style>
