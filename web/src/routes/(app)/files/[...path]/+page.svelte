<script lang="ts">
	import { untrack } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import { invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { api, fileUrl } from '#lib/api.ts';
	import { deletable, download, NOT_YOURS, staying, trashed } from '#lib/actions.ts';
	import { encPath, fmtBytes, fmtDateTime, joinPath, plural } from '#lib/format.ts';
	import { confirmDialog, promptDialog, report, toast } from '#lib/state.svelte.ts';
	import { enqueue } from '#lib/uploads.svelte.ts';
	import type { FileEntry, ShareTarget } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import ShareSheet from '#lib/components/ShareSheet.svelte';
	import MoveTo from '#lib/components/MoveTo.svelte';
	import Thumb from '#lib/components/Thumb.svelte';
	import Icon, { type IconName } from '#lib/components/Icon.svelte';

	let { data } = $props();
	const libs = $derived(page.data.me?.libraries ?? []);
	const L = $derived(data.listing);
	const lib = $derived(L ? libs.find((l) => l.id === L.library_id) : undefined);
	const segments = $derived(L?.path ? L.path.split('/') : []);
	const here = (p: string) => (L ? `/files/${L.library_id}${p ? '/' + encPath(p) : ''}` : '/files');

	let sortKey = $state<'name' | 'date' | 'size'>('name');
	let sortDir = $state(1);
	const entries = $derived(
		[...(L?.entries ?? [])].sort(
			(a, b) =>
				Number(b.is_dir) - Number(a.is_dir) ||
				sortDir *
					(sortKey === 'name'
						? a.name.localeCompare(b.name, undefined, { numeric: true })
						: sortKey === 'date'
							? a.modified_at - b.modified_at
							: a.size - b.size)
		)
	);

	const sel = new SvelteSet<string>();
	$effect.pre(() => {
		void L;
		untrack(() => sel.clear());
	});
	const picked = $derived(entries.filter((e) => sel.has(e.name)));
	const pathOf = (e: FileEntry) => joinPath(L!.path, e.name);

	let fileInput = $state<HTMLInputElement>();
	let moving = $state(false);
	let shareOpen = $state(false);
	let shareTarget = $state<ShareTarget>({ type: 'file', library_id: 0, path: '' });
	let drag = $state(0);

	function sortBy(k: typeof sortKey) {
		if (sortKey === k) sortDir = -sortDir;
		else [sortKey, sortDir] = [k, k === 'name' ? 1 : -1];
	}

	function iconOf(e: FileEntry): IconName {
		if (e.is_dir) return 'folder';
		if (/\.(mp4|mov|mkv|avi|webm)$/i.test(e.name)) return 'video';
		if (/\.(jpe?g|png|gif|webp|heic|heif|avif|tiff?|bmp|dng)$/i.test(e.name)) return 'image';
		if (/\.(pdf|docx?|txt|md|odt|rtf|csv|xlsx?)$/i.test(e.name)) return 'file-text';
		return 'file';
	}

	async function act(fn: () => Promise<unknown>, done: string, opts?: Parameters<typeof toast>[1]) {
		try {
			await fn();
			toast(done, opts);
			sel.clear();
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	async function newFolder() {
		const name = await promptDialog({ title: 'New folder', input: { label: 'Folder name', placeholder: 'Holiday 2026' }, confirm: 'Create' });
		if (name) act(() => api.mkdir({ library_id: L!.library_id, path: L!.path, name }), `Created “${name}”`);
	}

	async function rename(e: FileEntry) {
		const name = await promptDialog({ title: `Rename ${e.is_dir ? 'folder' : 'file'}`, input: { label: 'New name', value: e.name }, confirm: 'Rename' });
		if (name && name !== e.name) act(() => api.rename({ library_id: L!.library_id, path: pathOf(e), new_name: name }), 'Renamed');
	}

	async function trash(picked: FileEntry[]) {
		let list: FileEntry[];
		try {
			const ok = new Set(await deletable(L!.library_id, picked.map(pathOf)));
			list = picked.filter((e) => ok.has(pathOf(e)));
		} catch (e) {
			report(e);
			return;
		}
		if (!list.length) {
			toast(NOT_YOURS, { kind: 'error' });
			return;
		}
		const one = list.length === 1;
		const ok = await confirmDialog({
			title: `Move ${one ? `“${list[0].name}”` : plural(list.length, 'item')} to the Trash?`,
			body:
				`${one ? 'It goes' : 'They go'} to the Trash folder on the same drive. You can undo this right after, or restore ` +
				`${one ? 'it' : 'them'} from the Trash page until ${one ? 'it expires' : 'they expire'}.` +
				(list.some((e) => e.is_dir) ? ' Folders go with everything inside them.' : '') +
				staying(0, picked.length - list.length),
			items: list.map((e) => ({ name: e.is_dir ? `${e.name}/` : e.name, uid: e.uid ?? undefined, v: e.thumb_v ?? 0 })),
			confirm: `Move ${plural(list.length, 'item')} to Trash`,
			danger: true
		});
		if (!ok) return;
		try {
			const { trash_ids } = await api.deleteFiles({ library_id: L!.library_id, paths: list.map(pathOf) });
			trashed(trash_ids, `Moved ${plural(list.length, 'item')} to the Trash`);
			sel.clear();
		} catch (e) {
			report(e);
		}
		await invalidateAll();
	}

	function share(e: FileEntry) {
		shareTarget = e.is_dir ? { type: 'folder', library_id: L!.library_id, dir: pathOf(e) } : { type: 'file', library_id: L!.library_id, path: pathOf(e) };
		shareOpen = true;
	}

	function upload(files: FileList | null) {
		if (!files?.length || !L) return;
		enqueue([...files], L.library_id, L.path);
		toast(`Uploading ${plural(files.length, 'file')} to ${segments.at(-1) ?? lib?.name}`);
	}

	function drop(e: DragEvent) {
		e.preventDefault();
		drag = 0;
		if (!L?.writable || !e.dataTransfer) return;
		const items = [...e.dataTransfer.items];
		const folders = items.filter((i) => i.webkitGetAsEntry?.()?.isDirectory).length;
		const files = [...e.dataTransfer.files].filter((_, i) => !items[i]?.webkitGetAsEntry?.()?.isDirectory);
		if (folders) toast("Folders can't be uploaded by dropping yet. Open the folder and drop its files.", { kind: 'error' });
		if (files.length) {
			enqueue(files, L.library_id, L.path);
			toast(`Uploading ${plural(files.length, 'file')}`);
		}
	}

	const hasFiles = (e: DragEvent) => !!e.dataTransfer?.types.includes('Files');
</script>

<svelte:window
	ondragenter={(e) => {
		if (L?.writable && hasFiles(e)) drag++;
	}}
	ondragleave={(e) => {
		if (L?.writable && hasFiles(e)) drag = Math.max(0, drag - 1);
	}}
	ondragover={(e) => {
		if (L?.writable && hasFiles(e)) e.preventDefault();
	}}
	ondrop={drop}
/>

{#if !L}
	<PageHeader title="Files" subtitle="Every file in your library folders, not just photos" />
	{#if !libs.length}
		<EmptyState icon="hard-drive" title="No library folders yet" body="An admin adds folders in Settings → Libraries." />
	{:else}
		<ul class="grid gap-3 p-3 sm:grid-cols-2 sm:p-5 xl:grid-cols-3">
			{#each libs as l (l.id)}
				<li>
					<a href="/files/{l.id}" class="lib card flex gap-4 p-4">
						<span class="grid size-11 shrink-0 place-items-center rounded-lg bg-primary-container text-on-primary-container">
							<Icon name="hard-drive" />
						</span>
						<span class="min-w-0 flex-1">
							<span class="block truncate font-semibold">{l.name}</span>
							<span class="mt-1 flex flex-wrap gap-1.5">
								{#if !l.online}<span class="badge badge-error">Not connected</span>{/if}
								<span class="badge {l.writable ? 'badge-primary' : ''}">{l.writable ? 'Writable' : 'Read-only'}</span>
								<span class="badge">{plural(l.item_count, 'photo')}</span>
							</span>
							{#if l.total_bytes && l.free_bytes != null}
								<span class="mt-3 block h-1.5 overflow-hidden rounded-full bg-surface3">
									<span class="block h-full rounded-full {l.free_bytes / l.total_bytes < 0.1 ? 'bg-warning' : 'bg-primary'}" style:width="{(1 - l.free_bytes / l.total_bytes) * 100}%"></span>
								</span>
								<span class="hint mt-1 block">{fmtBytes(l.free_bytes)} free of {fmtBytes(l.total_bytes)}</span>
							{/if}
						</span>
					</a>
				</li>
			{/each}
		</ul>
	{/if}
{:else}
	<PageHeader title={segments.at(-1) ?? lib?.name ?? 'Files'} subtitle={plural(L.entries.length, 'item')} back={segments.length ? here(segments.slice(0, -1).join('/')) : '/files'}>
		{#if L.writable}
			<button type="button" class="btn btn-primary max-sm:px-3" onclick={() => fileInput?.click()} aria-label="Upload files">
				<Icon name="upload" size={18} /><span class="max-sm:hidden">Upload</span>
			</button>
			<button type="button" class="icon-btn" aria-label="New folder" title="New folder" onclick={newFolder}><Icon name="folder-plus" /></button>
			<input bind:this={fileInput} type="file" multiple hidden onchange={(e) => (upload(e.currentTarget.files), (e.currentTarget.value = ''))} />
		{/if}
		{#snippet below()}
			{#if picked.length}
				<div class="flex flex-wrap items-center gap-1 bg-primary-container px-2 py-1.5 text-on-primary-container sm:px-4" role="toolbar" aria-label="Selected files">
					<button type="button" class="icon-btn" aria-label="Clear selection" onclick={() => sel.clear()}><Icon name="x" /></button>
					<span class="mr-auto font-semibold">{picked.length} selected</span>
					{#if picked.every((e) => !e.is_dir)}
						<button type="button" class="btn btn-ghost btn-sm" onclick={() => download(picked.map((e) => fileUrl(L.library_id, pathOf(e))))}>
							<Icon name="download" size={16} /><span class="max-sm:sr-only">Download</span>
						</button>
					{/if}
					{#if picked.length === 1}
						<button type="button" class="btn btn-ghost btn-sm" onclick={() => share(picked[0])}><Icon name="share" size={16} /><span class="max-sm:sr-only">Share</span></button>
					{/if}
					{#if L.writable}
						{#if picked.length === 1}
							<button type="button" class="btn btn-ghost btn-sm" onclick={() => rename(picked[0])}><Icon name="pencil" size={16} /><span class="max-sm:sr-only">Rename</span></button>
						{/if}
						<button type="button" class="btn btn-ghost btn-sm" onclick={() => (moving = true)}><Icon name="folder-move" size={16} /><span class="max-sm:sr-only">Move</span></button>
						<span class="mx-1 h-5 w-px shrink-0 bg-outline" aria-hidden="true"></span>
						<button type="button" class="btn btn-ghost btn-sm text-danger" onclick={() => trash(picked)}><Icon name="trash" size={16} /><span class="max-sm:sr-only">Delete</span></button>
					{/if}
				</div>
			{:else}
				<nav aria-label="Folder path" class="overflow-x-auto px-3 pb-2 sm:px-5">
					<ol class="flex items-center gap-1 text-label whitespace-nowrap text-muted">
						<li><a class="rounded-sm px-1 hover:text-text hover:underline" href="/files">Files</a></li>
						<li class="flex items-center gap-1">
							<Icon name="chevron-right" size={14} class="text-faint" />
							<a class="rounded-sm px-1 hover:text-text hover:underline" href={here('')} aria-current={segments.length ? undefined : 'page'}>{lib?.name}</a>
						</li>
						{#each segments as s, i (i)}
							<li class="flex items-center gap-1">
								<Icon name="chevron-right" size={14} class="text-faint" />
								<a
									class="rounded-sm px-1 hover:text-text hover:underline {i === segments.length - 1 ? 'font-semibold text-text' : ''}"
									href={here(segments.slice(0, i + 1).join('/'))}
									aria-current={i === segments.length - 1 ? 'page' : undefined}>{s}</a
								>
							</li>
						{/each}
					</ol>
				</nav>
			{/if}
		{/snippet}
	</PageHeader>

	{#if !L.writable}
		<p class="mx-3 mt-3 flex items-center gap-2 rounded-lg bg-surface2 px-4 py-2.5 text-label text-muted sm:mx-5">
			<Icon name="lock" size={16} /> This folder is read-only. You can browse, download and share, but not change files here.
		</p>
	{/if}

	{#if !entries.length}
		<EmptyState icon="folder" title="This folder is empty" body={L.writable ? 'Upload files, or drag them onto this page.' : 'There is nothing in this folder.'}>
			{#if L.writable}<button type="button" class="btn btn-primary" onclick={() => fileInput?.click()}><Icon name="upload" size={18} /> Upload files</button>{/if}
		</EmptyState>
	{:else}
		<div class="px-1 py-2 sm:px-3">
			<div class="grid grid-cols-[2rem_1fr_auto] items-center gap-3 px-3 py-1 text-caption font-semibold text-muted sm:grid-cols-[2rem_1fr_11rem_6rem_2.5rem]">
				<input
					type="checkbox"
					class="check justify-self-center"
					aria-label="Select all"
					checked={sel.size > 0 && sel.size === entries.length}
					indeterminate={sel.size > 0 && sel.size < entries.length}
					onchange={(e) => (e.currentTarget.checked ? entries.forEach((x) => sel.add(x.name)) : sel.clear())}
				/>
				{#each [['name', 'Name'], ['date', 'Modified'], ['size', 'Size']] as [k, label] (k)}
					<button
						type="button"
						class="sort flex items-center gap-1 justify-self-start rounded-sm px-1 py-1 hover:text-text {k === 'name' ? '' : 'max-sm:hidden'}"
						onclick={() => sortBy(k as typeof sortKey)}
						aria-label="Sort by {label.toLowerCase()}"
					>
						{label}{#if sortKey === k}<Icon name={sortDir > 0 ? 'chevron-up' : 'chevron-down'} size={14} />{/if}
					</button>
				{/each}
			</div>
			<ul>
				{#each entries as e (e.name)}
					{@const checked = sel.has(e.name)}
					<li class="row grid grid-cols-[2rem_1fr_auto] items-center gap-3 rounded-md px-3 py-1.5 sm:grid-cols-[2rem_1fr_11rem_6rem_2.5rem]" class:checked>
						<input type="checkbox" class="check justify-self-center" aria-label="Select {e.name}" {checked} onchange={() => (checked ? sel.delete(e.name) : sel.add(e.name))} />
						<div class="flex min-w-0 items-center gap-3">
							<span class="relative grid size-10 shrink-0 place-items-center overflow-hidden rounded-md bg-surface2 {e.is_dir ? 'text-primary' : 'text-muted'}">
								{#if e.uid}<Thumb uid={e.uid} v={e.thumb_v} />{:else}<Icon name={iconOf(e)} />{/if}
							</span>
							<div class="min-w-0">
								{#if e.is_dir}
									<a class="block truncate font-semibold hover:text-primary hover:underline" href={here(pathOf(e))}>{e.name}</a>
								{:else}
									<a class="block truncate hover:text-primary hover:underline" href={fileUrl(L.library_id, pathOf(e))} download title="Download {e.name}">{e.name}</a>
								{/if}
								<p class="hint truncate sm:hidden">{fmtDateTime(e.modified_at)}{e.is_dir ? '' : ` · ${fmtBytes(e.size)}`}</p>
							</div>
						</div>
						<span class="hint max-sm:hidden">{fmtDateTime(e.modified_at)}</span>
						<span class="hint max-sm:hidden">{e.is_dir ? '—' : fmtBytes(e.size)}</span>
						<button
							type="button"
							class="icon-btn h-9 w-9 text-muted"
							aria-label="Actions for {e.name}"
							title="Actions"
							onclick={() => {
								sel.clear();
								sel.add(e.name);
							}}><Icon name="more" size={18} /></button
						>
					</li>
				{/each}
			</ul>
		</div>
	{/if}

	{#if drag > 0}
		<div class="drop" aria-hidden="true">
			<Icon name="upload" size={40} />
			<p class="text-title">Drop to upload to {segments.at(-1) ?? lib?.name}</p>
		</div>
	{/if}

	<MoveTo
		bind:open={moving}
		libraryId={L.library_id}
		libraryName={lib?.name ?? 'Library'}
		start={L.path}
		moving={picked.map(pathOf)}
		onpick={(dest) => act(() => api.move({ library_id: L.library_id, paths: picked.map(pathOf), dest }), `Moved ${plural(picked.length, 'item')}`)}
	/>
	<ShareSheet bind:open={shareOpen} target={shareTarget} />
{/if}

<style>
	.lib {
		transition: border-color var(--m-fast), background-color var(--m-fast);
	}
	.lib:hover {
		border-color: var(--c-primary);
		background: var(--c-surface2);
	}
	.lib:active {
		transform: scale(0.99);
	}
	.row:hover {
		background: var(--c-surface2);
	}
	.row.checked {
		background: color-mix(in srgb, var(--c-primary-container) 70%, transparent);
	}
	.sort:active {
		color: var(--c-primary);
	}
	.drop {
		position: fixed;
		z-index: 60;
		inset: 0.75rem;
		display: grid;
		place-content: center;
		justify-items: center;
		gap: 0.75rem;
		border: 3px dashed var(--c-primary);
		border-radius: var(--r-xl);
		background: color-mix(in srgb, var(--c-bg) 88%, transparent);
		color: var(--c-primary);
		pointer-events: none;
	}
</style>
