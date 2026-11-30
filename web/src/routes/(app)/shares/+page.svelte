<script lang="ts">
	import { invalidateAll } from '$app/navigation';
	import { api } from '#lib/api.ts';
	import { copyText } from '#lib/actions.ts';
	import { ago, basename, fmtDay, fmtNum, plural } from '#lib/format.ts';
	import { confirmDialog, report, toast } from '#lib/state.svelte.ts';
	import type { ShareInfo } from '#lib/types.ts';
	import PageHeader from '#lib/components/PageHeader.svelte';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import ShareSheet from '#lib/components/ShareSheet.svelte';
	import Thumb from '#lib/components/Thumb.svelte';
	import Icon from '#lib/components/Icon.svelte';

	let { data } = $props();
	let show = $state<'active' | 'ended'>('active');
	let editing = $state<ShareInfo | null>(null);
	let editOpen = $state(false);
	const ended = (s: ShareInfo) => s.revoked || (s.expires_at != null && s.expires_at < Date.now());
	const active = $derived(data.shares.filter((s) => !ended(s)));
	const gone = $derived(data.shares.filter(ended));
	const list = $derived(show === 'active' ? active : gone);

	function what(s: ShareInfo) {
		const t = s.target;
		if (t.type === 'items') return plural(t.uids.length, 'item');
		if (t.type === 'album') return `Album · ${plural(s.count, 'item')}`;
		if (t.type === 'folder') return `Folder ${t.dir || '(library)'} · ${plural(s.count, 'item')}`;
		return `File ${basename(t.path)}`;
	}

	async function revoke(s: ShareInfo) {
		const ok = await confirmDialog({
			title: 'Stop sharing?',
			body: `The link for “${s.title}” stops working for everyone right away. Your files are not touched.`,
			confirm: 'Stop sharing',
			danger: true
		});
		if (!ok) return;
		try {
			await api.revokeShare(s.id);
			toast('Link stopped');
			await invalidateAll();
		} catch (e) {
			report(e);
		}
	}
</script>

<PageHeader title="Shared links" subtitle={plural(active.length, 'active link')}>
	{#snippet below()}
		{#if data.shares.length}
			<div class="flex gap-1.5 px-3 pb-2.5 sm:px-5" role="group" aria-label="Show">
				<button type="button" class="chip" aria-pressed={show === 'active'} onclick={() => (show = 'active')}>Active · {active.length}</button>
				<button type="button" class="chip" aria-pressed={show === 'ended'} onclick={() => (show = 'ended')}>Expired or stopped · {gone.length}</button>
			</div>
		{/if}
	{/snippet}
</PageHeader>

{#if !data.shares.length}
	<EmptyState
		icon="link"
		title="No shared links yet"
		body="Select photos, or open an album or folder, and tap Share. Links open in any browser; friends don't need an account."
	>
		<a class="btn btn-primary" href="/">Go to Photos</a>
	</EmptyState>
{:else}
	<ul class="space-y-2 px-2 py-3 sm:px-4">
		{#each list as s (s.id)}
			<li class="card flex flex-wrap items-center gap-x-4 gap-y-3 p-3 {ended(s) ? 'opacity-70' : ''}">
				<span class="relative size-16 shrink-0 overflow-hidden rounded-md bg-surface2">
					{#if s.cover}<Thumb uid={s.cover} v={s.cover_thumb_v} />{:else}<Icon name="link" class="m-5 text-muted" />{/if}
				</span>
				<div class="min-w-0 flex-1 basis-56">
					<p class="truncate font-semibold">{s.title}</p>
					<p class="hint truncate">{what(s)} · made {ago(s.created_at)}</p>
					<div class="mt-1.5 flex flex-wrap gap-1.5">
						{#if s.revoked}<span class="badge badge-error">Stopped</span>
						{:else if s.expires_at && s.expires_at < Date.now()}<span class="badge badge-error">Expired {fmtDay(s.expires_at)}</span>
						{:else if s.expires_at}<span class="badge">Expires {fmtDay(s.expires_at)}</span>{/if}
						{#if s.has_password}<span class="badge badge-primary"><Icon name="lock" size={12} /> Password</span>{/if}
						{#if !s.allow_download}<span class="badge">Downloads off</span>{/if}
						{#if s.show_location}<span class="badge badge-warn">Shows location</span>{/if}
						<span class="badge"><Icon name="eye" size={12} /> {fmtNum(s.views)} views</span>
						<span class="badge"><Icon name="download" size={12} /> {fmtNum(s.downloads)}</span>
					</div>
				</div>
				<div class="flex items-center gap-1">
					{#if !s.revoked}
						<button type="button" class="btn btn-sm" onclick={async () => (await copyText(s.url)) && toast('Link copied')}>
							<Icon name="copy" size={16} /> Copy link
						</button>
						<button
							type="button"
							class="icon-btn"
							aria-label="Edit {s.title}"
							title="Edit"
							onclick={() => {
								editing = s;
								editOpen = true;
							}}><Icon name="pencil" size={18} /></button
						>
						<span class="mx-1 h-5 w-px shrink-0 bg-outline" aria-hidden="true"></span>
						<button type="button" class="icon-btn text-danger" aria-label="Stop sharing {s.title}" title="Stop sharing" onclick={() => revoke(s)}>
							<Icon name="x-circle" size={18} />
						</button>
					{/if}
				</div>
			</li>
		{:else}
			<li><p class="py-10 text-center text-muted">{show === 'active' ? 'No active links.' : 'No expired or stopped links.'}</p></li>
		{/each}
	</ul>
{/if}

<ShareSheet bind:open={editOpen} existing={editing} onchange={() => invalidateAll()} />
