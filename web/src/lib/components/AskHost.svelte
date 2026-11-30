<script lang="ts">
	// Renders confirmDialog()/promptDialog() requests from state.svelte.ts, one at a time.
	// Danger asks focus Cancel and keep their button off for a moment (the bar fills meanwhile),
	// so Enter, a double click or a quick tap never confirms one by accident.
	import { thumbUrl } from '#lib/api.ts';
	import { fmtNum } from '#lib/format.ts';
	import { asks } from '#lib/state.svelte.ts';
	import Dialog from '#lib/components/Dialog.svelte';

	const ARM_MS = 1000;
	const THUMBS = 12;
	const NAMES = 5;

	const ask = $derived(asks[0]);
	let open = $state(false);
	let value = $state('');
	let typed = $state('');
	let armed = $state(true);
	let answer: string | null = null;
	let timer: ReturnType<typeof setTimeout> | undefined;

	$effect(() => {
		if (ask && !open) {
			value = ask.input?.value ?? '';
			typed = '';
			answer = null;
			armed = !ask.danger;
			clearTimeout(timer);
			if (ask.danger) timer = setTimeout(() => (armed = true), ARM_MS);
			open = true;
		}
	});

	const photos = $derived(ask?.items?.filter((i) => i.uid) ?? []);
	const names = $derived(ask?.items?.filter((i) => !i.uid) ?? []);
	const matches = $derived(!ask?.typed || typed.trim().toLowerCase() === ask.typed.trim().toLowerCase());
	const ready = $derived(armed && matches && !(ask?.input && !value.trim()));

	function finish() {
		clearTimeout(timer);
		const a = asks.shift();
		a?.resolve(answer);
	}
</script>

{#if ask}
	<Dialog bind:open title={ask.title} size="sm" onclose={finish}>
		<form
			method="dialog"
			class="space-y-4"
			onsubmit={(e) => {
				if (!ready) {
					e.preventDefault();
					return;
				}
				answer = ask.input ? value.trim() : '';
			}}
		>
			{#if ask.body}<p class="text-muted">{ask.body}</p>{/if}
			{#if photos.length}
				<div>
					<ul class="grid grid-cols-6 gap-1" aria-label="Photos this affects">
						{#each photos.slice(0, THUMBS) as p (p.uid)}
							<li>
								<img class="aspect-square w-full rounded-sm bg-surface2 object-cover" src={thumbUrl(p.uid!, p.v)} alt={p.name} title={p.name} loading="lazy" />
							</li>
						{/each}
					</ul>
					{#if photos.length > THUMBS}<p class="hint mt-1">and {fmtNum(photos.length - THUMBS)} more</p>{/if}
				</div>
			{/if}
			{#if names.length}
				<ul class="space-y-0.5 rounded-md bg-surface2 px-3 py-2 text-label">
					{#each names.slice(0, NAMES) as n, i (i)}<li class="truncate">{n.name}</li>{/each}
					{#if names.length > NAMES}<li class="text-muted">and {fmtNum(names.length - NAMES)} more</li>{/if}
				</ul>
			{/if}
			{#if ask.input}
				<label class="block">
					<span class="label">{ask.input.label}</span>
					<!-- svelte-ignore a11y_autofocus -->
					<input
						class="input"
						type={ask.input.type ?? 'text'}
						placeholder={ask.input.placeholder}
						bind:value
						autofocus
						autocomplete={ask.input.type === 'password' ? 'current-password' : 'off'}
					/>
					{#if ask.input.hint}<span class="hint mt-1 block">{ask.input.hint}</span>{/if}
				</label>
			{/if}
			{#if ask.typed}
				<label class="block">
					<span class="label">To confirm, type <strong class="select-all">{ask.typed}</strong></span>
					<!-- svelte-ignore a11y_autofocus -->
					<input class="input" bind:value={typed} autofocus autocomplete="off" autocapitalize="off" spellcheck="false" />
				</label>
			{/if}
			<div class="flex justify-end gap-2 pt-1">
				<!-- svelte-ignore a11y_autofocus -->
				<button type="button" class="btn btn-ghost" autofocus={!!ask.danger && !ask.typed && !ask.input} onclick={() => (open = false)}>Cancel</button>
				<button class="btn {ask.danger ? 'btn-danger' : 'btn-primary'}" class:arming={!armed} disabled={!ready}>
					{ask.confirm ?? 'OK'}
				</button>
			</div>
		</form>
	</Dialog>
{/if}

<style>
	.arming {
		position: relative;
		overflow: hidden;
	}
	.arming::after {
		content: '';
		position: absolute;
		inset: auto 0 0 0;
		height: 3px;
		background: currentColor;
		transform-origin: left;
		animation: arm 1000ms linear forwards;
	}
	@keyframes arm {
		from {
			transform: scaleX(0);
		}
	}
</style>
