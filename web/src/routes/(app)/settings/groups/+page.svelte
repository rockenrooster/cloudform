<script lang="ts">
	import { invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '#lib/api.ts';
	import { confirmDialog, promptDialog, report, toast } from '#lib/state.svelte.ts';
	import type { Group } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import Dialog from '#lib/components/Dialog.svelte';
	import FolderPicker from '#lib/components/FolderPicker.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();
	const meId = $derived(page.data.me!.user.id);
	const userName = (id: number) => data.users.find((u) => u.user.id === id)?.user.display_name ?? `User ${id}`;
	const libName = (id: number) => data.libraries.find((l) => l.id === id)?.name ?? `Library ${id}`;
	const parts = (p: string) => p.split(/[\\/]/).filter(Boolean);

	let open = $state(false);
	let editing = $state<Group | null>(null);
	let form = $state({ name: '', member_ids: [] as number[], library_ids: [] as number[], backup_dir: null as string | null });
	let picking = $state(false);
	let busy = $state(false);
	let err = $state('');
	/** Other groups a library is in, for the folder list. */
	const elsewhere = (libId: number) => data.groups.filter((g) => g.id !== editing?.id && g.library_ids.includes(libId)).map((g) => g.name);

	function edit(g: Group | null) {
		editing = g;
		err = '';
		form = g
			? { name: g.name, member_ids: [...g.member_ids], library_ids: [...g.library_ids], backup_dir: g.backup_dir }
			: { name: '', member_ids: [meId], library_ids: [], backup_dir: null };
		open = true;
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		err = '';
		const body = {
			name: form.name.trim(),
			member_ids: form.member_ids,
			library_ids: form.library_ids,
			// Only when it changed: '' means none.
			backup_dir: form.backup_dir === (editing?.backup_dir ?? null) ? null : (form.backup_dir ?? '')
		};
		try {
			if (editing) await api.patchGroup(editing.id, body);
			else await api.addGroup(body);
			toast(editing ? 'Saved' : `Added ${body.name}`);
			open = false;
			await invalidateAll();
		} catch (e) {
			err = (e as Error).message;
		} finally {
			busy = false;
		}
	}

	async function remove() {
		const g = editing!;
		const ok = await confirmDialog({
			title: `Delete the group "${g.name}"?`,
			body: "Nothing on the PC is deleted. Its folders become visible to every admin, and to accounts they're ticked for. Members' phones switch to their own backup folder, or the default.",
			confirm: 'Delete group',
			danger: true
		});
		if (!ok) return;
		try {
			await api.deleteGroup(g.id);
			toast('Group deleted');
			open = false;
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	// ---- Encryption ----
	/** A recovery code being shown (once). */
	let shown = $state<{ group: string; code: string } | null>(null);
	let codeOpen = $state(false);
	let kept = $state(false);

	function cryptLine(g: Group) {
		const c = g.crypt;
		if (!c) return '';
		const p = c.progress && c.progress[1] ? ` (${c.progress[0]} of ${c.progress[1]} files checked)` : '';
		if (c.decrypting) return `Turning encryption off: decrypting${p}`;
		if (!c.unlocked) return 'Locked until one of its members signs in or opens the app';
		if (c.progress) return `Encrypting${p}`;
		return c.left ? `Not all encrypted. ${c.left}` : 'Encrypted';
	}

	/** The code as a small text file (for a USB stick or a password manager). */
	function downloadCode(s: { group: string; code: string }) {
		const text = [
			`Cloudform recovery code for ${s.group}`,
			'',
			s.code,
			'',
			`It unlocks the encrypted photos of ${s.group} if every member loses their way in: in Cloudform on the PC, Settings > Groups > ${s.group} > Unlock with the recovery code.`,
			'Using it is logged and the group is told. Keep this file away from the PC.',
			''
		].join('\r\n');
		const url = URL.createObjectURL(new Blob([text], { type: 'text/plain' }));
		const a = document.createElement('a');
		a.href = url;
		a.download = `Cloudform recovery code - ${s.group.replace(/[\\/:*?"<>|]/g, '_')}.txt`;
		a.click();
		setTimeout(() => URL.revokeObjectURL(url), 1000);
	}

	function showCode(group: string, code: string) {
		shown = { group, code };
		kept = false;
		codeOpen = true;
	}

	async function encrypt(g: Group) {
		const ok = await confirmDialog({
			title: `Encrypt ${g.name}'s photos?`,
			body:
				"Its photos and videos get encrypted on this PC, so nobody can open them in Explorer, and Cloudform opens them only for the group's members. " +
				"You get a recovery code once: print it or write it down. If every member loses their way in and the code is lost too, the photos are gone for good. " +
				"While no member has signed in since the PC restarted, new photos and share links wait. Dates and file names stay readable on the PC.",
			confirm: 'Encrypt'
		});
		if (!ok) return;
		try {
			const r = await api.encryptGroup(g.id);
			open = false;
			showCode(g.name, r.recovery_code);
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	async function decrypt(g: Group) {
		const ok = await confirmDialog({
			title: `Turn off encryption for ${g.name}?`,
			body: "Its photos are decrypted back into normal files, which admins can open on the PC again. Every member is told.",
			confirm: 'Turn off',
			typed: g.name,
			danger: true
		});
		if (!ok) return;
		try {
			await api.decryptGroup(g.id);
			toast('Decrypting');
			open = false;
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	async function newCode(g: Group) {
		const ok = await confirmDialog({
			title: `Make a new recovery code for ${g.name}?`,
			body: 'The old code stops working. Members are told.',
			confirm: 'Make a new code'
		});
		if (!ok) return;
		try {
			const r = await api.newRecoveryCode(g.id);
			open = false;
			showCode(g.name, r.recovery_code);
		} catch (e) {
			report(e);
		}
	}

	async function unlock(g: Group) {
		const code = await promptDialog({
			title: `Unlock ${g.name}`,
			body: "For when every member lost their way in (a lost phone and a forgotten password). Then they can sign in again. Members are told.",
			input: { label: 'Recovery code', placeholder: 'XXXXX-XXXXX-XXXXX-XXXXX-XXXXX' },
			confirm: 'Unlock'
		});
		if (!code) return;
		try {
			await api.unlockGroup(g.id, { code });
			toast(`${g.name} unlocked`);
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	// While files are being encrypted or decrypted, the list follows along.
	$effect(() => {
		if (!data.groups.some((g) => g.crypt?.progress || g.crypt?.decrypting)) return;
		const t = setInterval(() => invalidateAll(), 2000);
		return () => clearInterval(t);
	});
</script>

<PageHeader title="Groups" subtitle="Each group's folders are seen only by its members, admins included" back="/settings">
	<button type="button" class="btn btn-primary" onclick={() => edit(null)}><Icon name="plus" size={18} /> Add group</button>
</PageHeader>

<div class="mx-auto max-w-3xl space-y-3 px-3 py-4 sm:px-5">
	{#if !data.groups.length}
		<EmptyState
			icon="shield"
			title="No groups yet"
			body="Without groups, admins see every folder and everyone else sees the folders ticked for them. Add a group, like In-laws, to keep its photos to its members: its phones back up into its own folder, and nobody else sees it, admins included."
		/>
	{/if}
	<ul class="space-y-3">
		{#each data.groups as g (g.id)}
			<li>
				<button type="button" class="group-row card flex w-full items-center gap-4 p-4 text-left" onclick={() => edit(g)}>
					<span class="grid size-11 shrink-0 place-items-center rounded-full bg-primary-container text-on-primary-container"><Icon name="shield" /></span>
					<span class="min-w-0 flex-1">
						<span class="flex flex-wrap items-center gap-1.5 font-semibold">
							{g.name}
							{#if g.member_ids.includes(meId)}<span class="badge">You're in it</span>{/if}
							{#if g.crypt?.left}<span class="badge badge-warn"><Icon name="lock" size={12} /> Not all encrypted</span>
							{:else if g.crypt}<span class="badge badge-ok"><Icon name="lock" size={12} /> Encrypted</span>{/if}
						</span>
						{#if g.crypt}
							<span class="hint block {g.crypt.left ? 'text-warning' : 'truncate'} {g.crypt.unlocked ? '' : 'text-warning'}">{cryptLine(g)}</span>
						{/if}
						<span class="hint block truncate">{g.member_ids.length ? g.member_ids.map(userName).join(', ') : 'No members'}</span>
						<span class="hint block truncate">
							{g.library_ids.length ? g.library_ids.map(libName).join(', ') : 'No folders'}{g.backup_dir ? ` · phones back up to ${parts(g.backup_dir).at(-1)}` : ''}
						</span>
					</span>
					<Icon name="chevron-right" class="text-faint" />
				</button>
			</li>
		{/each}
	</ul>
</div>

<Dialog bind:open title={editing ? `Edit ${editing.name}` : 'Add a group'} size="sm">
	<form class="space-y-4" onsubmit={save}>
		<label class="block">
			<span class="label">Name</span>
			<input class="input" bind:value={form.name} required placeholder="Like In-laws" autocomplete="off" />
		</label>
		<fieldset>
			<legend class="label">Members</legend>
			<p class="hint mb-1">They see the folders below and each other's backups. Nobody else does, admins included.</p>
			<div class="space-y-1">
				{#each data.users as u (u.user.id)}
					<label class="flex items-center gap-3 rounded-md px-1 py-1.5 hover:bg-surface2">
						<input type="checkbox" class="check" value={u.user.id} bind:group={form.member_ids} />
						<span class="flex-1">{u.user.display_name}</span>
						{#if u.user.id === meId}<span class="badge">You</span>{/if}
						{#if u.user.is_admin}<span class="badge badge-primary">Admin</span>{/if}
					</label>
				{/each}
			</div>
			{#if !form.member_ids.includes(meId)}
				<p class="mt-1 flex items-start gap-1.5 text-label text-warning">
					<Icon name="alert" size={14} class="mt-0.5 shrink-0" />You're not a member, so you won't see these folders in Cloudform. You can still manage them here.
				</p>
			{/if}
		</fieldset>
		<fieldset>
			<legend class="label">Folders</legend>
			<p class="hint mb-1">Ticking one hides it from everyone outside this group.</p>
			<div class="space-y-1">
				{#each data.libraries as l (l.id)}
					{@const also = elsewhere(l.id)}
					<label class="flex items-center gap-3 rounded-md px-1 py-1.5 hover:bg-surface2">
						<input type="checkbox" class="check" value={l.id} bind:group={form.library_ids} />
						<span class="min-w-0 flex-1 truncate">{l.name}</span>
						{#if also.length}<span class="badge" title="Members of those groups see it too">Also {also.join(', ')}</span>{/if}
					</label>
				{:else}
					<p class="hint">No library folders yet. Pick a backup folder below to make one.</p>
				{/each}
			</div>
		</fieldset>
		<div>
			<span class="label">Members' phones back up to</span>
			<div class="flex items-center gap-2">
				<p class="min-w-0 flex-1 rounded-md bg-surface2 px-3 py-1.5" title={form.backup_dir ?? ''}>
					{#if form.backup_dir}
						{@const p = parts(form.backup_dir)}
						<span class="block truncate font-semibold">{p.at(-1)}</span>
						<span class="block truncate font-code text-label text-muted">{p.slice(0, -1).join('\\')}</span>
					{:else}
						<span class="block py-0.5 text-label text-muted">Their own folder, or the default (Settings → Backups)</span>
					{/if}
				</p>
				<button type="button" class="btn btn-sm" onclick={() => (picking = true)}><Icon name="folder" size={16} /> Choose</button>
			</div>
			{#if form.backup_dir}
				<button type="button" class="btn btn-ghost btn-sm mt-1 -ml-2" onclick={() => (form.backup_dir = null)}>None</button>
			{/if}
			<span class="hint mt-1 block">
				Photos go into year folders inside it, unless a member has a backup folder of their own (Settings → Users) or is in more than one group. It must be in one of
				the folders above; a folder outside your libraries becomes one of this group's.
			</span>
		</div>
		{#if editing}
			{@const g = editing}
			<section class="space-y-2 rounded-lg border border-outline p-3">
				<p class="flex items-center gap-2 font-semibold"><Icon name="lock" size={16} /> Encryption</p>
				{#if !g.crypt}
					<p class="hint">
						Encrypt its photos on this PC, so nobody (admins included) can open them in Explorer, and Cloudform opens them only for its members.
					</p>
					<button type="button" class="btn btn-sm" onclick={() => encrypt(g)}><Icon name="lock" size={16} /> Encrypt its photos…</button>
				{:else}
					<p class="hint {g.crypt.unlocked ? '' : 'text-warning'}">{cryptLine(g)}</p>
					{#if g.crypt.waiting?.length}
						<p class="hint">
							Not set up yet: {g.crypt.waiting.map(userName).join(', ')}. They're set up when they sign in or open the app while the group is
							unlocked. If the PC restarts before anyone is, unlock it with the recovery code.
						</p>
					{/if}
					<div class="flex flex-wrap gap-2">
						{#if !g.crypt.unlocked}
							<button type="button" class="btn btn-sm" onclick={() => unlock(g)}><Icon name="key" size={16} /> Unlock with the recovery code…</button>
						{:else if !g.crypt.decrypting}
							<button type="button" class="btn btn-sm" onclick={() => newCode(g)}><Icon name="key" size={16} /> New recovery code…</button>
							<button type="button" class="btn btn-ghost btn-sm text-danger" onclick={() => decrypt(g)}>Turn off encryption…</button>
						{/if}
					</div>
				{/if}
			</section>
		{/if}
		{#if err}<p class="field-error" role="alert">{err}</p>{/if}
		<div class="flex flex-wrap items-center justify-end gap-2">
			{#if editing && !editing.crypt}
				<button type="button" class="btn btn-ghost btn-sm mr-auto text-danger" onclick={remove}>Delete group</button>
			{/if}
			<button type="button" class="btn btn-ghost" onclick={() => (open = false)}>Cancel</button>
			<button class="btn btn-primary" disabled={busy}>{editing ? 'Save' : 'Add group'}</button>
		</div>
	</form>
</Dialog>
<FolderPicker bind:open={picking} onpick={(p) => (form.backup_dir = p)} />

<Dialog bind:open={codeOpen} title="Recovery code" size="sm" onclose={() => (shown = null)}>
	{#if shown}
		<div class="space-y-4">
			<p>
				This unlocks <strong>{shown.group}</strong> if every member loses their way in. It's shown only now, and Cloudform doesn't keep it.
			</p>
			<p class="recovery-code rounded-lg bg-surface2 px-3 py-4 text-center font-code text-title tracking-wider select-all">
				<span class="print-only block pb-2 font-body text-label">Cloudform recovery code for {shown.group}</span>{shown.code}
			</p>
			<div class="flex flex-wrap gap-2">
				<button
					type="button"
					class="btn btn-sm"
					onclick={async () => {
						await navigator.clipboard.writeText(shown!.code);
						toast('Copied');
					}}><Icon name="copy" size={16} /> Copy</button
				>
				<button type="button" class="btn btn-sm" onclick={() => downloadCode(shown!)}><Icon name="download" size={16} /> Download</button>
				<button type="button" class="btn btn-sm" onclick={() => window.print()}><Icon name="file-text" size={16} /> Print</button>
			</div>
			<p class="hint">Keep it away from this PC: printed, on a USB stick, or in a password manager. Using it later is logged and the group is told.</p>
			<label class="flex items-start gap-3">
				<input type="checkbox" class="check mt-0.5" bind:checked={kept} />
				<span>I printed, downloaded or wrote it down</span>
			</label>
			<div class="flex justify-end">
				<button type="button" class="btn btn-primary" disabled={!kept} onclick={() => (codeOpen = false)}>Done</button>
			</div>
		</div>
	{/if}
</Dialog>

<style>
	.print-only {
		display: none;
	}
	@media print {
		:global(body *) {
			visibility: hidden;
		}
		.recovery-code,
		.recovery-code * {
			visibility: visible;
		}
		.recovery-code {
			position: fixed;
			inset: 2rem auto auto 2rem;
			color: #000;
			background: none;
		}
		.print-only {
			display: block;
		}
	}
	.group-row {
		transition: border-color var(--m-fast), background-color var(--m-fast);
	}
	.group-row:hover {
		border-color: var(--c-primary);
		background: var(--c-surface2);
	}
	.group-row:active {
		transform: scale(0.99);
	}
</style>
