<script lang="ts">
	import { invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '#lib/api.ts';
	import { fmtDay } from '#lib/format.ts';
	import { confirmDialog, report, toast } from '#lib/state.svelte.ts';
	import type { AdminUser, SetupLink } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import Dialog from '#lib/components/Dialog.svelte';
	import FolderPicker from '#lib/components/FolderPicker.svelte';
	import Icon from '#lib/components/Icon.svelte';
	import PairPhone from '#lib/components/PairPhone.svelte';

	let { data } = $props();
	const meId = $derived(page.data.me!.user.id);
	const libName = (id: number) => data.libraries.find((l) => l.id === id)?.name ?? `Library ${id}`;
	const leaf = (p: string) => p.split(/[\\/]/).filter(Boolean).at(-1);
	/** Folders in no group: the ones ticked per account. A group's folders are seen by its members only. */
	const openLibs = $derived(data.libraries.filter((l) => !l.group_ids?.length));
	const groupsOf = (id: number) => data.groups.filter((g) => g.member_ids.includes(id));
	/** What an account sees outside its groups. */
	function sees(u: AdminUser) {
		if (u.user.is_admin) return openLibs.length ? 'Every folder outside groups' : '';
		const own = u.library_ids.filter((id) => openLibs.some((l) => l.id === id));
		return own.length ? own.map(libName).join(', ') : groupsOf(u.user.id).length ? '' : 'No folders';
	}
	/** The group whose folder an account's phones use: its only group, if that has one. */
	const groupDest = (id: number) => {
		const gs = groupsOf(id);
		return gs.length === 1 && gs[0].backup_dir ? gs[0] : null;
	};
	/** Where an account's phones back up: its own folder, else its group's. */
	const backsUpTo = (u: AdminUser) => u.backup_dir ?? groupDest(u.user.id)?.backup_dir ?? null;

	let open = $state(false);
	let editing = $state<AdminUser | null>(null);
	let form = $state({
		username: '',
		display_name: '',
		password: '',
		is_admin: false,
		disabled: false,
		library_ids: [] as number[],
		backup_dir: null as string | null,
		share_albums: false,
		share_albums_edit: false,
		can_edit_photos: false
	});
	let picking = $state(false);
	let busy = $state(false);
	let err = $state('');
	const self = $derived(editing?.user.id === meId);

	// A one-time link for a first sign-in from anywhere (to set up the authenticator app).
	let link = $state<SetupLink | null>(null);
	let linkFor = $state('');
	let linkOpen = $state(false);
	let copied = $state(false);
	let linkInput = $state<HTMLInputElement>();

	async function makeLink() {
		try {
			linkFor = editing!.user.display_name;
			link = await api.makeSetupLink(editing!.user.id);
			copied = false;
			open = false;
			linkOpen = true;
		} catch (e) {
			report(e);
		}
	}

	async function copyLink() {
		try {
			await navigator.clipboard.writeText(link!.url);
		} catch {
			// Plain http (at home): no clipboard API, but a selected field still copies.
			linkInput?.select();
			document.execCommand('copy');
		}
		copied = true;
	}

	// Pairing a phone as an account: right after adding it, or from its dialog.
	let pairFor = $state<{ id: number; name: string } | null>(null);
	let pairOpen = $state(false);

	function pairPhone(id: number, name: string) {
		pairFor = { id, name };
		open = false;
		pairOpen = true;
	}

	const until = (ms: number) => new Date(ms).toLocaleString(undefined, { weekday: 'short', hour: 'numeric', minute: '2-digit' });

	function edit(u: AdminUser | null) {
		editing = u;
		err = '';
		form = u
			? {
					username: u.user.username,
					display_name: u.user.display_name,
					password: '',
					is_admin: u.user.is_admin,
					disabled: u.disabled,
					library_ids: [...u.library_ids],
					backup_dir: u.backup_dir,
					share_albums: u.user.share_albums,
					share_albums_edit: u.user.share_albums_edit,
					can_edit_photos: u.user.can_edit_photos
				}
			: {
					username: '',
					display_name: '',
					password: '',
					is_admin: false,
					disabled: false,
					library_ids: [],
					backup_dir: null,
					share_albums: false,
					share_albums_edit: false,
					can_edit_photos: false
				};
		open = true;
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		err = '';
		try {
			if (editing) {
				await api.patchUser(editing.user.id, {
					display_name: form.display_name.trim(),
					password: form.password || null,
					is_admin: form.is_admin,
					disabled: form.disabled,
					library_ids: form.library_ids,
					// Only when it changed: '' sends their phones back to the default.
					backup_dir: form.backup_dir === editing.backup_dir ? null : (form.backup_dir ?? ''),
					share_albums: form.share_albums,
					share_albums_edit: form.share_albums && form.share_albums_edit,
					can_edit_photos: form.can_edit_photos
				});
				toast('Saved');
			} else {
				const added = await api.addUser({
					username: form.username.trim(),
					display_name: form.display_name.trim() || form.username.trim(),
					password: form.password,
					is_admin: form.is_admin,
					library_ids: form.library_ids,
					backup_dir: form.backup_dir
				});
				toast(`Added ${added.user.display_name}. Give them their password in person.`);
				// Their phone next: the code pairs it as them.
				pairPhone(added.user.id, added.user.display_name);
			}
			open = false;
			await invalidateAll();
		} catch (e) {
			err = (e as Error).message;
		} finally {
			busy = false;
		}
	}

	async function resetMfa() {
		const ok = await confirmDialog({
			title: 'Reset two-step sign-in?',
			body: `For a lost phone: removes ${editing!.user.display_name}'s authenticator app, passkeys and recovery codes. Their next sign-in, from a browser at home or with a setup link from here, sets up a new authenticator app.`,
			confirm: 'Reset',
			danger: true
		});
		if (!ok) return;
		try {
			await api.patchUser(editing!.user.id, { reset_mfa: true });
			toast('Two-step sign-in reset');
			open = false;
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}

	async function remove() {
		const ok = await confirmDialog({
			title: `Delete ${editing!.user.display_name}'s account?`,
			body: "Their albums, favorites and share links are deleted too, and this can't be undone. Photos and files stay on the PC. To only stop them signing in, switch on Disabled instead.",
			typed: editing!.user.username,
			confirm: 'Delete account',
			danger: true
		});
		if (!ok) return;
		try {
			await api.deleteUser(editing!.user.id);
			toast('Account deleted');
			open = false;
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}
</script>

<PageHeader title="Users" subtitle="Each account sees only the folders you grant it" back="/settings">
	<button type="button" class="btn btn-primary" onclick={() => edit(null)}><Icon name="plus" size={18} /> Add user</button>
</PageHeader>

<ul class="mx-auto max-w-3xl space-y-3 px-3 py-4 sm:px-5">
	{#each data.users as u (u.user.id)}
		<li>
			<button type="button" class="user card flex w-full items-center gap-4 p-4 text-left {u.disabled ? 'opacity-60' : ''}" onclick={() => edit(u)}>
				<span class="grid size-11 shrink-0 place-items-center rounded-full bg-accent font-bold text-white">{u.user.display_name.slice(0, 1).toUpperCase()}</span>
				<span class="min-w-0 flex-1">
					<span class="flex flex-wrap items-center gap-1.5 font-semibold">
						{u.user.display_name}
						{#if u.user.id === meId}<span class="badge">You</span>{/if}
						{#if u.user.is_admin}<span class="badge badge-primary">Admin</span>{/if}
						{#if u.disabled}<span class="badge badge-error">Disabled</span>{/if}
						{#each groupsOf(u.user.id) as g (g.id)}<span class="badge"><Icon name="shield" size={12} /> {g.name}</span>{/each}
						{#if u.user.has_totp}<span class="badge badge-ok"><Icon name="shield-check" size={12} /> Two-step</span>
						{:else}<span class="badge badge-warn">Sets up two-step at first sign-in</span>{/if}
					</span>
					<span class="hint block truncate">
						{[u.user.username, sees(u), backsUpTo(u) ? `phones back up to ${leaf(backsUpTo(u)!)}` : '', `since ${fmtDay(u.created_at)}`]
							.filter(Boolean)
							.join(' · ')}
					</span>
				</span>
				<Icon name="chevron-right" class="text-faint" />
			</button>
		</li>
	{/each}
</ul>

<Dialog bind:open title={editing ? `Edit ${editing.user.display_name}` : 'Add a user'} size="sm">
	<form class="space-y-4" onsubmit={save}>
		{#if !editing}
			<label class="block">
				<span class="label">Username</span>
				<input class="input" bind:value={form.username} required autocapitalize="none" spellcheck="false" autocomplete="off" />
			</label>
		{/if}
		<label class="block">
			<span class="label">Name</span>
			<input class="input" bind:value={form.display_name} placeholder="Shown in the app" />
		</label>
		<label class="block">
			<span class="label">{editing ? 'New password' : 'Password'}</span>
			<input class="input" type="password" bind:value={form.password} autocomplete="new-password" minlength="10" required={!editing} placeholder={editing ? 'Leave empty to keep it' : ''} />
			<span class="hint mt-1 block">At least 10 characters.</span>
		</label>
		<fieldset>
			<legend class="label">Folders they can see</legend>
			<p class="hint mb-1">
				Only what's ticked. A folder picked under "Their phones back up to" is added by itself.{openLibs.length < data.libraries.length
					? " Folders in a group aren't listed: only the group's members see them."
					: ''}
			</p>
			<div class="space-y-1">
				{#each openLibs as l (l.id)}
					<label class="flex items-center gap-3 rounded-md px-1 py-1.5 hover:bg-surface2">
						<input type="checkbox" class="check" value={l.id} bind:group={form.library_ids} />
						<span class="flex-1">{l.name}</span>
						<span class="badge">{l.writable ? 'Writable' : 'Read-only'}</span>
					</label>
				{:else}
					<p class="hint">Every folder is in a group.</p>
				{/each}
			</div>
			{#if editing && groupsOf(editing.user.id).length}
				<p class="hint mt-1">
					Plus their groups' folders: {groupsOf(editing.user.id)
						.map((g) => g.name)
						.join(', ')} (<a class="underline" href="/settings/groups">Groups</a>).
				</p>
			{/if}
		</fieldset>
		<div>
			<span class="label">Their phones back up to</span>
			<div class="flex items-center gap-2">
				<p class="min-w-0 flex-1 rounded-md bg-surface2 px-3 py-1.5" title={form.backup_dir ?? ''}>
					{#if form.backup_dir}
						{@const parts = form.backup_dir.split(/[\\/]/).filter(Boolean)}
						<span class="block truncate font-semibold">{parts.at(-1)}</span>
						<span class="block truncate font-code text-label text-muted">{parts.slice(0, -1).join('\\')}</span>
					{:else}
						{@const g = editing && groupDest(editing.user.id)}
						<span class="block py-0.5 text-label text-muted">{g ? `Their group's folder (${g.name}: ${leaf(g.backup_dir!)})` : 'The default (Settings → Backups)'}</span>
					{/if}
				</p>
				<button type="button" class="btn btn-sm" onclick={() => (picking = true)}><Icon name="folder" size={16} /> Choose</button>
			</div>
			{#if form.backup_dir}
				<button type="button" class="btn btn-ghost btn-sm mt-1 -ml-2" onclick={() => (form.backup_dir = null)}>Use the default instead</button>
			{/if}
			<span class="hint mt-1 block">
				Any folder on this PC; photos go into year folders inside it. Phones they already paired switch to it too, and photos already
				backed up stay where they are. A folder outside your libraries becomes a library of its own that only they and admins see.
			</span>
		</div>
		<label class="flex items-start gap-3">
			<span class="min-w-0 flex-1">
				<span class="block font-semibold">Admin</span>
				<span class="hint">Can change settings and add people, and sees every folder except other groups'. At home only.</span>
			</span>
			<input type="checkbox" role="switch" class="switch" bind:checked={form.is_admin} disabled={self} />
		</label>
		{#if editing}
			<label class="flex items-start gap-3">
				<span class="min-w-0 flex-1">
					<span class="block font-semibold">Disabled</span>
					<span class="hint">Can't sign in, and their phones stop backing up. Nothing is deleted.</span>
				</span>
				<input type="checkbox" role="switch" class="switch" bind:checked={form.disabled} disabled={self} />
			</label>
			<label class="flex items-start gap-3">
				<span class="min-w-0 flex-1">
					<span class="block font-semibold">Share their albums</span>
					<span class="hint">Everyone who sees the photos in an album they made sees the album too.</span>
				</span>
				<input type="checkbox" role="switch" class="switch" bind:checked={form.share_albums} />
			</label>
			{#if form.share_albums}
				<label class="flex items-start gap-3">
					<span class="min-w-0 flex-1">
						<span class="block font-semibold">Let others change their albums</span>
						<span class="hint">Rename them, pick covers, and add or take out photos, but not delete them.</span>
					</span>
					<input type="checkbox" role="switch" class="switch" bind:checked={form.share_albums_edit} />
				</label>
			{/if}
			<label class="flex items-start gap-3">
				<span class="min-w-0 flex-1">
					<span class="block font-semibold">Can edit photos</span>
					<span class="hint">
						{form.is_admin ? 'Admins always can. ' : ''}Turn photos and videos they see the right way up, whoever's phone they came
						from. The file on the PC changes; its dates stay.
					</span>
				</span>
				<input
					type="checkbox"
					role="switch"
					class="switch"
					checked={form.is_admin || form.can_edit_photos}
					disabled={form.is_admin}
					onchange={(e) => (form.can_edit_photos = e.currentTarget.checked)}
				/>
			</label>
			<div class="flex flex-wrap gap-2 border-t border-outline pt-4">
				{#if !editing.disabled}
					<button type="button" class="btn btn-sm" onclick={() => pairPhone(editing!.user.id, editing!.user.display_name)}>
						<Icon name="qr" size={16} /> Pair a phone
					</button>
				{/if}
				{#if !self}
					{#if !editing.user.has_totp && !editing.disabled}
						<button type="button" class="btn btn-sm" onclick={makeLink}><Icon name="link" size={16} /> Setup link</button>
					{/if}
					<button type="button" class="btn btn-sm" onclick={resetMfa}>Reset two-step sign-in</button>
					<button type="button" class="btn btn-sm btn-ghost text-danger" onclick={remove}>Delete account</button>
				{/if}
			</div>
		{/if}
		{#if err}<p class="field-error" role="alert">{err}</p>{/if}
		<div class="flex justify-end gap-2">
			<button type="button" class="btn btn-ghost" onclick={() => (open = false)}>Cancel</button>
			<button class="btn btn-primary" disabled={busy}>{editing ? 'Save' : 'Add user'}</button>
		</div>
	</form>
</Dialog>
<FolderPicker bind:open={picking} onpick={(p) => (form.backup_dir = p)} />

<Dialog bind:open={pairOpen} title={pairFor ? `Pair ${pairFor.name}'s phone` : 'Pair a phone'} size="lg">
	{#if pairFor}
		{#key pairFor.id}<PairPhone user={pairFor} />{/key}
	{/if}
	{#snippet footer()}<button type="button" class="btn btn-primary" onclick={() => (pairOpen = false)}>Done</button>{/snippet}
</Dialog>

<Dialog bind:open={linkOpen} title="Setup link for {linkFor}" size="sm">
	{#if link}
		<div class="space-y-3">
			<p>
				Send this to {linkFor} with their password. It lets them sign in once from anywhere, to set up two-step sign-in with an authenticator app on their phone.
			</p>
			<input bind:this={linkInput} class="input font-code" readonly value={link.url} aria-label="Setup link" onfocus={(e) => e.currentTarget.select()} />
			<button type="button" class="btn btn-primary btn-sm" onclick={copyLink}>
				<Icon name={copied ? 'check' : 'copy'} size={16} />
				{copied ? 'Copied' : 'Copy link'}
			</button>
			<p class="hint">Works once, until {until(link.expires_at)}. Making a new one cancels this one.</p>
			{#if !link.public}
				<p class="field-error">No public address is set (Settings → Network), so this link only works on your home network.</p>
			{/if}
		</div>
	{/if}
</Dialog>

<style>
	.user {
		transition: border-color var(--m-fast), background-color var(--m-fast);
	}
	.user:hover {
		border-color: var(--c-primary);
		background: var(--c-surface2);
	}
	.user:active {
		transform: scale(0.99);
	}
</style>
