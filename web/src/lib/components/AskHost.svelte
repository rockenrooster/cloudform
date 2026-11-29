<script lang="ts">
	// Renders confirmDialog()/promptDialog() requests from state.svelte.ts, one at a time.
	import { asks } from '#lib/state.svelte.ts';
	import Dialog from '#lib/components/Dialog.svelte';

	const ask = $derived(asks[0]);
	let open = $state(false);
	let value = $state('');
	let answer: string | null = null;

	$effect(() => {
		if (ask && !open) {
			value = ask.input?.value ?? '';
			answer = null;
			open = true;
		}
	});

	function finish() {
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
				if (ask.input && !value.trim()) {
					e.preventDefault();
					return;
				}
				answer = ask.input ? value.trim() : '';
			}}
		>
			{#if ask.body}<p class="text-muted">{ask.body}</p>{/if}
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
			<div class="flex justify-end gap-2 pt-1">
				<button type="button" class="btn btn-ghost" onclick={() => (open = false)}>Cancel</button>
				<button class="btn {ask.danger ? 'btn-danger' : 'btn-primary'}" disabled={!!ask.input && !value.trim()}>
					{ask.confirm ?? 'OK'}
				</button>
			</div>
		</form>
	</Dialog>
{/if}
