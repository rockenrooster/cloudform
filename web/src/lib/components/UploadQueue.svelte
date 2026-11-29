<script lang="ts">
	import { activeUploads, cancel, clearFinished, retry, uploads } from '#lib/uploads.svelte.ts';
	import { fmtBytes } from '#lib/format.ts';
	import Icon from '#lib/components/Icon.svelte';

	let open = $state(true);
	const active = $derived(activeUploads());
	const done = $derived(uploads.filter((u) => u.state === 'done').length);
	const failed = $derived(uploads.filter((u) => u.state === 'error').length);
	const total = $derived(uploads.filter((u) => u.state !== 'cancelled').length);
	const bytes = $derived(uploads.reduce((n, u) => n + (u.state === 'cancelled' ? 0 : u.size), 0));
	const sent = $derived(uploads.reduce((n, u) => n + (u.state === 'cancelled' ? 0 : u.state === 'done' ? u.size : u.sent), 0));
</script>

<svelte:window
	onbeforeunload={(e) => {
		if (active) e.preventDefault();
	}}
/>

{#if uploads.length}
	<section class="uq" aria-label="Uploads">
		<header class="flex items-center gap-2 py-2 pr-2 pl-4">
			<div class="min-w-0 flex-1" aria-live="polite">
				<p class="truncate font-semibold">
					{active ? `Uploading ${done + 1} of ${total}` : failed ? `${failed} upload${failed > 1 ? 's' : ''} failed` : 'Uploads finished'}
				</p>
				{#if active}<p class="hint">{fmtBytes(sent)} of {fmtBytes(bytes)} · keep this tab open</p>{/if}
			</div>
			<button type="button" class="icon-btn h-9 w-9" aria-label={open ? 'Collapse' : 'Expand'} aria-expanded={open} onclick={() => (open = !open)}>
				<Icon name={open ? 'chevron-down' : 'chevron-up'} size={18} />
			</button>
			{#if !active}
				<button type="button" class="icon-btn h-9 w-9" aria-label="Close" onclick={clearFinished}><Icon name="x" size={18} /></button>
			{/if}
		</header>
		{#if active}
			<div class="mx-4 mb-2 h-1 overflow-hidden rounded-full bg-surface3">
				<div class="h-full bg-primary transition-[width]" style:width="{bytes ? (sent / bytes) * 100 : 0}%"></div>
			</div>
		{/if}
		{#if open}
			<ul class="max-h-64 overflow-y-auto border-t border-outline">
				{#each uploads as u (u.id)}
					<li class="flex items-center gap-3 px-4 py-2">
						<Icon
							name={u.state === 'done' ? 'check-circle' : u.state === 'error' ? 'alert-circle' : 'file'}
							size={18}
							class="shrink-0 {u.state === 'done' ? 'text-success' : u.state === 'error' ? 'text-danger' : 'text-muted'}"
						/>
						<div class="min-w-0 flex-1">
							<p class="truncate text-label">{u.name}</p>
							<p class="hint truncate {u.state === 'error' ? 'text-danger' : ''}">
								{#if u.state === 'uploading'}{Math.round((u.sent / Math.max(1, u.size)) * 100)}% of {fmtBytes(u.size)}
								{:else if u.state === 'queued'}Waiting · {fmtBytes(u.size)}
								{:else if u.state === 'error'}{u.error}
								{:else if u.state === 'cancelled'}Cancelled
								{:else}Uploaded · {fmtBytes(u.size)}{/if}
							</p>
						</div>
						{#if u.state === 'uploading' || u.state === 'queued'}
							<button type="button" class="icon-btn h-8 w-8" aria-label="Cancel {u.name}" onclick={() => cancel(u)}><Icon name="x" size={16} /></button>
						{:else if u.state === 'error'}
							<button type="button" class="btn btn-sm" onclick={() => retry(u)}>Retry</button>
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
	</section>
{/if}

<style>
	.uq {
		position: fixed;
		z-index: 35;
		right: 0.75rem;
		bottom: calc(5rem + env(safe-area-inset-bottom));
		width: min(24rem, calc(100vw - 1.5rem));
		border-radius: var(--r-lg);
		background: var(--c-surface);
		border: 1px solid var(--c-outline-strong);
		box-shadow: var(--shadow-overlay);
		overflow: hidden;
	}
	@media (min-width: 768px) {
		.uq {
			bottom: 1rem;
		}
	}
</style>
