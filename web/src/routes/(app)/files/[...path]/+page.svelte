<script lang="ts" module>
	// Remembered while the app is open: the sort, and folders shown the other way round.
	let sortPref = $state<{ key: 'name' | 'date' | 'size'; dir: number }>({ key: 'name', dir: 1 });
	const views = new Map<string, 'grid' | 'list'>();
</script>

<script lang="ts">
	// Files: every library as folders. Subfolders, then photos and videos, then other files; a folder
	// of mostly documents opens as a list. Photo libraries' photos open in the gallery viewer.
	import { untrack } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import { goto, invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { api, fileOpenUrl, fileThumbUrl, fileUrl, zipUrl } from '#lib/api.ts';
	import { deletable, download, moveToTrash, NOT_YOURS, staying } from '#lib/actions.ts';
	import { basename, encPath, fmtBytes, fmtDateTime, fmtDay, joinPath, plural } from '#lib/format.ts';
	import { confirmDialog, promptDialog, report, toast } from '#lib/state.svelte.ts';
	import { enqueue } from '#lib/uploads.svelte.ts';
	import type { DirSummary, FileEntry, ItemSummary, LibraryInfo, ShareTarget } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import ShareSheet from '#lib/components/ShareSheet.svelte';
	import MoveTo from '#lib/components/MoveTo.svelte';
	import Thumb from '#lib/components/Thumb.svelte';
	import Gallery from '#lib/components/Gallery.svelte';
	import FileViewer, { type ViewFile } from '#lib/components/FileViewer.svelte';
	import RequestFiles from '#lib/components/RequestFiles.svelte';
	import Icon, { type IconName } from '#lib/components/Icon.svelte';

	let { data } = $props();
	const libs = $derived(page.data.me?.libraries ?? []);
	const L = $derived(data.listing);
	const F = $derived(data.folder);
	const lib = $derived(L ? libs.find((l) => l.id === L.library_id) : undefined);
	const photoLib = $derived(lib?.kind !== 'files');
	// The gallery's own listing of this folder: when it couldn't load, photos show by name like a Files library's.
	const useGallery = $derived(photoLib && !!F);
	const segments = $derived(L?.path ? L.path.split('/') : []);
	const here = (p: string) => (L ? `/files/${L.library_id}${p ? '/' + encPath(p) : ''}` : '/files');
	const pathOf = (e: { name: string }) => joinPath(L!.path, e.name);

	const MEDIA = /\.(jpe?g|png|webp|gif|heic|heif|avif|mp4|m4v|mov|3gp|mkv|webm)$/i;
	const VIDEO = /\.(mp4|m4v|mov|3gp|mkv|webm)$/i;
	/** Opens in a browser tab; anything else downloads. */
	const IN_TAB = /\.(pdf|txt|md|csv|json|log|xml|ya?ml|ini|mp3|m4a|aac|wav|ogg|oga|opus|flac)$/i;

	// ------------------------------------------------------------------ what's here
	let find = $state('');
	const needle = $derived(find.trim().toLowerCase());
	const match = (name: string) => !needle || name.toLowerCase().includes(needle);
	const cmp = (a: FileEntry, b: FileEntry) =>
		sortPref.dir *
		(sortPref.key === 'name'
			? a.name.localeCompare(b.name, undefined, { numeric: true })
			: sortPref.key === 'date'
				? a.modified_at - b.modified_at
				: a.size - b.size);
	const entries = $derived(
		[...(L?.entries ?? [])].filter((e) => match(e.name)).sort((a, b) => Number(b.is_dir) - Number(a.is_dir) || cmp(a, b))
	);
	const dirs = $derived(entries.filter((e) => e.is_dir));
	// Photo libraries: the photos and videos the gallery knows. Files libraries: every picture and video.
	const media = $derived(entries.filter((e) => !e.is_dir && (useGallery ? !!e.uid : MEDIA.test(e.name))));
	const others = $derived(entries.filter((e) => !e.is_dir && !media.includes(e)));
	const items = $derived.by(() => {
		const list = (F?.items ?? []).filter((i) => match(basename(i.path)));
		if (sortPref.key === 'name') list.sort((a, b) => sortPref.dir * a.path.localeCompare(b.path, undefined, { numeric: true }));
		else if (sortPref.key === 'size') list.sort((a, b) => sortPref.dir * (a.size - b.size));
		else if (sortPref.dir > 0) list.reverse();
		return list;
	});
	const sections = $derived(items.length ? [{ key: L?.path || 'root', title: '', count: items.length, items }] : []);
	const covers = $derived(new Map((F?.dirs ?? []).map((d) => [d.name, d])));
	const mediaCount = $derived(useGallery ? items.length : media.length);

	// Mostly documents: a list. Mostly photos (or only folders): a grid. Either can be flipped.
	const viewKey = $derived(L ? `${L.library_id}/${L.path}` : '');
	let flipped = $state<'grid' | 'list' | undefined>();
	$effect.pre(() => {
		const k = viewKey;
		untrack(() => (flipped = views.get(k)));
	});
	const view = $derived(flipped ?? (others.length > mediaCount ? 'list' : 'grid'));
	function setView(v: 'grid' | 'list') {
		flipped = v;
		views.set(viewKey, v);
	}

	// ------------------------------------------------------------------ selection
	const sel = new SvelteSet<string>();
	let gallery = $state<ReturnType<typeof Gallery>>();
	// Another folder begins with nothing picked. The same one read again (an upload arrived, say) keeps what's still in it.
	let pickedIn = '';
	$effect.pre(() => {
		const [folder, names] = [viewKey, new Set(L?.entries.map((e) => e.name))];
		untrack(() => {
			for (const n of [...sel]) if (folder !== pickedIn || !names.has(n)) sel.delete(n);
			pickedIn = folder;
		});
	});
	$effect(() => {
		if (sel.size) untrack(() => gallery?.clearSelection());
	});
	const picked = $derived(entries.filter((e) => sel.has(e.name)));
	const toggle = (name: string) => (sel.has(name) ? sel.delete(name) : sel.add(name));

	// ------------------------------------------------------------------ viewer
	let viewer = $state<ReturnType<typeof FileViewer>>();
	const viewable = $derived(
		entries
			.filter((e) => !e.is_dir && (e.uid || MEDIA.test(e.name)))
			.map<ViewFile>((e) => ({ name: e.name, path: pathOf(e), size: e.size, modified_at: e.modified_at, uid: e.uid, video: VIDEO.test(e.name) }))
	);
	function view1(e: FileEntry) {
		const i = viewable.findIndex((v) => v.name === e.name);
		if (i >= 0) viewer?.open(i);
	}

	// ------------------------------------------------------------------ actions
	let fileInput = $state<HTMLInputElement>();
	let moving = $state<string[]>([]);
	let moveOpen = $state(false);
	let shareOpen = $state(false);
	let shareTarget = $state<ShareTarget>({ type: 'file', library_id: 0, path: '' });
	let shareTitle = $state<string | undefined>();
	let menuOpen = $state(false);
	let requestOpen = $state(false);
	let drag = $state(0);

	async function act(fn: () => Promise<unknown>, done: string) {
		try {
			await fn();
			toast(done);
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

	function move(paths: string[]) {
		moving = paths;
		moveOpen = true;
	}

	async function trash(list0: FileEntry[]) {
		// Where they are now: this page may show another folder by the time they go.
		const { library_id } = L!;
		const at = new Map(list0.map((e) => [e, pathOf(e)]));
		let list: FileEntry[];
		try {
			const ok = new Set(await deletable(library_id, [...at.values()]));
			list = list0.filter((e) => ok.has(at.get(e)!));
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
				staying(0, list0.length - list.length),
			items: list.map((e) => ({ name: e.is_dir ? `${e.name}/` : e.name, uid: e.uid ?? undefined, v: e.thumb_v ?? 0 })),
			confirm: `Move ${plural(list.length, 'item')} to Trash`,
			danger: true
		});
		if (!ok) return;
		const files = list.map((e) => ({ library_id, path: at.get(e)!, of: e }));
		await moveToTrash(files, (went) => went.forEach((e) => sel.delete(e.name)));
	}

	function share(target: ShareTarget, title?: string) {
		shareTarget = target;
		shareTitle = title;
		shareOpen = true;
		menuOpen = false;
	}
	const shareEntry = (e: FileEntry) =>
		share(e.is_dir ? { type: 'folder', library_id: L!.library_id, dir: pathOf(e) } : { type: 'file', library_id: L!.library_id, path: pathOf(e) });

	/** One file downloads as it is; folders and several things come as one zip. */
	function downloadPicked() {
		const one = picked.length === 1 && !picked[0].is_dir;
		download(one ? fileUrl(L!.library_id, pathOf(picked[0])) : zipUrl(L!.library_id, L!.path, picked.map((e) => e.name)));
	}

	async function showInAlbums() {
		menuOpen = false;
		try {
			const a = await api.linkFolder({ library_id: L!.library_id, dir: L!.path });
			toast(`“${a.name}” is in Albums now`, { action: { label: 'Open', run: () => goto(`/albums/${encodeURIComponent(a.id)}`) } });
		} catch (e) {
			report(e);
		}
	}

	function upload(files: FileList | null) {
		if (!files?.length || !L) return;
		enqueue([...files], L.library_id, L.path);
		toast(`Uploading ${plural(files.length, 'file')} to ${segments.at(-1) ?? lib?.name}`);
	}

	/** Every file in a dropped file or folder, with the folder it goes in (relative to here). */
	async function filesOf(entry: FileSystemEntry, dir: string, out: [File, string][]) {
		if (entry.isFile) {
			out.push([await new Promise<File>((res, rej) => (entry as FileSystemFileEntry).file(res, rej)), dir]);
		} else if (entry.isDirectory) {
			const sub = joinPath(dir, entry.name);
			const reader = (entry as FileSystemDirectoryEntry).createReader();
			for (;;) {
				const batch = await new Promise<FileSystemEntry[]>((res, rej) => reader.readEntries(res, rej));
				if (!batch.length) break;
				for (const e of batch) await filesOf(e, sub, out);
			}
		}
	}

	async function drop(e: DragEvent) {
		e.preventDefault();
		drag = 0;
		if (!L?.writable || !e.dataTransfer) return;
		// Read the dropped entries now: they're gone once this handler awaits.
		const dropped = [...e.dataTransfer.items].map((i) => i.webkitGetAsEntry?.()).filter((x): x is FileSystemEntry => !!x);
		const plain = [...e.dataTransfer.files];
		const out: [File, string][] = [];
		try {
			if (dropped.length) for (const d of dropped) await filesOf(d, '', out);
			else out.push(...plain.map((f) => [f, ''] as [File, string]));
		} catch (err) {
			report(err);
			return;
		}
		if (!out.length) return;
		const target = { id: L.library_id, path: L.path };
		for (const [f, d] of out) enqueue([f], target.id, joinPath(target.path, d));
		const folders = dropped.filter((d) => d.isDirectory).length;
		toast(`Uploading ${plural(out.length, 'file')}${folders ? ` in ${plural(folders, 'folder')}` : ''}`);
	}

	const hasFiles = (e: DragEvent) => !!e.dataTransfer?.types.includes('Files');

	// ------------------------------------------------------------------ looks
	function iconOf(e: FileEntry): IconName {
		if (e.is_dir) return 'folder';
		if (VIDEO.test(e.name)) return 'video';
		if (MEDIA.test(e.name)) return 'image';
		if (/\.(mp3|m4a|aac|wav|ogg|oga|opus|flac)$/i.test(e.name)) return 'music';
		if (/\.(zip|7z|rar|tar|gz)$/i.test(e.name)) return 'archive';
		if (/\.(pdf|docx?|txt|md|odt|rtf|csv|xlsx?|pptx?)$/i.test(e.name)) return 'file-text';
		return 'file';
	}
	const subtitle = $derived(
		[dirs.length && plural(dirs.length, 'folder'), mediaCount && plural(mediaCount, 'photo or video', 'photos and videos'), others.length && plural(others.length, 'file')]
			.filter(Boolean)
			.join(' · ') || (needle ? 'Nothing matches' : 'Empty')
	);

	// The list of libraries: photo libraries show a cover.
	const rootCover = (l: LibraryInfo) => data.roots?.dirs.find((d: DirSummary) => (d.library_id ?? null) === l.id || d.name === l.name);
	const sortedLibs = $derived([...libs].sort((a, b) => Number(a.kind === 'files') - Number(b.kind === 'files') || a.name.localeCompare(b.name)));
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
	onclick={(e) => {
		if (menuOpen && !(e.target as Element).closest('.menu-wrap')) menuOpen = false;
	}}
	onkeydown={(e) => {
		if (e.key === 'Escape' && menuOpen) menuOpen = false;
		else if (e.key === 'Escape' && sel.size && !document.querySelector('dialog[open]')) sel.clear();
	}}
/>

{#if !L}
	<PageHeader title="Files" subtitle="Your folders on the PC, photos and documents alike" />
	{#if !libs.length}
		<EmptyState icon="folder" title="No library folders yet" body="An admin adds folders in Settings → Libraries.">
			{#if page.data.me?.user.is_admin}<a class="btn btn-primary" href="/settings/libraries">Add a folder</a>{/if}
		</EmptyState>
	{:else}
		<ul class="grid gap-3 p-3 sm:grid-cols-2 sm:p-5 xl:grid-cols-3">
			{#each sortedLibs as l (l.id)}
				{@const cover = rootCover(l)}
				<li>
					<a href="/files/{l.id}" class="lib card flex gap-4 p-3">
						<span class="relative grid size-16 shrink-0 place-items-center overflow-hidden rounded-lg bg-primary-container text-on-primary-container">
							{#if cover?.cover}<Thumb uid={cover.cover} v={cover.cover_thumb_v} />{:else}<Icon name="folder" size={28} />{/if}
						</span>
						<span class="min-w-0 flex-1">
							<span class="block truncate font-semibold">{l.name}</span>
							<span class="hint block truncate">
								{l.kind === 'files' ? 'Files' : plural(l.item_count, 'photo or video', 'photos and videos')}
							</span>
							<span class="mt-1 flex flex-wrap gap-1.5">
								{#if !l.online}<span class="badge badge-error">Not connected</span>{/if}
								{#if !l.writable}<span class="badge">Read-only</span>{/if}
							</span>
							{#if l.total_bytes && l.free_bytes != null}
								<span class="mt-2 block h-1.5 overflow-hidden rounded-full bg-surface3">
									<span
										class="block h-full rounded-full {l.free_bytes / l.total_bytes < 0.1 ? 'bg-warning' : 'bg-primary'}"
										style:width="{(1 - l.free_bytes / l.total_bytes) * 100}%"
									></span>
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
	<PageHeader title={segments.at(-1) ?? lib?.name ?? 'Files'} {subtitle} back={segments.length ? here(segments.slice(0, -1).join('/')) : '/files'}>
		{#if L.writable}
			<button type="button" class="btn btn-primary max-sm:px-3" onclick={() => fileInput?.click()} aria-label="Upload files" title="Upload files">
				<Icon name="upload" size={18} /><span class="max-sm:hidden">Upload</span>
			</button>
			<button type="button" class="icon-btn" aria-label="New folder" title="New folder" onclick={newFolder}><Icon name="folder-plus" /></button>
			<input bind:this={fileInput} type="file" multiple hidden onchange={(e) => (upload(e.currentTarget.files), (e.currentTarget.value = ''))} />
		{/if}
		<button
			type="button"
			class="icon-btn"
			aria-label={view === 'grid' ? 'Show as a list' : 'Show as a grid'}
			title={view === 'grid' ? 'Show as a list' : 'Show as a grid'}
			onclick={() => setView(view === 'grid' ? 'list' : 'grid')}><Icon name={view === 'grid' ? 'list' : 'grid'} /></button
		>
		<div class="menu-wrap relative">
			<button type="button" class="icon-btn" aria-label="More for this folder" title="More" aria-haspopup="menu" aria-expanded={menuOpen} onclick={() => (menuOpen = !menuOpen)}>
				<Icon name="more" />
			</button>
			{#if menuOpen}
				<div class="menu" role="menu">
					<p class="px-3 pt-1 pb-1 text-caption font-semibold text-muted">Sort by</p>
					{#each [['name', 'Name'], ['date', 'Date'], ['size', 'Size']] as [k, label] (k)}
						<button
							type="button"
							role="menuitemradio"
							aria-checked={sortPref.key === k}
							onclick={() => {
								sortPref = sortPref.key === k ? { key: k as 'name', dir: -sortPref.dir } : { key: k as 'name', dir: k === 'name' ? 1 : -1 };
							}}
						>
							<Icon name={sortPref.key === k ? (sortPref.dir > 0 ? 'chevron-up' : 'chevron-down') : 'sort'} size={18} />{label}
						</button>
					{/each}
					<hr />
					<button type="button" role="menuitem" onclick={() => share({ type: 'folder', library_id: L.library_id, dir: L.path }, segments.at(-1) ?? lib?.name)}>
						<Icon name="share" size={18} />Share this folder
					</button>
					{#if L.writable}
						<button
							type="button"
							role="menuitem"
							onclick={() => {
								menuOpen = false;
								requestOpen = true;
							}}><Icon name="inbox" size={18} />Request files</button
						>
					{/if}
					<button
						type="button"
						role="menuitem"
						onclick={() => {
							menuOpen = false;
							download(zipUrl(L.library_id, L.path));
						}}><Icon name="archive" size={18} />Download as zip</button
					>
					{#if photoLib}
						<button type="button" role="menuitem" onclick={showInAlbums}><Icon name="album" size={18} />Show in Albums</button>
					{/if}
				</div>
			{/if}
		</div>
		{#snippet below()}
			{#if picked.length}
				<div class="flex flex-wrap items-center gap-1 bg-primary-container px-2 py-1.5 text-on-primary-container sm:px-4" role="toolbar" aria-label="Selected files">
					<button type="button" class="icon-btn" aria-label="Clear selection" onclick={() => sel.clear()}><Icon name="x" /></button>
					<span class="mr-auto font-semibold">{picked.length} selected</span>
					<button type="button" class="btn btn-ghost btn-sm" onclick={downloadPicked}>
						<Icon name="download" size={16} /><span class="max-sm:sr-only">{picked.length === 1 && !picked[0].is_dir ? 'Download' : 'Download zip'}</span>
					</button>
					{#if picked.length === 1}
						<button type="button" class="btn btn-ghost btn-sm" onclick={() => shareEntry(picked[0])}><Icon name="share" size={16} /><span class="max-sm:sr-only">Share</span></button>
					{/if}
					{#if L.writable}
						{#if picked.length === 1}
							<button type="button" class="btn btn-ghost btn-sm" onclick={() => rename(picked[0])}><Icon name="pencil" size={16} /><span class="max-sm:sr-only">Rename</span></button>
						{/if}
						<button type="button" class="btn btn-ghost btn-sm" onclick={() => move(picked.map(pathOf))}><Icon name="folder-move" size={16} /><span class="max-sm:sr-only">Move</span></button>
						<span class="mx-1 h-5 w-px shrink-0 bg-outline" aria-hidden="true"></span>
						<button type="button" class="btn btn-ghost btn-sm text-danger" onclick={() => trash(picked)}><Icon name="trash" size={16} /><span class="max-sm:sr-only">Delete</span></button>
					{/if}
				</div>
			{:else}
				<div class="flex items-center gap-2 px-3 pb-2 sm:px-5">
					<nav aria-label="Folder path" class="min-w-0 flex-1 overflow-x-auto">
						<ol class="flex items-center gap-1 text-label whitespace-nowrap text-muted">
							<li><a class="rounded-sm px-1 hover:text-text hover:underline" href="/files">Files</a></li>
							<li class="flex items-center gap-1">
								<Icon name="chevron-right" size={14} class="text-faint" />
								<a class="rounded-sm px-1 hover:text-text hover:underline {segments.length ? '' : 'font-semibold text-text'}" href={here('')} aria-current={segments.length ? undefined : 'page'}
									>{lib?.name}</a
								>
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
					<label class="find">
						<Icon name="search" size={16} class="text-muted" />
						<input type="search" bind:value={find} placeholder="Find in this folder" aria-label="Find in this folder" />
					</label>
				</div>
			{/if}
		{/snippet}
	</PageHeader>

	{#if !L.writable}
		<p class="mx-3 mt-3 flex items-center gap-2 rounded-lg bg-surface2 px-4 py-2.5 text-label text-muted sm:mx-5">
			<Icon name="lock" size={16} /> This folder is read-only. You can browse, download and share, but not change files here.
		</p>
	{/if}

	{#snippet pick(e: FileEntry)}
		<button
			type="button"
			class="pick"
			class:on={sel.has(e.name)}
			aria-label="Select {e.name}"
			aria-pressed={sel.has(e.name)}
			onclick={(ev) => {
				ev.preventDefault();
				ev.stopPropagation();
				toggle(e.name);
			}}><Icon name="check" size={14} /></button
		>
	{/snippet}

	{#snippet row(e: FileEntry)}
		{@const checked = sel.has(e.name)}
		<li class="row grid grid-cols-[2rem_1fr_auto] items-center gap-3 rounded-md px-3 py-1.5 sm:grid-cols-[2rem_1fr_11rem_6rem]" class:checked>
			<input type="checkbox" class="check justify-self-center" aria-label="Select {e.name}" {checked} onchange={() => toggle(e.name)} />
			<div class="flex min-w-0 items-center gap-3">
				<span class="relative grid size-10 shrink-0 place-items-center overflow-hidden rounded-md bg-surface2 {e.is_dir ? 'text-primary' : 'text-muted'}">
					{#if e.uid}
						<Thumb uid={e.uid} v={e.thumb_v} />
					{:else if !e.is_dir && MEDIA.test(e.name)}
						<Icon name={iconOf(e)} />
						<img class="ft absolute inset-0 size-full object-cover" src={fileThumbUrl(L!.library_id, pathOf(e), e.modified_at)} alt="" loading="lazy" onload={(ev) => ev.currentTarget.classList.add('shown')} onerror={(ev) => ev.currentTarget.remove()} />
					{:else}
						<Icon name={iconOf(e)} />
					{/if}
				</span>
				<div class="min-w-0">
					{#if e.is_dir}
						<a class="block truncate font-semibold hover:text-primary hover:underline" href={here(pathOf(e))}>{e.name}</a>
					{:else if e.uid || MEDIA.test(e.name)}
						<button type="button" class="block max-w-full truncate text-left hover:text-primary hover:underline" onclick={() => view1(e)}>{e.name}</button>
					{:else if IN_TAB.test(e.name)}
						<a class="block truncate hover:text-primary hover:underline" href={fileOpenUrl(L!.library_id, pathOf(e))} target="_blank" rel="noopener" title="Open {e.name}">{e.name}</a>
					{:else}
						<a class="block truncate hover:text-primary hover:underline" href={fileUrl(L!.library_id, pathOf(e))} download title="Download {e.name}">{e.name}</a>
					{/if}
					<p class="hint truncate sm:hidden">{fmtDateTime(e.modified_at)}{e.is_dir ? '' : ` · ${fmtBytes(e.size)}`}</p>
				</div>
			</div>
			<span class="hint max-sm:hidden">{fmtDateTime(e.modified_at)}</span>
			<span class="hint max-sm:hidden">{e.is_dir ? '—' : fmtBytes(e.size)}</span>
		</li>
	{/snippet}

	<div class="px-1 py-2 sm:px-3" class:selecting={sel.size > 0}>
		{#if !entries.length && !items.length}
			{#if needle}
				<EmptyState icon="search" title="Nothing matches “{find.trim()}”" body="Only this folder is searched, not its subfolders.">
					<button type="button" class="btn" onclick={() => (find = '')}>Clear the search</button>
				</EmptyState>
			{:else}
				<EmptyState icon="folder" title="This folder is empty" body={L.writable ? 'Upload files, or drag files and folders onto this page.' : 'There is nothing in this folder.'}>
					{#if L.writable}<button type="button" class="btn btn-primary" onclick={() => fileInput?.click()}><Icon name="upload" size={18} /> Upload files</button>{/if}
				</EmptyState>
			{/if}
		{:else if view === 'list'}
			<div class="grid grid-cols-[2rem_1fr_auto] items-center gap-3 px-3 py-1 text-caption font-semibold text-muted sm:grid-cols-[2rem_1fr_11rem_6rem]">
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
						onclick={() => (sortPref = sortPref.key === k ? { key: k as 'name', dir: -sortPref.dir } : { key: k as 'name', dir: k === 'name' ? 1 : -1 })}
						aria-label="Sort by {label.toLowerCase()}"
					>
						{label}{#if sortPref.key === k}<Icon name={sortPref.dir > 0 ? 'chevron-up' : 'chevron-down'} size={14} />{/if}
					</button>
				{/each}
			</div>
			<ul>
				{#each entries as e (e.name)}{@render row(e)}{/each}
			</ul>
		{:else}
			{#if dirs.length}
				<ul class="grid grid-cols-[repeat(auto-fill,minmax(9.5rem,1fr))] gap-x-3 gap-y-4 px-2 pt-2">
					{#each dirs as d (d.name)}
						{@const c = covers.get(d.name)}
						<li class="tile relative" class:checked={sel.has(d.name)}>
							<a href={here(pathOf(d))} class="folder group block rounded-lg">
								<span class="relative block aspect-square overflow-hidden rounded-lg bg-surface2">
									{#if c?.cover}
										<Thumb uid={c.cover} v={c.cover_thumb_v} class="transition-transform duration-200 group-hover:scale-[1.03]" />
										<span class="absolute top-2 left-2 grid size-8 place-items-center rounded-md bg-black/45 text-white"><Icon name="folder" size={16} /></span>
									{:else}
										<span class="grid h-full place-items-center text-primary"><Icon name="folder" size={40} /></span>
									{/if}
								</span>
								<span class="mt-2 block truncate font-semibold">{d.name}</span>
								<span class="hint block truncate">{c ? plural(c.count, 'item') + (c.latest ? ` · ${fmtDay(c.latest)}` : '') : fmtDay(d.modified_at)}</span>
							</a>
							{@render pick(d)}
						</li>
					{/each}
				</ul>
			{/if}

			{#if mediaCount}
				<h2 class="mt-6 mb-2 px-2 text-label font-semibold text-muted">Photos and videos</h2>
				{#if useGallery}
					<Gallery bind:this={gallery} {sections} headers={false} label="Photos in {segments.at(-1) ?? lib?.name}" onselect={(n) => n && sel.clear()}>
						{#snippet actions(chosen: ItemSummary[], clear: () => void)}
							{#if L.writable}
								<button
									type="button"
									class="btn btn-ghost px-2.5 lg:px-3"
									aria-label="Move to another folder"
									title="Move to another folder"
									onclick={() => {
										move(chosen.map((i) => i.path));
										clear();
									}}><Icon name="folder-move" /><span class="max-lg:hidden">Move</span></button
								>
							{/if}
						{/snippet}
					</Gallery>
				{:else}
					<ul class="grid grid-cols-[repeat(auto-fill,minmax(7.5rem,1fr))] gap-1 px-2">
						{#each media as m (m.name)}
							<li class="tile media relative aspect-square overflow-hidden rounded-md bg-surface2" class:checked={sel.has(m.name)}>
								<button
									type="button"
									class="absolute inset-0 grid place-items-center text-faint"
									aria-label="Open {m.name}"
									onclick={() => (sel.size ? toggle(m.name) : view1(m))}
								>
									<Icon name={iconOf(m)} size={28} />
									<img class="ft absolute inset-0 size-full object-cover" src={fileThumbUrl(L.library_id, pathOf(m), m.modified_at)} alt="" loading="lazy" onload={(ev) => ev.currentTarget.classList.add('shown')} onerror={(ev) => ev.currentTarget.remove()} />
									{#if VIDEO.test(m.name)}<span class="vid"><Icon name="play" size={14} /></span>{/if}
								</button>
								{@render pick(m)}
							</li>
						{/each}
					</ul>
				{/if}
			{/if}

			{#if others.length}
				<h2 class="mt-6 mb-1 px-2 text-label font-semibold text-muted">Files</h2>
				<ul>
					{#each others as e (e.name)}{@render row(e)}{/each}
				</ul>
			{/if}
		{/if}
	</div>

	{#if drag > 0}
		<div class="drop" aria-hidden="true">
			<Icon name="upload" size={40} />
			<p class="text-title">Drop files or folders to upload to {segments.at(-1) ?? lib?.name}</p>
		</div>
	{/if}

	<MoveTo
		bind:open={moveOpen}
		libraryId={L.library_id}
		libraryName={lib?.name ?? 'Library'}
		start={L.path}
		{moving}
		onpick={(dest) => act(() => api.move({ library_id: L.library_id, paths: moving, dest }), `Moved ${plural(moving.length, 'item')}`)}
	/>
	<ShareSheet bind:open={shareOpen} target={shareTarget} title={shareTitle} />
	<RequestFiles bind:open={requestOpen} libraryId={L.library_id} dir={L.path} folderName={segments.at(-1) ?? lib?.name} />
	<FileViewer bind:this={viewer} libraryId={L.library_id} files={viewable} />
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
	.folder:hover .font-semibold {
		color: var(--c-primary);
	}
	.folder:active,
	.tile.media:active {
		transform: scale(0.98);
	}
	.tile.media:hover img {
		filter: brightness(1.08);
	}
	.tile.checked :global(.folder > span:first-child),
	.tile.media.checked {
		outline: 3px solid var(--c-primary);
		outline-offset: -3px;
	}
	.pick {
		position: absolute;
		top: 0.4rem;
		right: 0.4rem;
		z-index: 2;
		display: grid;
		place-items: center;
		width: 1.75rem;
		height: 1.75rem;
		border-radius: 999px;
		border: 2px solid #fff;
		background: #00000055;
		color: transparent;
		opacity: 0;
		transition:
			opacity var(--m-fast),
			background-color var(--m-fast);
	}
	.tile:hover .pick,
	.pick:focus-visible,
	.selecting .pick,
	.pick.on {
		opacity: 1;
	}
	.pick:hover {
		background: #00000088;
		color: #ffffffaa;
	}
	.pick.on {
		background: var(--c-primary);
		border-color: var(--c-primary);
		color: var(--c-on-primary);
	}
	.pick:active {
		transform: scale(0.9);
	}
	.ft {
		opacity: 0;
		transition: opacity var(--m-base) var(--ease-standard);
	}
	.ft:global(.shown) {
		opacity: 1;
	}
	.vid {
		position: absolute;
		right: 0.35rem;
		bottom: 0.35rem;
		display: grid;
		place-items: center;
		width: 1.5rem;
		height: 1.5rem;
		border-radius: 999px;
		background: #000000a0;
		color: #fff;
	}
	.find {
		display: flex;
		align-items: center;
		gap: 0.375rem;
		flex: none;
		width: min(14rem, 42vw);
		min-height: 2.25rem;
		padding: 0 0.625rem;
		border: 1px solid var(--c-outline);
		border-radius: 999px;
		background: var(--c-surface);
		transition: border-color var(--m-fast);
	}
	.find:hover {
		border-color: var(--c-outline-strong);
	}
	.find:focus-within {
		border-color: var(--c-primary);
		box-shadow: 0 0 0 3px color-mix(in srgb, var(--c-primary) 25%, transparent);
	}
	.find input {
		min-width: 0;
		flex: 1;
		border: 0;
		background: transparent;
		color: var(--c-text);
		font-size: var(--text-label);
		outline: none;
	}
	.menu {
		position: absolute;
		top: calc(100% + 0.25rem);
		right: 0;
		z-index: 30;
		min-width: 13rem;
		padding: 0.375rem;
		border: 1px solid var(--c-outline);
		border-radius: var(--r-lg);
		background: var(--c-surface);
		box-shadow: var(--shadow-card);
		animation: menu-in var(--m-fast) var(--ease-standard);
	}
	@keyframes menu-in {
		from {
			opacity: 0;
			transform: translateY(-4px);
		}
	}
	.menu button {
		display: flex;
		width: 100%;
		align-items: center;
		gap: 0.625rem;
		min-height: 2.5rem;
		padding: 0 0.75rem;
		border-radius: var(--r-md);
		text-align: left;
	}
	.menu button:hover {
		background: var(--c-surface2);
	}
	.menu button:active {
		background: var(--c-surface3);
	}
	.menu button[aria-checked='true'] {
		color: var(--c-primary);
		font-weight: 600;
	}
	.menu hr {
		margin: 0.375rem 0.5rem;
		border: 0;
		border-top: 1px solid var(--c-outline);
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
