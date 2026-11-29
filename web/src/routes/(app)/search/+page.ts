import { api } from '#lib/api.ts';
import type { PageLoad } from './$types';

export const _LIMIT = 2000;

export const load: PageLoad = async ({ url }) => {
	const q = url.searchParams.get('q')?.trim() ?? '';
	const from = url.searchParams.get('from') ?? '';
	const to = url.searchParams.get('to') ?? '';
	const kind = url.searchParams.get('kind') ?? '';
	const query = { q, from, to, kind };
	if (!q && !from && !to && !kind) return { query, results: null };
	const results = await api.search({
		q: q || undefined,
		from: from ? new Date(`${from}T00:00:00`).getTime() : undefined,
		to: to ? new Date(`${to}T23:59:59.999`).getTime() : undefined,
		kind: kind || undefined,
		limit: _LIMIT
	});
	return { query, results };
};
