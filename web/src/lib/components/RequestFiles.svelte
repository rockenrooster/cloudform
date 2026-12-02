<script lang="ts">
	// Upload links ("Request files"): anyone with the link sends files into this folder and never
	// sees what's there. Made here, edited from Shared links.
	import { untrack } from 'svelte';
	import { api } from '#lib/api.ts';
	import { copyText } from '#lib/actions.ts';
	import { fmtBytes, fmtDay } from '#lib/format.ts';
	import { report, toast } from '#lib/state.svelte.ts';
	import type { ShareInfo } from '#lib/types.ts';
	import Dialog from '#lib/components/Dialog.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let {
		open = $bindable(false),
		libraryId = 0,
		dir = '',
		folderName = '',
		existing = null,
		onchange
	}: {
		open?: boolean;
		libraryId?: number;
		dir?: string;
		folderName?: string;
		/** Edit this upload link instead of making a new one. */
		existing?: ShareInfo | null;
		onchange?: (s: ShareInfo) => void;
	} = $props();

	const DAY = 86_400_000;
	const GB = 1_000_000_000;
	const expiries = [
		{ v: '1', label: '1 day' },
		{ v: '7', label: '7 days' },
		{ v: '30', label: '30 days' },
		{ v: 'never', label: 'Never' }
	];
	const rooms = [
		{ v: String(GB), label: '1 GB' },
		{ v: String(10 * GB), label: '10 GB' },
		{ v: String(50 * GB), label: '50 GB' },
		{ v: '0', label: 'No limit' }
	];

	let title = $state('');
	let note = $state('');
	let expiry = $state('7');
	let room = $state(String(10 * GB));
	let password = $state('');
	let perPerson = $state(false);
	let busy = $state(false);
	let link = $state<ShareInfo | null>(null);
	let copied = $state(false);
	const canShare = typeof navigator !== 'undefined' && 'share' in navigator;

	$effect(() => {
		if (open) untrack(reset);
	});

	function reset() {
		copied = false;
		password = '';
		busy = false;
		if (existing) {
			link = null;
			title = existing.title;
			note = existing.note ?? '';
			expiry = 'keep';
			room = String(existing.max_bytes ?? 0);
			perPerson = !!existing.per_person;
		} else {
			link = null;
			title = folderName ? `Files for ${folderName}` : 'Send files';
			note = '';
			expiry = '7';
			room = String(10 * GB);
			perPerson = false;
		}
	}

	const expiresAt = () => (expiry === 'never' ? null : Date.now() + Number(expiry) * DAY);

	async function save(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			if (existing) {
				const s = await api.patchShare(existing.id, {
					title: title.trim() || existing.title,
					note: note.trim(),
					max_bytes: Number(room),
					per_person: perPerson,
					...(expiry === 'keep' ? {} : { expires_at: expiresAt() ?? 0 }),
					...(password ? { password } : {})
				});
				onchange?.(s);
				toast('Upload link saved');
				open = false;
			} else {
				link = await api.createShare({
					target: { type: 'drop', library_id: libraryId, dir },
					title: title.trim() || null,
					note: note.trim() || null,
					expires_at: expiresAt(),
					max_bytes: Number(room) || null,
					per_person: perPerson,
					password: password || null,
					allow_download: false
				});
				onchange?.(link);
			}
		} catch (err) {
			report(err);
		} finally {
			busy = false;
		}
	}

	async function copy() {
		if (link && (await copyText(link.url))) {
			copied = true;
			setTimeout(() => (copied = false), 2000);
		}
	}
</script>

<Dialog bind:open title={existing ? 'Edit upload link' : link ? 'Upload link ready' : 'Request files'} size="sm">
	{#if link}
		<div class="space-y-4">
			<p class="hint">
				Anyone with this link can send files into <strong class="text-text">{folderName || 'this folder'}</strong>, without seeing what's there. You'll get a
				note when files arrive.
			</p>
			<div class="flex items-center gap-2 rounded-lg border border-outline bg-surface2 p-1.5 pl-3">
				<input class="min-w-0 flex-1 truncate bg-transparent font-code text-label outline-none" readonly value={link.url} aria-label="Upload link" onfocus={(e) => e.currentTarget.select()} />
				<button type="button" class="btn btn-primary btn-sm" onclick={copy}><Icon name={copied ? 'check' : 'copy'} size={16} />{copied ? 'Copied' : 'Copy'}</button>
			</div>
			<div class="flex flex-wrap gap-1.5">
				<span class="badge">{link.expires_at ? `Works until ${fmtDay(link.expires_at)}` : 'Never expires'}</span>
				<span class="badge">{link.max_bytes ? `Takes up to ${fmtBytes(link.max_bytes)}` : 'No size limit'}</span>
				{#if link.has_password}<span class="badge badge-primary"><Icon name="lock" size={12} /> Password</span>{/if}
				{#if link.per_person}<span class="badge">A folder per person</span>{/if}
			</div>
			<div class="flex justify-end gap-2">
				{#if canShare}
					<button type="button" class="btn" onclick={() => navigator.share({ title: link!.title, url: link!.url }).catch(() => {})}><Icon name="share" size={16} /> Share</button>
				{/if}
				<a class="btn" href="/shares">Shared links</a>
				<button type="button" class="btn btn-primary" onclick={() => (open = false)}>Done</button>
			</div>
		</div>
	{:else}
		<form class="space-y-4" onsubmit={save}>
			{#if !existing}
				<p class="hint">
					Make a link anyone can use to send files into <strong class="text-text">{folderName || 'this folder'}</strong>. They won't see what's in it, or what
					others sent.
				</p>
			{/if}
			<label class="block">
				<span class="label">Title they see</span>
				<input class="input" bind:value={title} maxlength="120" required />
			</label>
			<label class="block">
				<span class="label">A note for them <span class="text-faint">(optional)</span></span>
				<textarea class="input min-h-20" bind:value={note} maxlength="500" placeholder="Your photos from Saturday, please. Videos too!"></textarea>
			</label>
			<div class="grid grid-cols-2 gap-3">
				<label class="block">
					<span class="label">Works for</span>
					<select class="input" bind:value={expiry}>
						{#if existing}<option value="keep">{existing.expires_at ? `Until ${fmtDay(existing.expires_at)}` : 'Never expires'}</option>{/if}
						{#each expiries as x (x.v)}<option value={x.v}>{x.label}</option>{/each}
					</select>
				</label>
				<label class="block">
					<span class="label">Room for</span>
					<select class="input" bind:value={room}>
						{#each rooms as x (x.v)}<option value={x.v}>{x.label}</option>{/each}
						{#if existing?.max_bytes && !rooms.some((x) => Number(x.v) === existing?.max_bytes)}
							<option value={String(existing.max_bytes)}>{fmtBytes(existing.max_bytes)}</option>
						{/if}
					</select>
				</label>
			</div>
			<label class="block">
				<span class="label">{existing?.has_password ? 'New password' : 'Password'} <span class="text-faint">(optional)</span></span>
				<input class="input" type="password" bind:value={password} autocomplete="new-password" placeholder={existing?.has_password ? 'Leave empty to keep it' : 'Anyone with the link can send'} />
			</label>
			<label class="flex items-start gap-3">
				<span class="min-w-0 flex-1">
					<span class="block font-semibold">A folder for each person</span>
					<span class="hint">Each sender's files go in a folder named after them.</span>
				</span>
				<input type="checkbox" role="switch" class="switch" bind:checked={perPerson} />
			</label>
			<div class="flex justify-end gap-2">
				<button type="button" class="btn btn-ghost" onclick={() => (open = false)}>Cancel</button>
				<button class="btn btn-primary" disabled={busy}>
					<Icon name={existing ? 'check' : 'inbox'} size={18} />{existing ? 'Save' : 'Make the link'}
				</button>
			</div>
		</form>
	{/if}
</Dialog>
