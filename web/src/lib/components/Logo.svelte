<script module lang="ts">
	let n = 0;
</script>

<script lang="ts">
	// CloudForm's mark (the same drawing as static/favicon.svg): a sun over two hills at dusk, on a
	// navy tile.
	let { size = 32, class: klass = '' }: { size?: number; class?: string } = $props();
	const clip = `cf-logo-${++n}`;
</script>

<svg class={klass} width={size} height={size} viewBox="0 0 64 64" aria-hidden="true">
	<defs><clipPath id={clip}><rect width="64" height="64" rx="16" /></clipPath></defs>
	<rect width="64" height="64" rx="16" fill="#13304F" />
	<g clip-path="url(#{clip})">
		<circle cx="40" cy="25" r="10" fill="#FFC24B" />
		<circle cx="19" cy="63" r="26" fill="#8CC2FF" fill-opacity=".95" />
		<circle cx="50" cy="67" r="26" fill="#3B82D6" fill-opacity=".95" />
	</g>
</svg>
