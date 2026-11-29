<script lang="ts">
	import { copyText } from '#lib/actions.ts';
	import { toast } from '#lib/state.svelte.ts';
	import Icon from '#lib/components/Icon.svelte';

	let { codes }: { codes: string[] } = $props();

	function save() {
		const text = `Cloudform recovery codes\nEach code works once.\n\n${codes.join('\n')}\n`;
		const a = Object.assign(document.createElement('a'), {
			href: URL.createObjectURL(new Blob([text], { type: 'text/plain' })),
			download: 'cloudform-recovery-codes.txt'
		});
		a.click();
		setTimeout(() => URL.revokeObjectURL(a.href), 1000);
	}
</script>

<div class="space-y-3">
	<div class="rounded-lg border border-warning/50 bg-warning/10 p-3 text-label">
		<p class="font-semibold">Save these recovery codes now. You won't see them again.</p>
		<p class="mt-1 text-muted">If you lose your phone, each code signs you in once. Keep them in a password manager or print them.</p>
	</div>
	<ol class="grid grid-cols-2 gap-x-6 gap-y-1.5 rounded-lg bg-surface2 p-4 font-code text-body">
		{#each codes as c (c)}<li>{c}</li>{/each}
	</ol>
	<div class="flex flex-wrap gap-2">
		<button type="button" class="btn btn-sm" onclick={async () => (await copyText(codes.join('\n'))) && toast('Recovery codes copied')}>
			<Icon name="copy" size={16} /> Copy
		</button>
		<button type="button" class="btn btn-sm" onclick={save}><Icon name="download" size={16} /> Save as a file</button>
	</div>
</div>
